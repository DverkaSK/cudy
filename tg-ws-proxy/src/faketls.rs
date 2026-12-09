//! Fake TLS, the "ee" secrets of MTProto proxies (upstream `proxy/fake_tls.py`).
//!
//! The client opens with a TLS ClientHello whose random field is an HMAC of the
//! hello under the proxy secret, with the time mixed into the last 4 bytes. The
//! proxy answers ServerHello + ChangeCipherSpec + one ApplicationData record, signed
//! the same way, and both sides then carry the obfuscated MTProto stream inside TLS
//! ApplicationData records. Hellos that fail the check go to the real masking
//! site, so a prober sees an ordinary web server.
//!
//! The client half is here too: `tg-probe` uses it to check the whole path.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::pin::Pin;
use std::sync::Mutex;
use std::task::{ready, Context, Poll};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use sha2::Sha256;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::net::{client_hello, tcp_connect_host};
use crate::obfs::{random_bytes, random_u64};

pub const RECORD_HANDSHAKE: u8 = 0x16;
const RECORD_CCS: u8 = 0x14;
const RECORD_APPDATA: u8 = 0x17;
const RANDOM_OFFSET: usize = 11;
const SESSION_ID_OFFSET: usize = 44;
const TIMESTAMP_TOLERANCE: i64 = 120;
const RECORD_MAX: usize = 16384;
const APPDATA_MIN: usize = 64;
const FALLBACK_APPDATA: (usize, usize) = (64, 160);
const SERVER_HELLO_DELAY_MS: (u64, u64) = (8, 24);
const REPLAY_WINDOW: Duration = Duration::from_secs(2 * TIMESTAMP_TOLERANCE as u64 + 1);
const REPLAY_CACHE_SIZE: usize = 65536;
const GROUP_X25519: u16 = 0x001d;
const GROUP_X25519MLKEM768: u16 = 0x11ec;
const MLKEM768_CLIENT_SHARE: usize = 1216;
const MLKEM768_CIPHERTEXT: usize = 1088;
const CIPHER_PREFERENCE: [u16; 3] = [0x1301, 0x1303, 0x1302];
const IO_TIMEOUT: Duration = Duration::from_secs(10);
const PROFILE_TIMEOUT: Duration = Duration::from_secs(5);
const CCS_FRAME: [u8; 6] = [0x14, 0x03, 0x03, 0x00, 0x01, 0x01];

type HmacSha256 = Hmac<Sha256>;

fn hmac(secret: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut m = HmacSha256::new_from_slice(secret).expect("HMAC takes any key length");
    for p in parts {
        m.update(p);
    }
    m.finalize().into_bytes().into()
}

fn unix_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// The domain in an "ee" secret: ee + 32 hex secret + hex of the domain.
pub fn ee_secret(secret: &[u8; 16], domain: &str) -> String {
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    format!("ee{}{}", hex(secret), hex(domain.as_bytes()))
}

// ---------------------------------------------------------------------------
// Server side: check the ClientHello, build the answer

pub struct Accepted {
    pub client_random: [u8; 32],
    pub session_id: Vec<u8>,
}

/// Check that `hello` (a whole TLS record) was signed with `secret` within the
/// time tolerance.
pub fn verify_client_hello(hello: &[u8], secret: &[u8], now: i64) -> Option<Accepted> {
    if hello.len() < 43 || hello[0] != RECORD_HANDSHAKE || hello[5] != 0x01 {
        return None;
    }
    let mut client_random = [0u8; 32];
    client_random.copy_from_slice(&hello[RANDOM_OFFSET..RANDOM_OFFSET + 32]);
    let mut zeroed = hello.to_vec();
    zeroed[RANDOM_OFFSET..RANDOM_OFFSET + 32].fill(0);
    let expected = hmac(secret, &[&zeroed]);
    // Constant-time compare of the first 28 bytes.
    let diff = expected[..28].iter().zip(&client_random[..28]).fold(0u8, |a, (x, y)| a | (x ^ y));
    if diff != 0 {
        return None;
    }
    let mut ts = [0u8; 4];
    for i in 0..4 {
        ts[i] = client_random[28 + i] ^ expected[28 + i];
    }
    let ts = u32::from_le_bytes(ts) as i64;
    if (now - ts).abs() > TIMESTAMP_TOLERANCE {
        return None;
    }
    let session_id = if hello.len() >= SESSION_ID_OFFSET + 32 && hello[43] == 0x20 {
        hello[SESSION_ID_OFFSET..SESSION_ID_OFFSET + 32].to_vec()
    } else {
        vec![0; 32]
    };
    Some(Accepted { client_random, session_id })
}

