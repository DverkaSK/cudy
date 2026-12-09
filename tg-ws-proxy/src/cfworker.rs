//! The owner's own Cloudflare Worker as a route (upstream `_CfWorkerPool` in
//! `proxy/pool.py`, set up as in upstream `docs/RU/CfWorker.md`).
//!
//! The Worker is a WebSocket endpoint: `wss://<worker>/apiws?dst=<DC IP>&dc=<N>`
//! makes it open a TCP connection to the DC and relay the bytes. It is tried before
//! every other fallback. One ready WebSocket per DC is kept for DCs without a
//! direct WebSocket target, and replaced after 100 seconds.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::net::{tcp_connect_host, timed_out, tls_wrap, BoxIo};
use crate::obfs::random_u64;
use crate::ws::{self, refused_status, Ws};

const MAX_AGE: Duration = Duration::from_secs(100);
const PER_DC: usize = 1;
const FAILURE_COOLDOWN: Duration = Duration::from_secs(60);
const BACKOFF_START: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(3600);
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const POOL_CONNECT_TIMEOUT: Duration = Duration::from_secs(8);

pub fn worker_path(dst: IpAddr, dc: u16) -> String {
    format!("/apiws?dst={dst}&dc={dc}")
}

/// How long to rest a Worker after this error, if at all.
pub fn cooldown_for(e: &io::Error, unix_now: u64) -> Option<(Duration, String)> {
    match refused_status(e) {
        // The free Workers plan reports its daily request limit as 429; it resets at 00:00 UTC.
        Some(429) => Some((Duration::from_secs(86400 - unix_now % 86400), "daily request limit".into())),
        Some(s) if s >= 500 => Some((FAILURE_COOLDOWN, format!("HTTP {s}"))),
        // A challenge or a wrong route is not a reason to drop the whole domain.
        Some(_) => None,
        None => Some((FAILURE_COOLDOWN, e.to_string())),
    }
}

#[derive(Default)]
struct State {
    exhausted_until: HashMap<String, Instant>,
    try_tls_first: bool,
    idle: HashMap<u16, VecDeque<(Ws, Instant, String)>>,
    refilling: HashSet<u16>,
    failures: HashMap<u16, u32>,
    retry_after: HashMap<u16, Instant>,
}

pub struct CfWorker {
    domains: Vec<String>,
    secure: bool,
    pool: bool,
    state: Mutex<State>,
}

impl CfWorker {
    pub fn new(domains: Vec<String>, secure: bool, pool: bool) -> Arc<CfWorker> {
        Arc::new(CfWorker {
            domains,
            secure,
            pool,
            state: Mutex::new(State { try_tls_first: true, ..Default::default() }),
        })
    }

    pub fn domains(&self) -> &[String] {
        &self.domains
    }

    fn available(&self) -> Vec<String> {
        let now = Instant::now();
        let mut st = self.state.lock().unwrap();
        st.exhausted_until.retain(|_, t| *t > now);
        let mut list: Vec<String> = Vec::new();
        for d in &self.domains {
            if !st.exhausted_until.contains_key(d) && !list.contains(d) {
                list.push(d.clone());
            }
        }
        for i in (1..list.len()).rev() {
            let j = (random_u64() % (i as u64 + 1)) as usize;
            list.swap(i, j);
        }
        list
    }

    fn report_failure(&self, domain: &str, e: &io::Error) {
        let unix = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let Some((rest, reason)) = cooldown_for(e, unix) else { return };
        let mut st = self.state.lock().unwrap();
        if st.exhausted_until.get(domain).is_some_and(|t| *t > Instant::now()) {
            return;
        }
        st.exhausted_until.insert(domain.to_string(), Instant::now() + rest);
        log::warn!("CF worker {domain} disabled for {}s: {reason}", rest.as_secs().max(1));
    }

    /// A fresh WebSocket through some Worker to `dst` (DC `dc`).
    pub async fn connect(&self, dst: IpAddr, dc: u16, limit: Duration) -> Option<(Ws, String)> {
        let path = worker_path(dst, dc);
        let tls_first = self.state.lock().unwrap().try_tls_first;
        let modes: Vec<bool> = if self.secure { vec![tls_first, !tls_first] } else { vec![false] };
        for domain in self.available() {
            for (i, &tls) in modes.iter().enumerate() {
                match open(&domain, &path, tls, limit).await {
                    Ok(w) => {
                        self.state.lock().unwrap().try_tls_first = tls;
                        return Some((w, domain));
                    }
                    Err(e) => {
                        log::debug!("CF worker {domain} DC{dc} (tls={tls}) failed: {e}");
                        if i + 1 < modes.len() && e.kind() == io::ErrorKind::TimedOut {
                            continue;
                        }
                        self.report_failure(&domain, &e);
                        break;
                    }
                }
            }
        }
        None
    }

