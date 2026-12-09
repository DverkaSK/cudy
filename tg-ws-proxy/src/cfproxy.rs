//! Fallback through Cloudflare-proxied domains run by the upstream project:
//! `wss://kws{dc}.<domain>/apiws` reaches Telegram through Cloudflare. It is used
//! for DCs that have no direct WebSocket address, and when the direct one fails.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::net::{tcp_connect_host, timed_out, tls_wrap, BoxIo};
use crate::obfs::random_u64;
use crate::ws::{self, Ws};

/// Upstream ships the list lightly obfuscated; the same list is published here.
const DOMAINS_URL_HOST: &str = "raw.githubusercontent.com";
const DOMAINS_URL_PATH: &str = "/Flowseal/tg-ws-proxy/main/.github/cfproxy-domains.txt";
const REFRESH_EVERY: Duration = Duration::from_secs(3600);
const MIN_VALID: usize = 3;
const ATTEMPT_TIMEOUTS: [u64; 5] = [3, 3, 5, 5, 10];

const ENCODED_DEFAULTS: [&str; 20] = [
    "virkgj.com", "vmmzovy.com", "mkuosckvso.com", "zaewayzmplad.com", "twdmbzcm.com",
    "awzwsldi.com", "clngqrflngqin.com", "tjacxbqtj.com", "bxaxtxmrw.com", "dmohrsgmohcrwb.com",
    "vwbmtmoi.com", "khgrre.com", "ulihssf.com", "tmhqsdqmfpmk.com", "xwuwoqbm.com",
    "orgcnunpj.com", "zhkuldz.com", "zypoljnslxa.com", "efabnxaowuzs.com", "zaftuzsftqdq.com",
];

/// Undo upstream's list encoding: a Caesar shift by the number of letters, and
/// the `.com` suffix stands for `.co.uk`. Names without `.com` are taken as is.
pub fn decode(s: &str) -> String {
    let Some(p) = s.strip_suffix(".com") else { return s.to_string() };
    let n = p.chars().filter(|c| c.is_ascii_alphabetic()).count() as i32;
    let mut out: String = p
        .chars()
        .map(|c| {
            if c.is_ascii_alphabetic() {
                let base = if c.is_ascii_lowercase() { b'a' } else { b'A' } as i32;
                (((c as i32 - base - n).rem_euclid(26)) + base) as u8 as char
            } else {
                c
            }
        })
        .collect();
    out.push_str(".co.uk");
    out
}

fn valid_domain(d: &str) -> bool {
    if d.is_empty() || d.len() > 253 {
        return false;
    }
    let labels: Vec<&str> = d.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let ok = labels.iter().all(|l| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    });
    let tld = labels[labels.len() - 1];
    ok && tld.len() >= 2 && tld.chars().any(|c| c.is_ascii_alphabetic())
}

struct State {
    domains: Vec<String>,
    /// Last domain that worked, per DC.
    current: [Option<String>; 6],
    tls_wins: u32,
    plain_wins: u32,
}

pub struct CfProxy {
    user_domains: bool,
    state: Mutex<State>,
}

fn dc_slot(dc: u16) -> usize {
    match dc {
        1..=5 => dc as usize - 1,
        _ => 5,
    }
}

impl CfProxy {
    /// `user` domains replace the built-in list and disable refreshing it.
    pub fn new(user: Vec<String>) -> Arc<CfProxy> {
        let user_domains = !user.is_empty();
        let domains = if user_domains { user } else { ENCODED_DEFAULTS.iter().map(|d| decode(d)).collect() };
        Arc::new(CfProxy {
            user_domains,
            state: Mutex::new(State { domains, current: Default::default(), tls_wins: 0, plain_wins: 0 }),
        })
    }