/// What the client offered, to shape a believable ServerHello.
#[derive(Default, Debug, PartialEq)]
pub struct HelloInfo {
    pub suites: Vec<u16>,
    pub key_shares: HashMap<u16, usize>,
}

pub fn parse_client_hello(d: &[u8]) -> HelloInfo {
    fn inner(d: &[u8]) -> Option<HelloInfo> {
        let u16at = |p: usize| -> Option<usize> { Some(u16::from_be_bytes([*d.get(p)?, *d.get(p + 1)?]) as usize) };
        let mut pos = 5 + 4 + 2 + 32;
        pos += 1 + *d.get(pos)? as usize;
        let suites_len = u16at(pos)?;
        pos += 2;
        let end = pos + suites_len;
        if end > d.len() {
            return None;
        }
        let suites = (pos..end.saturating_sub(1)).step_by(2).filter_map(|p| u16at(p).map(|v| v as u16)).collect();
        pos = end;
        pos += 1 + *d.get(pos)? as usize;
        let ext_total = u16at(pos)?;
        pos += 2;
        let ext_end = (pos + ext_total).min(d.len());
        let mut key_shares = HashMap::new();
        while pos + 4 <= ext_end {
            let (ty, len) = (u16at(pos)?, u16at(pos + 2)?);
            pos += 4;
            if ty == 0x0033 && pos + 2 <= ext_end {
                let shares_end = (pos + 2 + u16at(pos)?).min(ext_end);
                let mut off = pos + 2;
                while off + 4 <= shares_end {
                    let (group, klen) = (u16at(off)? as u16, u16at(off + 2)?);
                    off += 4 + klen;
                    if off <= shares_end {
                        key_shares.entry(group).or_insert(klen);
                    }
                }
            }
            pos += len;
        }
        Some(HelloInfo { suites, key_shares })
    }
    inner(d).unwrap_or_default()
}

fn x25519_public() -> [u8; 32] {
    // The client never derives keys from it; real keys are below 2^255.
    let mut k = [0u8; 32];
    random_bytes(&mut k);
    k[31] &= 0x7f;
    k
}

/// ServerHello + CCS + one ApplicationData record of `appdata_len` bytes, with
/// the server random set to HMAC(secret, client_random || answer).
pub fn build_server_hello(
    secret: &[u8],
    client_random: &[u8; 32],
    session_id: &[u8],
    info: &HelloInfo,
    appdata_len: usize,
) -> Vec<u8> {
    let (group, key) = if info.key_shares.get(&GROUP_X25519MLKEM768) == Some(&MLKEM768_CLIENT_SHARE) {
        let mut k = vec![0u8; MLKEM768_CIPHERTEXT];
        random_bytes(&mut k);
        k.extend_from_slice(&x25519_public());
        (GROUP_X25519MLKEM768, k)
    } else {
        (GROUP_X25519, x25519_public().to_vec())
    };
    let suite = CIPHER_PREFERENCE.iter().copied().find(|s| info.suites.contains(s)).unwrap_or(CIPHER_PREFERENCE[0]);

    let mut ext = Vec::new();
    ext.extend_from_slice(&[0x00, 0x2b, 0x00, 0x02, 0x03, 0x04]); // supported_versions: TLS 1.3
    ext.extend_from_slice(&0x0033u16.to_be_bytes());
    ext.extend_from_slice(&((4 + key.len()) as u16).to_be_bytes());
    ext.extend_from_slice(&group.to_be_bytes());
    ext.extend_from_slice(&(key.len() as u16).to_be_bytes());
    ext.extend_from_slice(&key);

    let mut body = vec![0x03, 0x03];
    body.extend_from_slice(&[0u8; 32]);
    body.push(session_id.len() as u8);
    body.extend_from_slice(session_id);
    body.extend_from_slice(&suite.to_be_bytes());
    body.push(0);
    body.extend_from_slice(&(ext.len() as u16).to_be_bytes());
    body.extend_from_slice(&ext);

    let mut out = vec![RECORD_HANDSHAKE, 0x03, 0x03];
    out.extend_from_slice(&((body.len() + 4) as u16).to_be_bytes());
    out.push(0x02);
    out.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
    out.extend_from_slice(&body);
    out.extend_from_slice(&CCS_FRAME);
    out.extend_from_slice(&[RECORD_APPDATA, 0x03, 0x03]);
    out.extend_from_slice(&(appdata_len as u16).to_be_bytes());
    let start = out.len();
    out.resize(start + appdata_len, 0);
    random_bytes(&mut out[start..]);

    let server_random = hmac(secret, &[client_random, &out]);
    out[RANDOM_OFFSET..RANDOM_OFFSET + 32].copy_from_slice(&server_random);
    out
}