    /// A ready WebSocket from the pool, if there is one.
    pub fn take(self: &Arc<Self>, dc: u16, dst: IpAddr) -> Option<(Ws, String)> {
        let found = {
            let mut st = self.state.lock().unwrap();
            let bucket = st.idle.entry(dc).or_default();
            let mut found = None;
            while let Some((w, created, d)) = bucket.pop_front() {
                if created.elapsed() < MAX_AGE {
                    found = Some((w, d));
                    break;
                }
                tokio::spawn(async move { w.writer().close().await });
            }
            found
        };
        self.schedule_refill(dc, dst);
        found
    }

    /// Fill the pool for DCs that have no direct WebSocket target.
    pub fn warmup(self: &Arc<Self>, dcs: &[(u16, IpAddr)]) {
        if !self.pool || self.domains.is_empty() {
            return;
        }
        for &(dc, ip) in dcs {
            self.schedule_refill(dc, ip);
        }
        log::info!("CF worker pool warmup for {} DC(s)", dcs.len());
    }

    fn schedule_refill(self: &Arc<Self>, dc: u16, dst: IpAddr) {
        if !self.pool {
            return;
        }
        {
            let mut st = self.state.lock().unwrap();
            if st.refilling.contains(&dc) || st.retry_after.get(&dc).is_some_and(|t| Instant::now() < *t) {
                return;
            }
            let ready = st.idle.get(&dc).map_or(0, |b| b.iter().filter(|(_, c, _)| c.elapsed() < MAX_AGE).count());
            if ready >= PER_DC {
                return;
            }
            st.refilling.insert(dc);
        }
        let me = self.clone();
        tokio::spawn(async move { me.refill(dc, dst).await });
    }

    async fn refill(self: Arc<Self>, dc: u16, dst: IpAddr) {
        let got = self.connect(dst, dc, POOL_CONNECT_TIMEOUT).await;
        let ok = got.is_some();
        let mut st = self.state.lock().unwrap();
        st.refilling.remove(&dc);
        if let Some((w, d)) = got {
            st.idle.entry(dc).or_default().push_back((w, Instant::now(), d));
            st.failures.remove(&dc);
            st.retry_after.remove(&dc);
        } else {
            // When every Worker is resting, come back when the first one wakes up.
            let now = Instant::now();
            let first_free = self.domains.iter().map(|d| st.exhausted_until.get(d).copied().unwrap_or(now)).min();
            let delay = match first_free {
                Some(t) if t > now => t - now,
                _ => {
                    let n = st.failures.entry(dc).or_insert(0);
                    *n += 1;
                    (BACKOFF_START * 2u32.pow((*n - 1).min(12))).min(BACKOFF_MAX)
                }
            };
            st.retry_after.insert(dc, now + delay);
            log::info!("CF worker pool refill failed for DC{dc}, retry in {}s", delay.as_secs());
        }
        drop(st);
        let me = self.clone();
        tokio::spawn(async move {
            let wait = if ok { MAX_AGE + Duration::from_secs(1) } else { Duration::ZERO };
            if ok {
                tokio::time::sleep(wait).await;
            } else {
                let until = me.state.lock().unwrap().retry_after.get(&dc).copied();
                if let Some(t) = until {
                    tokio::time::sleep_until(t.into()).await;
                }
            }
            me.schedule_refill(dc, dst);
        });
    }
}

async fn open(domain: &str, path: &str, tls: bool, limit: Duration) -> io::Result<Ws> {
    let attempt = async {
        let tcp = tcp_connect_host(domain, if tls { 443 } else { 80 }, limit).await?;
        let io: BoxIo = if tls { tls_wrap(tcp, domain, domain, limit).await? } else { Box::new(tcp) };
        ws::connect(io, domain, path, limit).await
    };
    tokio::time::timeout(limit, attempt).await.map_err(|_| timed_out("cf worker connect"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn path() {
        assert_eq!(
            worker_path(IpAddr::V4(Ipv4Addr::new(149, 154, 175, 50)), 1),
            "/apiws?dst=149.154.175.50&dc=1"
        );
    }

    #[test]
    fn cooldowns() {
        let refused = |s| {
            io::Error::other(crate::ws::Refused::for_test(s))
        };
        // 429 rests until the next UTC midnight.
        let (d, _) = cooldown_for(&refused(429), 86400 * 10 + 3600).unwrap();
        assert_eq!(d, Duration::from_secs(86400 - 3600));
        assert_eq!(cooldown_for(&refused(502), 0).unwrap().0, FAILURE_COOLDOWN);
        assert!(cooldown_for(&refused(403), 0).is_none());
        let t = io::Error::new(io::ErrorKind::TimedOut, "x");
        assert_eq!(cooldown_for(&t, 0).unwrap().0, FAILURE_COOLDOWN);
    }
}
