//! Pre-opened WebSocket connections to Telegram, so a new client does not wait for
//! TCP + TLS + HTTP upgrade. Idle connections are dropped after two minutes.

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::net::{tcp_connect, tls_wrap};
use crate::ws::{self, Ws};

const MAX_AGE: Duration = Duration::from_secs(120);
const BACKOFF_START: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(3600);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
/// SNI shown on the wire for domain fronting, as upstream does when the
/// telegram.org SNI is filtered. The certificate is still checked for the real name.
const FRONT_SNI: &str = "sprinthost.ru";
const FRONT_VERIFY: &str = "telegram.org";

#[derive(Clone, Copy, Hash, PartialEq, Eq, Debug)]
pub struct Key {
    pub dc: u16,
    pub media: bool,
    pub test: bool,
}

/// WebSocket hosts for a DC, media first for media connections.
pub fn ws_domains(dc: u16, media: bool) -> Vec<String> {
    let dc = if dc == 203 { 2 } else { dc };
    if media {
        vec![format!("kws{dc}-1.web.telegram.org"), format!("kws{dc}.web.telegram.org")]
    } else {
        vec![format!("kws{dc}.web.telegram.org")]
    }
}

pub fn ws_path(test: bool) -> &'static str {
    if test {
        "/apiws_test"
    } else {
        "/apiws"
    }
}

#[derive(Default)]
struct State {
    idle: HashMap<Key, VecDeque<(Ws, Instant)>>,
    refilling: HashSet<Key>,
    failures: HashMap<Key, u32>,
    retry_after: HashMap<Key, Instant>,
    fronting_first: bool,
}

pub struct Pool {
    size: usize,
    targets: HashMap<u16, IpAddr>,
    state: Mutex<State>,
}

impl Pool {
    pub fn new(size: usize, targets: HashMap<u16, IpAddr>) -> Arc<Pool> {
        Arc::new(Pool { size, targets, state: Mutex::new(State::default()) })
    }

    pub fn target(&self, dc: u16) -> Option<IpAddr> {
        self.targets.get(&dc).copied()
    }

    /// Open pools for every configured DC (regular and media).
    pub fn warmup(self: &Arc<Self>, test: bool) {
        for &dc in self.targets.keys() {
            for media in [false, true] {
                self.schedule_refill(Key { dc, media, test });
            }
        }
    }

    /// A ready WebSocket for `key`: from the pool, or a fresh connection.
    /// `None` when the DC has no WebSocket target or Telegram cannot be reached.
    pub async fn get(self: &Arc<Self>, key: Key) -> Option<Ws> {
        let ip = self.target(key.dc)?;
        let mut candidates = Vec::new();
        {
            let mut st = self.state.lock().unwrap();
            if let Some(bucket) = st.idle.get_mut(&key) {
                while let Some(item) = bucket.pop_front() {
                    candidates.push(item);
                }
            }
        }
        let mut found = None;
        let mut keep = Vec::new();
        for (mut w, created) in candidates {
            if found.is_none() && created.elapsed() < MAX_AGE && w.is_idle_and_open().await {
                found = Some(w);
            } else if found.is_some() && created.elapsed() < MAX_AGE {
                keep.push((w, created));
            } else {
                tokio::spawn(async move { w.writer().close().await });
            }
        }
        if !keep.is_empty() {
            let mut st = self.state.lock().unwrap();
            let bucket = st.idle.entry(key).or_default();
            for item in keep.into_iter().rev() {
                bucket.push_front(item);
            }
        }
        self.schedule_refill(key);
        if found.is_some() {
            log::debug!("pool hit DC{}{}", key.dc, if key.media { "m" } else { "" });
            return found;
        }
        if self.in_backoff(key) {
            return None;
        }
        log::debug!("pool miss DC{}{}, connecting", key.dc, if key.media { "m" } else { "" });
        self.connect(ip, key).await
    }

    fn in_backoff(&self, key: Key) -> bool {
        let st = self.state.lock().unwrap();
        st.retry_after.get(&key).is_some_and(|t| Instant::now() < *t)
    }