/// Client randoms of accepted hellos; a repeat is a replay probe.
struct ReplayCache {
    seen: HashMap<[u8; 32], Instant>,
    order: VecDeque<([u8; 32], Instant)>,
}

impl ReplayCache {
    fn first_seen(&mut self, r: [u8; 32], now: Instant) -> bool {
        while let Some((k, exp)) = self.order.front().copied() {
            if exp > now {
                break;
            }
            self.order.pop_front();
            if self.seen.get(&k) == Some(&exp) {
                self.seen.remove(&k);
            }
        }
        if self.seen.contains_key(&r) {
            return false;
        }
        if self.seen.len() >= REPLAY_CACHE_SIZE {
            if let Some((k, _)) = self.order.pop_front() {
                self.seen.remove(&k);
            }
        }
        let exp = now + REPLAY_WINDOW;
        self.seen.insert(r, exp);
        self.order.push_back((r, exp));
        true
    }
}

/// Length of the first ApplicationData record in a server's first flight:
/// `None` while more data is needed, `Some(0)` if there is none.
pub fn first_appdata_len(data: &[u8]) -> Option<usize> {
    let mut pos = 0;
    while pos + 5 <= data.len() {
        let len = u16::from_be_bytes([data[pos + 3], data[pos + 4]]) as usize;
        match data[pos] {
            RECORD_APPDATA => return Some(len),
            RECORD_HANDSHAKE | RECORD_CCS => pos += 5 + len,
            _ => return Some(0),
        }
    }
    None
}

/// Measure the first encrypted record the masking site sends after its
/// ServerHello. Only the raw first flight is read.
pub async fn probe_appdata_len(domain: &str) -> io::Result<usize> {
    let hello = client_hello(domain)?;
    let attempt = async {
        let mut s = tcp_connect_host(domain, 443, PROFILE_TIMEOUT).await?;
        s.write_all(&hello).await?;
        let mut flight = Vec::new();
        let mut buf = [0u8; 16384];
        loop {
            let n = s.read(&mut buf).await?;
            if n == 0 {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "closed before ApplicationData"));
            }
            flight.extend_from_slice(&buf[..n]);
            match first_appdata_len(&flight) {
                Some(0) => return Err(io::Error::other("no TLS 1.3 ApplicationData in the first flight")),
                Some(n) => return Ok(n),
                None => {}
            }
        }
    };
    timeout(PROFILE_TIMEOUT, attempt).await.map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "profile timed out"))?
}

pub struct FakeTls {
    pub domain: String,
    appdata_len: Option<usize>,
    replays: Mutex<ReplayCache>,
}

pub enum Outcome<S> {
    /// A real client: the TLS stream and the 64-byte MTProto header read from it.
    Client(Box<TlsStream<S>>, [u8; 64]),
    /// Not ours; already handed to the masking site or redirected.
    Handled,
}

impl FakeTls {
    pub fn new(domain: String, appdata_len: Option<usize>) -> FakeTls {
        FakeTls {
            domain,
            appdata_len: appdata_len.map(|n| n.clamp(APPDATA_MIN, RECORD_MAX)),
            replays: Mutex::new(ReplayCache { seen: HashMap::new(), order: VecDeque::new() }),
        }
    }

    fn appdata_len(&self) -> usize {
        self.appdata_len.unwrap_or_else(|| {
            let (lo, hi) = FALLBACK_APPDATA;
            lo + (random_u64() % (hi - lo + 1) as u64) as usize
        })
    }