    /// Keep the domain list fresh from upstream, hourly.
    pub fn spawn_refresh(self: &Arc<Self>) {
        if self.user_domains {
            return;
        }
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                match fetch_list().await {
                    Ok(list) if list.len() >= MIN_VALID => {
                        log::info!("CF proxy domain list updated ({} domains)", list.len());
                        let mut st = me.state.lock().unwrap();
                        if st.domains != list {
                            st.domains = list;
                            st.current = Default::default();
                        }
                    }
                    Ok(list) => log::warn!("CF proxy domain list ignored: only {} valid entries", list.len()),
                    Err(e) => log::warn!("CF proxy domain list refresh failed: {e}"),
                }
                tokio::time::sleep(REFRESH_EVERY).await;
            }
        });
    }

    /// True while TLS to the Cloudflare domains has worked at least as often as plain HTTP.
    pub fn prefers_tls(&self) -> bool {
        let st = self.state.lock().unwrap();
        st.tls_wins >= st.plain_wins
    }

    /// Remember `base` as the domain that works for `dc`.
    pub fn set_current(&self, dc: u16, base: &str) {
        self.state.lock().unwrap().current[dc_slot(dc)] = Some(base.to_string());
    }

    /// Domains to try for `dc`, the last one that worked first, the rest shuffled;
    /// and whether to start with TLS.
    pub fn candidates(&self, dc: u16) -> (Vec<String>, bool) {
        let st = self.state.lock().unwrap();
        let mut list = st.domains.clone();
        // Fisher-Yates with OS randomness: spread clients over the domains.
        for i in (1..list.len()).rev() {
            let j = (random_u64() % (i as u64 + 1)) as usize;
            list.swap(i, j);
        }
        if let Some(cur) = &st.current[dc_slot(dc)] {
            list.retain(|d| d != cur);
            list.insert(0, cur.clone());
        }
        (list, st.tls_wins >= st.plain_wins)
    }

    /// A WebSocket to Telegram DC `dc` through Cloudflare.
    pub async fn connect(&self, dc: u16, secure: bool) -> Option<Ws> {
        let (domains, tls_first) = self.candidates(dc);
        let mut timeouts = 0usize;
        for base in domains {
            let host = format!("kws{dc}.{base}");
            // After a timeout try the other transport: some networks drop one of them.
            let use_tls = secure && (tls_first != (timeouts % 2 == 1));
            let limit = Duration::from_secs(ATTEMPT_TIMEOUTS[timeouts.min(ATTEMPT_TIMEOUTS.len() - 1)]);
            match open(&host, use_tls, limit).await {
                Ok(w) => {
                    let mut st = self.state.lock().unwrap();
                    if use_tls {
                        st.tls_wins += 1;
                    } else {
                        st.plain_wins += 1;
                    }
                    st.current[dc_slot(dc)] = Some(base);
                    return Some(w);
                }
                Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                    log::warn!("CF proxy {host} (tls={use_tls}) timed out");
                    timeouts += 1;
                    if timeouts >= ATTEMPT_TIMEOUTS.len() {
                        break;
                    }
                }
                Err(e) => log::warn!("CF proxy {host} (tls={use_tls}) failed: {e}"),
            }
        }
        None
    }
}

async fn open(host: &str, tls: bool, limit: Duration) -> std::io::Result<Ws> {
    let attempt = async {
        let tcp = tcp_connect_host(host, if tls { 443 } else { 80 }, limit).await?;
        let io: BoxIo = if tls { tls_wrap(tcp, host, host, limit).await? } else { Box::new(tcp) };
        ws::connect(io, host, "/apiws", limit).await
    };
    tokio::time::timeout(limit, attempt).await.map_err(|_| timed_out("cf proxy connect"))?
}

async fn fetch_list() -> std::io::Result<Vec<String>> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let limit = Duration::from_secs(15);
    let body = tokio::time::timeout(limit, async {
        let tcp = tcp_connect_host(DOMAINS_URL_HOST, 443, limit).await?;
        let mut io = tls_wrap(tcp, DOMAINS_URL_HOST, DOMAINS_URL_HOST, limit).await?;
        let req = format!(
            "GET {DOMAINS_URL_PATH}?r={:x} HTTP/1.1\r\nHost: {DOMAINS_URL_HOST}\r\nUser-Agent: tg-ws-proxy\r\n\
             Accept-Encoding: identity\r\nConnection: close\r\n\r\n",
            random_u64()
        );
        io.write_all(req.as_bytes()).await?;
        let mut buf = Vec::new();
        let _ = io.take(1 << 20).read_to_end(&mut buf).await;
        Ok::<_, std::io::Error>(buf)
    })
    .await
    .map_err(|_| timed_out("domain list fetch"))??;

    let text = String::from_utf8_lossy(&body);
    let (head, payload) = text.split_once("\r\n\r\n").ok_or_else(|| std::io::Error::other("bad HTTP response"))?;
    if !head.starts_with("HTTP/1.1 200") && !head.starts_with("HTTP/1.0 200") {
        return Err(std::io::Error::other(head.lines().next().unwrap_or("").to_string()));
    }
    let payload = if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
        dechunk(payload)
    } else {
        payload.to_string()
    };
    let mut seen = Vec::new();
    for line in payload.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let d = decode(line).to_ascii_lowercase();
        if valid_domain(&d) && !seen.contains(&d) {
            seen.push(d);
        }
    }
    Ok(seen)
}

fn dechunk(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some((size, after)) = rest.split_once("\r\n") {
        let n = usize::from_str_radix(size.trim(), 16).unwrap_or(0);
        if n == 0 || after.len() < n {
            break;
        }
        out.push_str(&after[..n]);
        rest = after[n..].trim_start_matches("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_like_upstream() {
        assert_eq!(decode("virkgj.com"), "pclead.co.uk");
        assert_eq!(decode("khgrre.com"), "ebally.co.uk");
        assert_eq!(decode("example.org"), "example.org");
    }

    #[test]
    fn validates_domains() {
        assert!(valid_domain("pclead.co.uk"));
        assert!(!valid_domain("nodot"));
        assert!(!valid_domain("-bad.com"));
        assert!(!valid_domain("a.1"));
    }

    #[test]
    fn dechunks() {
        assert_eq!(dechunk("5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n"), "hello world");
    }
}