    /// One WebSocket to Telegram: plain SNI first, fronted SNI second (or the
    /// other way round once fronting is what worked).
    async fn connect(&self, ip: IpAddr, key: Key) -> Option<Ws> {
        let fronting_first = self.state.lock().unwrap().fronting_first;
        for domain in ws_domains(key.dc, key.media) {
            for fronted in [fronting_first, !fronting_first] {
                // Behind the fronted SNI Telegram serves its *.telegram.org certificate.
                let (sni, verify_as) =
                    if fronted { (FRONT_SNI, FRONT_VERIFY) } else { (domain.as_str(), domain.as_str()) };
                match open_ws(ip, sni, verify_as, &domain, ws_path(key.test)).await {
                    Ok(w) => {
                        self.state.lock().unwrap().fronting_first = fronted;
                        return Some(w);
                    }
                    Err(e) => log::debug!("WS {domain} via {ip} (sni {sni}) failed: {e}"),
                }
            }
        }
        None
    }

    fn schedule_refill(self: &Arc<Self>, key: Key) {
        if self.size == 0 || !self.targets.contains_key(&key.dc) {
            return;
        }
        {
            let mut st = self.state.lock().unwrap();
            if st.refilling.contains(&key) || st.retry_after.get(&key).is_some_and(|t| Instant::now() < *t) {
                return;
            }
            st.refilling.insert(key);
        }
        let pool = self.clone();
        tokio::spawn(async move { pool.refill(key).await });
    }

    async fn refill(self: Arc<Self>, key: Key) {
        let ip = self.targets[&key.dc];
        let needed = {
            let mut st = self.state.lock().unwrap();
            let bucket = st.idle.entry(key).or_default();
            bucket.retain(|(_, c)| c.elapsed() < MAX_AGE);
            self.size.saturating_sub(bucket.len())
        };
        let mut tasks = Vec::new();
        for _ in 0..needed {
            let pool = self.clone();
            tasks.push(tokio::spawn(async move { pool.connect(ip, key).await }));
        }
        let mut ok = 0;
        for t in tasks {
            if let Ok(Some(w)) = t.await {
                ok += 1;
                self.state.lock().unwrap().idle.entry(key).or_default().push_back((w, Instant::now()));
            }
        }
        let mut st = self.state.lock().unwrap();
        st.refilling.remove(&key);
        if needed == 0 || ok > 0 {
            st.failures.remove(&key);
            st.retry_after.remove(&key);
        } else {
            let n = st.failures.entry(key).or_insert(0);
            *n += 1;
            let delay = (BACKOFF_START * 2u32.pow((*n - 1).min(12))).min(BACKOFF_MAX);
            st.retry_after.insert(key, Instant::now() + delay);
            log::info!(
                "WS pool refill failed for DC{}{}, retry in {}s",
                key.dc,
                if key.media { "m" } else { "" },
                delay.as_secs()
            );
        }
        drop(st);
        // Connections age out: come back to replace them before they expire.
        if ok > 0 {
            let pool = self.clone();
            tokio::spawn(async move {
                tokio::time::sleep(MAX_AGE + Duration::from_secs(1)).await;
                pool.schedule_refill(key);
            });
        }
    }
}

pub async fn open_ws(ip: IpAddr, sni: &str, verify_as: &str, host: &str, path: &str) -> std::io::Result<Ws> {
    let tcp = tcp_connect(SocketAddr::new(ip, 443), CONNECT_TIMEOUT).await?;
    let tls = tls_wrap(tcp, sni, verify_as, CONNECT_TIMEOUT).await?;
    ws::connect(tls, host, path, CONNECT_TIMEOUT).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains() {
        assert_eq!(ws_domains(203, false), vec!["kws2.web.telegram.org"]);
        assert_eq!(ws_domains(4, true)[0], "kws4-1.web.telegram.org");
    }

    /// Needs the internet: `cargo test -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn live_plain_and_fronted() {
        let ip: IpAddr = "149.154.167.220".parse().unwrap();
        let host = "kws2.web.telegram.org";
        open_ws(ip, host, host, host, "/apiws").await.expect("plain SNI");
        open_ws(ip, FRONT_SNI, FRONT_VERIFY, host, "/apiws").await.expect("fronted SNI");
        // A certificate for the wrong name must be refused.
        assert!(open_ws(ip, FRONT_SNI, "example.com", host, "/apiws").await.is_err());
    }
}