    /// Run the server side of the handshake on a fresh client connection.
    pub async fn accept(&self, mut client: TcpStream, secret: &[u8], label: &str) -> io::Result<Outcome<TcpStream>> {
        let mut first = [0u8; 5];
        timeout(IO_TIMEOUT, client.read_exact(&mut first[..1])).await.map_err(|_| to("client hello"))??;
        if first[0] != RECORD_HANDSHAKE {
            log::debug!("[{label}] fake TLS: first byte {:#04x}, HTTP redirect", first[0]);
            let redirect = format!(
                "HTTP/1.1 301 Moved Permanently\r\nLocation: https://{}/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                self.domain
            );
            client.write_all(redirect.as_bytes()).await?;
            return Ok(Outcome::Handled);
        }
        timeout(IO_TIMEOUT, client.read_exact(&mut first[1..])).await.map_err(|_| to("client hello"))??;
        let len = u16::from_be_bytes([first[3], first[4]]) as usize;
        let mut hello = first.to_vec();
        hello.resize(5 + len, 0);
        timeout(IO_TIMEOUT, client.read_exact(&mut hello[5..])).await.map_err(|_| to("client hello"))??;

        let accepted = verify_client_hello(&hello, secret, unix_now());
        let replayed = accepted
            .as_ref()
            .is_some_and(|a| !self.replays.lock().unwrap().first_seen(a.client_random, Instant::now()));
        let Some(a) = accepted.filter(|_| !replayed) else {
            log::info!(
                "[{label}] fake TLS: {} -> masking site {}",
                if replayed { "replayed hello" } else { "hello not signed with the secret" },
                self.domain
            );
            mask(client, &hello, &self.domain).await;
            return Ok(Outcome::Handled);
        };

        let answer =
            build_server_hello(secret, &a.client_random, &a.session_id, &parse_client_hello(&hello), self.appdata_len());
        let (lo, hi) = SERVER_HELLO_DELAY_MS;
        tokio::time::sleep(Duration::from_millis(lo + random_u64() % (hi - lo + 1))).await;
        client.write_all(&answer).await?;

        let mut tls = Box::new(TlsStream::new(client));
        let mut header = [0u8; 64];
        timeout(IO_TIMEOUT, tls.read_exact(&mut header)).await.map_err(|_| to("MTProto header"))??;
        Ok(Outcome::Client(tls, header))
    }
}

fn to(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, format!("no {what}"))
}

/// Hand the connection to the real site, replaying what the client sent.
async fn mask(mut client: TcpStream, sent: &[u8], domain: &str) {
    let mut up = match tcp_connect_host(domain, 443, IO_TIMEOUT).await {
        Ok(s) => s,
        Err(e) => {
            log::warn!("fake TLS: cannot reach masking site {domain}: {e}");
            return;
        }
    };
    if up.write_all(sent).await.is_ok() {
        let _ = tokio::io::copy_bidirectional(&mut client, &mut up).await;
    }
}

// ---------------------------------------------------------------------------
// Client side (tg-probe)

/// Sign a ClientHello for `domain` with `secret`, as a Telegram client does.
#[allow(dead_code)] // used by tg-probe
pub fn signed_client_hello(secret: &[u8], domain: &str, now: i64) -> io::Result<Vec<u8>> {
    let mut hello = client_hello(domain)?;
    if hello.len() < 43 || hello[0] != RECORD_HANDSHAKE {
        return Err(io::Error::other("unexpected ClientHello"));
    }
    hello[RANDOM_OFFSET..RANDOM_OFFSET + 32].fill(0);
    let mac = hmac(secret, &[&hello]);
    let mut random = mac;
    let ts = (now as u32).to_le_bytes();
    for i in 0..4 {
        random[28 + i] ^= ts[i];
    }
    hello[RANDOM_OFFSET..RANDOM_OFFSET + 32].copy_from_slice(&random);
    Ok(hello)
}

/// Read the proxy's ServerHello flight and check its signature.
#[allow(dead_code)] // used by tg-probe
pub async fn client_handshake<S: AsyncRead + AsyncWrite + Unpin>(
    mut s: S,
    secret: &[u8],
    domain: &str,
) -> io::Result<TlsStream<S>> {
    let hello = signed_client_hello(secret, domain, unix_now())?;
    s.write_all(&hello).await?;
    let mut flight = Vec::new();
    for expect in [RECORD_HANDSHAKE, RECORD_CCS, RECORD_APPDATA] {
        let mut h = [0u8; 5];
        s.read_exact(&mut h).await?;
        if h[0] != expect {
            return Err(io::Error::other(format!("expected TLS record {expect:#04x}, got {:#04x}", h[0])));
        }
        let mut body = vec![0u8; u16::from_be_bytes([h[3], h[4]]) as usize];
        s.read_exact(&mut body).await?;
        flight.extend_from_slice(&h);
        flight.extend_from_slice(&body);
    }
    if flight.len() < RANDOM_OFFSET + 32 {
        return Err(io::Error::other("ServerHello too short"));
    }
    let mut got = [0u8; 32];
    got.copy_from_slice(&flight[RANDOM_OFFSET..RANDOM_OFFSET + 32]);
    flight[RANDOM_OFFSET..RANDOM_OFFSET + 32].fill(0);
    let want = hmac(secret, &[&hello[RANDOM_OFFSET..RANDOM_OFFSET + 32], &flight]);
    if got != want {
        return Err(io::Error::other("ServerHello not signed with the secret"));
    }
    Ok(TlsStream::new(s))
}

// ---------------------------------------------------------------------------
// The stream inside TLS records, used by both sides

/// Reads the payload of ApplicationData records (skipping ChangeCipherSpec) and
/// writes data as ApplicationData records of at most 16 KB.
pub struct TlsStream<S> {
    inner: S,
    header: [u8; 5],
    header_len: usize,
    payload_left: usize,
    skip_left: usize,
    eof: bool,
    out: Vec<u8>,
    out_pos: usize,
}

impl<S> TlsStream<S> {
    pub fn new(inner: S) -> TlsStream<S> {
        TlsStream { inner, header: [0; 5], header_len: 0, payload_left: 0, skip_left: 0, eof: false, out: Vec::new(), out_pos: 0 }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for TlsStream<S> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let me = &mut *self;
        loop {
            if me.eof || buf.remaining() == 0 {
                return Poll::Ready(Ok(()));
            }
            if me.payload_left > 0 {
                let want = me.payload_left.min(buf.remaining());
                let mut sub = ReadBuf::new(buf.initialize_unfilled_to(want));
                ready!(Pin::new(&mut me.inner).poll_read(cx, &mut sub))?;
                let n = sub.filled().len();
                if n == 0 {
                    return Poll::Ready(Err(io::Error::new(io::ErrorKind::UnexpectedEof, "TLS record cut short")));
                }
                buf.advance(n);
                me.payload_left -= n;
                return Poll::Ready(Ok(()));
            }
            if me.skip_left > 0 {
                let mut scratch = [0u8; 64];
                let want = me.skip_left.min(scratch.len());
                let mut sub = ReadBuf::new(&mut scratch[..want]);
                ready!(Pin::new(&mut me.inner).poll_read(cx, &mut sub))?;
                let n = sub.filled().len();
                if n == 0 {
                    return Poll::Ready(Err(io::Error::new(io::ErrorKind::UnexpectedEof, "TLS record cut short")));
                }
                me.skip_left -= n;
                continue;
            }
            // Read a record header.
            let mut sub = ReadBuf::new(&mut me.header[me.header_len..]);
            ready!(Pin::new(&mut me.inner).poll_read(cx, &mut sub))?;
            let n = sub.filled().len();
            if n == 0 {
                if me.header_len == 0 {
                    me.eof = true;
                    return Poll::Ready(Ok(()));
                }
                return Poll::Ready(Err(io::Error::new(io::ErrorKind::UnexpectedEof, "TLS header cut short")));
            }
            me.header_len += n;
            if me.header_len < 5 {
                continue;
            }
            me.header_len = 0;
            let len = u16::from_be_bytes([me.header[3], me.header[4]]) as usize;
            match me.header[0] {
                RECORD_APPDATA => me.payload_left = len,
                RECORD_CCS => me.skip_left = len,
                // An alert or anything else ends the stream.
                _ => me.eof = true,
            }
        }
    }
}

impl<S: AsyncWrite + Unpin> TlsStream<S> {
    fn poll_drain(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        while self.out_pos < self.out.len() {
            let n = ready!(Pin::new(&mut self.inner).poll_write(cx, &self.out[self.out_pos..]))?;
            if n == 0 {
                return Poll::Ready(Err(io::ErrorKind::WriteZero.into()));
            }
            self.out_pos += n;
        }
        self.out.clear();
        self.out_pos = 0;
        Poll::Ready(Ok(()))
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for TlsStream<S> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, data: &[u8]) -> Poll<io::Result<usize>> {
        let me = &mut *self;
        ready!(me.poll_drain(cx))?;
        if data.is_empty() {
            return Poll::Ready(Ok(0));
        }
        let mut taken = 0;
        // Wrap up to 4 records at once so large writes are not one syscall per 16 KB.
        while taken < data.len() && taken < 4 * RECORD_MAX {
            let chunk = &data[taken..(taken + RECORD_MAX).min(data.len())];
            me.out.extend_from_slice(&[RECORD_APPDATA, 0x03, 0x03]);
            me.out.extend_from_slice(&(chunk.len() as u16).to_be_bytes());
            me.out.extend_from_slice(chunk);
            taken += chunk.len();
        }
        // Push what we can now; the rest goes out on the next write or flush.
        if let Poll::Ready(Err(e)) = me.poll_drain(cx) {
            return Poll::Ready(Err(e));
        }
        Poll::Ready(Ok(taken))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        ready!(self.poll_drain(cx))?;
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        ready!(self.poll_drain(cx))?;
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: [u8; 16] = [0x42; 16];

    #[test]
    fn hello_roundtrip_and_checks() {
        let now = unix_now();
        let hello = signed_client_hello(&SECRET, "example.com", now).unwrap();
        let a = verify_client_hello(&hello, &SECRET, now).expect("accepted");
        assert_eq!(a.session_id.len(), 32);
        assert!(verify_client_hello(&hello, &[0x43; 16], now).is_none(), "wrong secret");
        assert!(verify_client_hello(&hello, &SECRET, now + 121).is_none(), "too old");
        assert!(verify_client_hello(&hello, &SECRET, now + 119).is_some());
        let mut bad = hello.clone();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        assert!(verify_client_hello(&bad, &SECRET, now).is_none(), "tampered");
        let info = parse_client_hello(&hello);
        assert!(info.suites.contains(&0x1301));
        assert!(info.key_shares.contains_key(&GROUP_X25519));
    }

    #[test]
    fn replay_cache() {
        let mut c = ReplayCache { seen: HashMap::new(), order: VecDeque::new() };
        let now = Instant::now();
        assert!(c.first_seen([1; 32], now));
        assert!(!c.first_seen([1; 32], now + Duration::from_secs(100)));
        assert!(c.first_seen([1; 32], now + REPLAY_WINDOW + Duration::from_secs(1)));
    }

    #[test]
    fn appdata_len_parsing() {
        let mut f = vec![0x16, 3, 3, 0, 2, 0, 0, 0x14, 3, 3, 0, 1, 1, 0x17, 3, 3, 0x01, 0x00];
        assert_eq!(first_appdata_len(&f), Some(256));
        f.truncate(10);
        assert_eq!(first_appdata_len(&f), None);
        assert_eq!(first_appdata_len(&[0x15, 3, 3, 0, 2]), Some(0));
    }

    #[tokio::test]
    async fn full_handshake_and_stream() {
        let (client_io, server_io) = tokio::io::duplex(1 << 20);
        let ft = FakeTls::new("example.com".into(), Some(100));
        let server = async move {
            // Same steps as accept(), on a duplex pipe.
            let mut s = server_io;
            let mut h = [0u8; 5];
            s.read_exact(&mut h).await.unwrap();
            let mut hello = h.to_vec();
            hello.resize(5 + u16::from_be_bytes([h[3], h[4]]) as usize, 0);
            s.read_exact(&mut hello[5..]).await.unwrap();
            let a = verify_client_hello(&hello, &SECRET, unix_now()).unwrap();
            let ans = build_server_hello(&SECRET, &a.client_random, &a.session_id, &parse_client_hello(&hello), ft.appdata_len());
            assert_eq!(first_appdata_len(&ans), Some(100));
            s.write_all(&ans).await.unwrap();
            let mut t = TlsStream::new(s);
            let mut got = vec![0u8; 40000];
            t.read_exact(&mut got).await.unwrap();
            t.write_all(&got).await.unwrap();
            t.flush().await.unwrap();
        };
        let client = async move {
            let mut t = client_handshake(client_io, &SECRET, "example.com").await.unwrap();
            let data: Vec<u8> = (0..40000u32).map(|i| i as u8).collect();
            // A CCS record first, as real clients send.
            t.inner.write_all(&CCS_FRAME).await.unwrap();
            t.write_all(&data).await.unwrap();
            t.flush().await.unwrap();
            let mut back = vec![0u8; 40000];
            t.read_exact(&mut back).await.unwrap();
            assert_eq!(back, data);
        };
        tokio::join!(server, client);
    }

    #[test]
    fn ee_format() {
        assert_eq!(ee_secret(&[0; 16], "a.b"), format!("ee{}612e62", "0".repeat(32)));
    }
}
