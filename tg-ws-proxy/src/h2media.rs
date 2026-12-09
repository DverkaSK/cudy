//! Media over HTTP/2 to the Cloudflare-proxied domains (upstream `proxy/cf_h2.py`).
//!
//! This is Telegram's HTTP transport: every MTProto packet from the client becomes
//! the body of `POST https://kws{dc}.<domain>/api`, and the body of the 200 reply is
//! one packet back. All media connections to one host share a single HTTP/2
//! connection (a "lane"); each client connection is a "channel" on it.
//!
//! HTTP answers only requests, so when the client has nothing to send the server
//! cannot push. Like upstream, a channel then replays its last encrypted packet as
//! a poll: Telegram drops the duplicate message but answers with what it holds.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use ctr::cipher::StreamCipher;
use h2::client::SendRequest;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, Notify, OwnedSemaphorePermit, Semaphore};
use tokio::time::timeout;

use crate::cfproxy::CfProxy;
use crate::net::{tcp_connect_host, timed_out, tls_wrap_h2};
use crate::obfs::{random_bytes, random_u64, Cipher, Proto};

pub const MAX_PACKET: usize = 4 * 1024 * 1024;
const MAX_PLAIN_PADDING: usize = 256;
const MAX_CHANNEL_REQUESTS: usize = 8;
const MAX_CHANNEL_BYTES: usize = 8 * 1024 * 1024;
const MAX_LANE_REQUESTS: usize = 64;
const MAX_LANE_BYTES: usize = 32 * 1024 * 1024;
const DOMAIN_COOLDOWN: Duration = Duration::from_secs(30);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(65);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const SETUP_TIMEOUT: Duration = Duration::from_secs(8);
const STREAM_WINDOW: u32 = 256 * 1024;
const CONNECTION_WINDOW: u32 = 4 * 1024 * 1024;
const REPLAY_IDLE: Duration = Duration::from_secs(1);
const REPLAY_OVERDUE: Duration = Duration::from_secs(3);
const REPLAY_CHECK: Duration = Duration::from_millis(250);
const REPLAY_MAX_AGE: Duration = Duration::from_secs(30);
const REPLAY_RETRY: Duration = Duration::from_secs(2);
const REPLAY_MAX_ATTEMPTS: u32 = 3;
const REPLAY_MAX_BYTES: usize = 64 * 1024;

/// DCs the Cloudflare domains serve.
fn supported(dc: u16) -> bool {
    matches!(dc, 1..=5 | 203)
}

// ---------------------------------------------------------------------------
// Client framing

/// Read one packet from the client and strip its transport framing.
/// Returns the packet and the quick-ack flag.
pub async fn read_packet<R: AsyncRead + Unpin>(
    r: &mut R,
    dec: &mut Cipher,
    proto: Proto,
) -> io::Result<(Vec<u8>, bool)> {
    async fn plain<R: AsyncRead + Unpin>(r: &mut R, dec: &mut Cipher, n: usize) -> io::Result<Vec<u8>> {
        let mut b = vec![0u8; n];
        r.read_exact(&mut b).await?;
        dec.apply_keystream(&mut b);
        Ok(b)
    }
    let (len, quick) = if proto == Proto::Abridged {
        let first = plain(r, dec, 1).await?[0];
        let mut words = (first & 0x7f) as usize;
        if words == 0x7f {
            let b = plain(r, dec, 3).await?;
            words = u32::from_le_bytes([b[0], b[1], b[2], 0]) as usize;
        }
        (words * 4, first & 0x80 != 0)
    } else {
        let b = plain(r, dec, 4).await?;
        let v = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        ((v & 0x7fff_ffff) as usize, v & 0x8000_0000 != 0)
    };
    let limit = MAX_PACKET + if proto == Proto::Padded { MAX_PLAIN_PADDING } else { 0 };
    if !(24..=limit).contains(&len) {
        return Err(io::Error::other(format!("packet length out of range: {len}")));
    }
    let mut body = plain(r, dec, len).await?;
    if proto == Proto::Padded {
        let (packet_len, max_padding) = if body[..8] == [0; 8] {
            let inner = u32::from_le_bytes([body[16], body[17], body[18], body[19]]) as usize;
            (20usize.saturating_add(inner), MAX_PLAIN_PADDING)
        } else {
            (24 + ((len - 24) / 16) * 16, 15)
        };
        if !(24..=len).contains(&packet_len) || len - packet_len > max_padding {
            return Err(io::Error::other(format!("bad padded packet: frame {len}, packet {packet_len}")));
        }
        body.truncate(packet_len);
    }
    if body.len() % 4 != 0 || body.len() > MAX_PACKET {
        return Err(io::Error::other("packet not aligned to 4 bytes"));
    }
    Ok((body, quick))
}

/// Frame a packet from Telegram for the client's transport.
pub fn encode_reply(body: &[u8], proto: Proto) -> io::Result<Vec<u8>> {
    if body.is_empty() || body.len() % 4 != 0 || body.len() > MAX_PACKET {
        return Err(io::Error::other(format!("bad reply length {}", body.len())));
    }
    let mut out = Vec::with_capacity(body.len() + 8);
    match proto {
        Proto::Abridged => {
            let words = body.len() / 4;
            if words < 0x7f {
                out.push(words as u8);
            } else {
                out.push(0x7f);
                out.extend_from_slice(&(words as u32).to_le_bytes()[..3]);
            }
            out.extend_from_slice(body);
        }
        Proto::Intermediate => {
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(body);
        }
        Proto::Padded => {
            let pad = (random_u64() % 4) as usize;
            out.extend_from_slice(&((body.len() + pad) as u32).to_le_bytes());
            out.extend_from_slice(body);
            let mut p = [0u8; 3];
            random_bytes(&mut p[..pad]);
            out.extend_from_slice(&p[..pad]);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Lane: one HTTP/2 connection to one host

enum PostError {
    /// Telegram or the edge refused: the client must see this MTProto error code.
    Transport(i32),
    /// The lane is broken or the reply is unusable.
    Failed(io::Error),
}

impl From<h2::Error> for PostError {
    fn from(e: h2::Error) -> Self {
        PostError::Failed(io::Error::other(e.to_string()))
    }
}

impl From<io::Error> for PostError {
    fn from(e: io::Error) -> Self {
        PostError::Failed(e)
    }
}

struct Conn {
    sender: SendRequest<Bytes>,
    dead: Arc<AtomicBool>,
}

struct Lane {
    host: String,
    id: u64,
    conn: tokio::sync::Mutex<Option<Conn>>,
    failed_until: Mutex<Option<Instant>>,
    requests: Arc<Semaphore>,
    bytes: Arc<Semaphore>,
    connections: AtomicU64,
}

impl Lane {
    fn new(host: String, id: u64) -> Arc<Lane> {
        Arc::new(Lane {
            host,
            id,
            conn: tokio::sync::Mutex::new(None),
            failed_until: Mutex::new(None),
            requests: Arc::new(Semaphore::new(MAX_LANE_REQUESTS)),
            bytes: Arc::new(Semaphore::new(MAX_LANE_BYTES)),
            connections: AtomicU64::new(0),
        })
    }

    fn failed(&self) -> bool {
        self.failed_until.lock().unwrap().is_some_and(|t| Instant::now() < t)
    }

    fn mark_failed(&self) {
        *self.failed_until.lock().unwrap() = Some(Instant::now() + DOMAIN_COOLDOWN);
    }

    /// A sender on a live connection, connecting if there is none.
    async fn sender(&self) -> io::Result<SendRequest<Bytes>> {
        let mut slot = self.conn.lock().await;
        if let Some(c) = slot.as_ref() {
            if !c.dead.load(Ordering::Relaxed) {
                return Ok(c.sender.clone());
            }
        }
        *slot = None;
        let tcp = tcp_connect_host(&self.host, 443, CONNECT_TIMEOUT).await?;
        let tls = tls_wrap_h2(tcp, &self.host, CONNECT_TIMEOUT).await?;
        let mut builder = h2::client::Builder::new();
        builder
            .enable_push(false)
            .initial_window_size(STREAM_WINDOW)
            .initial_connection_window_size(CONNECTION_WINDOW);
        let (sender, connection) = timeout(CONNECT_TIMEOUT, builder.handshake::<_, Bytes>(tls))
        .await
        .map_err(|_| timed_out("h2 handshake"))?
        .map_err(|e| io::Error::other(e.to_string()))?;
        let dead = Arc::new(AtomicBool::new(false));
        let n = self.connections.fetch_add(1, Ordering::Relaxed) + 1;
        log::debug!("H2 lane {} connection {n} to {}", self.id, self.host);
        let (flag, host) = (dead.clone(), self.host.clone());
        tokio::spawn(async move {
            if let Err(e) = connection.await {
                log::debug!("H2 connection to {host} ended: {e}");
            }
            flag.store(true, Ordering::Relaxed);
        });
        *slot = Some(Conn { sender: sender.clone(), dead });
        Ok(sender)
    }

    fn request(&self, method: http::Method) -> http::Request<()> {
        http::Request::builder()
            .method(method)
            .uri(format!("https://{}/api", self.host))
            .header("content-type", "application/octet-stream")
            .header("accept-encoding", "identity")
            .body(())
            .expect("valid request")
    }

    /// Check that the host serves HTTP/2 at /api before using it.
    async fn preflight(&self) -> io::Result<()> {
        let sender = self.sender().await?;
        let mut sender = timeout(CONNECT_TIMEOUT, sender.ready())
            .await
            .map_err(|_| timed_out("h2 ready"))?
            .map_err(|e| io::Error::other(e.to_string()))?;
        let (resp, _) =
            sender.send_request(self.request(http::Method::HEAD), true).map_err(|e| io::Error::other(e.to_string()))?;
        let resp = timeout(CONNECT_TIMEOUT, resp)
            .await
            .map_err(|_| timed_out("h2 preflight"))?
            .map_err(|e| io::Error::other(e.to_string()))?;
        let status = resp.status().as_u16();
        if (200..300).contains(&status) || status == 405 || status == 501 {
            Ok(())
        } else {
            Err(io::Error::other(format!("preflight HTTP {status}")))
        }
    }

    /// One packet up, one packet (or nothing) down. `on_headers` fires when the
    /// reply starts, which tells the channel the request is no longer overdue.
    async fn post(&self, body: Bytes, on_headers: impl FnOnce()) -> Result<Vec<u8>, PostError> {
        let r = self.post_inner(body, on_headers).await;
        if let Err(PostError::Failed(_)) = &r {
            self.mark_failed();
        }
        r
    }

    async fn post_inner(&self, body: Bytes, on_headers: impl FnOnce()) -> Result<Vec<u8>, PostError> {
        let sender = self.sender().await?;
        let mut sender = timeout(REQUEST_TIMEOUT, sender.ready()).await.map_err(|_| timed_out("h2 stream slot"))??;
        let (resp, mut stream) = sender.send_request(self.request(http::Method::POST), false)?;
        send_body(&mut stream, body).await?;
        let resp = timeout(REQUEST_TIMEOUT, resp).await.map_err(|_| timed_out("h2 response"))??;
        on_headers();
        let status = resp.status().as_u16();
        let ray = resp.headers().get("cf-ray").and_then(|v| v.to_str().ok()).unwrap_or("-").to_string();
        if matches!(status, 403 | 404 | 429 | 444) {
            log::warn!("H2 {}: HTTP {status} cf-ray {ray}", self.host);
            return Err(PostError::Transport(-(status as i32)));
        }
        if status != 200 {
            return Err(PostError::Failed(io::Error::other(format!("HTTP {status} cf-ray {ray}"))));
        }
        let ctype = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("");
        if ctype.to_ascii_lowercase().contains("text/html") {
            return Err(PostError::Failed(io::Error::other("HTML instead of MTProto")));
        }
        let declared: Option<usize> =
            resp.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
        if declared.is_some_and(|n| n > MAX_PACKET) {
            return Err(PostError::Failed(io::Error::other("reply larger than a packet")));
        }
        let mut recv = resp.into_body();
        let mut content = Vec::with_capacity(declared.unwrap_or(0));
        loop {
            let chunk = match timeout(REQUEST_TIMEOUT, recv.data()).await {
                Err(_) => return Err(PostError::Failed(timed_out("h2 body"))),
                Ok(None) => break,
                Ok(Some(c)) => c?,
            };
            let _ = recv.flow_control().release_capacity(chunk.len());
            if content.len() + chunk.len() > MAX_PACKET {
                return Err(PostError::Failed(io::Error::other("reply larger than a packet")));
            }
            content.extend_from_slice(&chunk);
        }
        if declared.is_some_and(|n| n != content.len()) {
            return Err(PostError::Failed(io::Error::other("incomplete reply body")));
        }
        if content.len() % 4 != 0 {
            return Err(PostError::Failed(io::Error::other("reply not aligned to 4 bytes")));
        }
        if content.len() == 4 {
            let code = i32::from_le_bytes([content[0], content[1], content[2], content[3]]);
            if code < 0 {
                return Err(PostError::Transport(code));
            }
        }
        Ok(content)
    }
}

async fn send_body(stream: &mut h2::SendStream<Bytes>, mut data: Bytes) -> Result<(), PostError> {
    while !data.is_empty() {
        stream.reserve_capacity(data.len());
        let cap = match timeout(REQUEST_TIMEOUT, std::future::poll_fn(|cx| stream.poll_capacity(cx))).await {
            Err(_) => return Err(PostError::Failed(timed_out("h2 upload window"))),
            Ok(None) => return Err(PostError::Failed(io::Error::other("h2 stream closed during upload"))),
            Ok(Some(c)) => c?,
        };
        if cap == 0 {
            continue;
        }
        let chunk = data.split_to(cap.min(data.len()));
        stream.send_data(chunk, data.is_empty())?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Pool of lanes

pub struct H2Pool {
    cf: Arc<CfProxy>,
    lanes: Mutex<HashMap<String, Arc<Lane>>>,
    setup_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    failed_until: Mutex<HashMap<String, Instant>>,
    setup_retry_after: Mutex<HashMap<u16, Instant>>,
    next_lane: AtomicU64,
}

impl H2Pool {
    pub fn new(cf: Arc<CfProxy>) -> Arc<H2Pool> {
        Arc::new(H2Pool {
            cf,
            lanes: Mutex::new(HashMap::new()),
            setup_locks: Mutex::new(HashMap::new()),
            failed_until: Mutex::new(HashMap::new()),
            setup_retry_after: Mutex::new(HashMap::new()),
            next_lane: AtomicU64::new(0),
        })
    }

    /// Whether HTTP/2 is worth trying now: upstream uses it only while TLS to
    /// the Cloudflare domains works at least as often as plain HTTP.
    pub fn usable(&self, dc: u16) -> bool {
        supported(dc)
            && self.cf.prefers_tls()
            && !self.setup_retry_after.lock().unwrap().get(&dc).is_some_and(|t| Instant::now() < *t)
    }

    /// A lane for a media connection to `dc`, or `None` to use WebSocket instead.
    pub async fn open(&self, dc: u16, label: &str) -> Option<(Arc<LaneRef>, String)> {
        if !self.usable(dc) {
            return None;
        }
        match timeout(SETUP_TIMEOUT, self.open_inner(dc, label)).await {
            Ok(r) => r,
            Err(_) => {
                self.setup_retry_after.lock().unwrap().insert(dc, Instant::now() + DOMAIN_COOLDOWN);
                log::warn!("[{label}] H2 setup for DC{dc} timed out; WebSocket for {}s", DOMAIN_COOLDOWN.as_secs());
                None
            }
        }
    }

    async fn open_inner(&self, dc: u16, label: &str) -> Option<(Arc<LaneRef>, String)> {
        let (domains, _) = self.cf.candidates(dc);
        for base in domains {
            let host = format!("kws{dc}.{base}");
            if self.failed_until.lock().unwrap().get(&host).is_some_and(|t| Instant::now() < *t) {
                continue;
            }
            let lock = self.setup_locks.lock().unwrap().entry(host.clone()).or_default().clone();
            let _guard = lock.lock().await;
            let existing = self.lanes.lock().unwrap().get(&host).cloned();
            let lane = match existing {
                Some(l) if l.failed() => continue,
                Some(l) => l,
                None => {
                    let id = self.next_lane.fetch_add(1, Ordering::Relaxed) + 1;
                    let lane = Lane::new(host.clone(), id);
                    if let Err(e) = lane.preflight().await {
                        log::warn!("[{label}] H2 preflight {host} failed: {e}");
                        self.failed_until.lock().unwrap().insert(host, Instant::now() + DOMAIN_COOLDOWN);
                        continue;
                    }
                    self.lanes.lock().unwrap().insert(host.clone(), lane.clone());
                    lane
                }
            };
            self.cf.set_current(dc, &base);
            return Some((Arc::new(LaneRef(lane)), host));
        }
        log::debug!("[{label}] H2 DC{dc} unavailable");
        None
    }
}

/// A lane handed to one client connection.
pub struct LaneRef(Arc<Lane>);

// ---------------------------------------------------------------------------
// Channel: one client connection on a lane

struct Last {
    seq: u64,
    body: Bytes,
    sent_at: Instant,
    attempts: u32,
    last_attempt: Option<Instant>,
    reply_id: Option<Vec<u8>>,
}

#[derive(Default)]
struct ChState {
    /// Requests in flight: sequence number -> (sent at, headers seen).
    pending: HashMap<u64, (Instant, bool, bool)>,
    last: Option<Last>,
    last_progress: Option<Instant>,
    queued_replies: usize,
    delivering: bool,
    next_seq: u64,
}

impl ChState {
    fn replay_pending(&self) -> bool {
        self.pending.values().any(|(_, _, replay)| *replay)
    }

    /// Mirrors upstream's `_replay_due` for the newest packet.
    fn replay_due(&self, now: Instant) -> bool {
        let Some(last) = &self.last else { return false };
        if now.duration_since(last.sent_at) > REPLAY_MAX_AGE || last.attempts >= REPLAY_MAX_ATTEMPTS {
            return false;
        }
        if self.queued_replies > 0 || self.delivering || self.replay_pending() {
            return false;
        }
        if last.last_attempt.is_some_and(|t| now.duration_since(t) < REPLAY_RETRY) {
            return false;
        }
        let overdue = self.pending.get(&last.seq).is_some_and(|(sent, headers, _)| {
            !headers && now.duration_since(*sent) >= REPLAY_OVERDUE
        });
        if overdue {
            return true;
        }
        if !self.pending.is_empty() {
            return false;
        }
        let idle = self.last_progress.map_or(Duration::MAX, |t| now.duration_since(t));
        !(last.last_attempt.is_some() && idle < REPLAY_IDLE)
    }
}

enum Down {
    Reply(Vec<u8>),
    Error(i32),
    Failed(io::Error),
}

struct Channel {
    lane: Arc<Lane>,
    state: Mutex<ChState>,
    requests: Arc<Semaphore>,
    bytes: Arc<Semaphore>,
    tx: mpsc::UnboundedSender<Down>,
    wake: Notify,
}

impl Channel {
    /// Send a packet as a request, waiting for room unless it is a replay.
    async fn send(self: &Arc<Self>, body: Bytes, replay: bool) -> io::Result<bool> {
        let n = body.len() as u32;
        let permits: (OwnedSemaphorePermit, OwnedSemaphorePermit, OwnedSemaphorePermit, OwnedSemaphorePermit) =
            if replay {
                let (Ok(a), Ok(b), Ok(c), Ok(d)) = (
                    self.requests.clone().try_acquire_owned(),
                    self.bytes.clone().try_acquire_many_owned(n),
                    self.lane.requests.clone().try_acquire_owned(),
                    self.lane.bytes.clone().try_acquire_many_owned(n),
                ) else {
                    return Ok(false);
                };
                (a, b, c, d)
            } else {
                let acquire = async {
                    let a = self.requests.clone().acquire_owned().await.map_err(io::Error::other)?;
                    let b = self.bytes.clone().acquire_many_owned(n).await.map_err(io::Error::other)?;
                    let c = self.lane.requests.clone().acquire_owned().await.map_err(io::Error::other)?;
                    let d = self.lane.bytes.clone().acquire_many_owned(n).await.map_err(io::Error::other)?;
                    Ok::<_, io::Error>((a, b, c, d))
                };
                timeout(REQUEST_TIMEOUT, acquire).await.map_err(|_| timed_out("h2 upload capacity"))??
            };
        let now = Instant::now();
        let seq = {
            let mut st = self.state.lock().unwrap();
            let seq = if replay {
                let Some(last) = st.last.as_mut() else { return Ok(false) };
                last.attempts += 1;
                last.last_attempt = Some(now);
                last.seq
            } else {
                st.next_seq += 1;
                let seq = st.next_seq;
                // Only encrypted packets (non-zero auth key id) can be replayed.
                if body.len() <= REPLAY_MAX_BYTES && body[..8] != [0; 8] {
                    st.last = Some(Last {
                        seq,
                        body: body.clone(),
                        sent_at: now,
                        attempts: 0,
                        last_attempt: None,
                        reply_id: None,
                    });
                }
                seq
            };
            st.pending.insert(seq ^ if replay { 1 << 63 } else { 0 }, (now, false, replay));
            seq
        };
        let me = self.clone();
        tokio::spawn(async move {
            let _permits = permits;
            let key = seq ^ if replay { 1 << 63 } else { 0 };
            let headers_me = me.clone();
            let r = me
                .lane
                .post(body, move || {
                    let mut st = headers_me.state.lock().unwrap();
                    if let Some(p) = st.pending.get_mut(&key) {
                        p.1 = true;
                    }
                    st.last_progress = Some(Instant::now());
                })
                .await;
            let msg = {
                let mut st = me.state.lock().unwrap();
                st.pending.remove(&key);
                st.last_progress = Some(Instant::now());
                match r {
                    Ok(reply) if reply.is_empty() => None,
                    Ok(reply) => {
                        if let Some(last) = st.last.as_mut().filter(|l| l.seq == seq) {
                            let id = reply[..reply.len().min(24)].to_vec();
                            if last.reply_id.as_ref() != Some(&id) {
                                last.reply_id = Some(id);
                                last.attempts = 0;
                            }
                        }
                        st.queued_replies += 1;
                        Some(Down::Reply(reply))
                    }
                    Err(PostError::Transport(code)) => Some(Down::Error(code)),
                    Err(PostError::Failed(e)) => Some(Down::Failed(e)),
                }
            };
            if let Some(m) = msg {
                let _ = me.tx.send(m);
            }
            me.wake.notify_one();
        });
        Ok(true)
    }

    async fn recover(self: Arc<Self>) {
        loop {
            let _ = timeout(REPLAY_CHECK, self.wake.notified()).await;
            let body = {
                let st = self.state.lock().unwrap();
                if !st.replay_due(Instant::now()) {
                    continue;
                }
                st.last.as_ref().map(|l| l.body.clone())
            };
            if let Some(body) = body {
                let _ = self.send(body, true).await;
            }
        }
    }
}

/// Relay one client media connection over a lane. Returns why it ended and the
/// bytes moved each way.
pub async fn bridge<C: AsyncRead + AsyncWrite + Unpin>(
    client: C,
    proto: Proto,
    mut clt_dec: Cipher,
    mut clt_enc: Cipher,
    lane: Arc<LaneRef>,
) -> (io::Result<&'static str>, u64, u64) {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let ch = Arc::new(Channel {
        lane: lane.0.clone(),
        state: Mutex::new(ChState::default()),
        requests: Arc::new(Semaphore::new(MAX_CHANNEL_REQUESTS)),
        bytes: Arc::new(Semaphore::new(MAX_CHANNEL_BYTES)),
        tx,
        wake: Notify::new(),
    });
    let (mut cr, mut cw) = tokio::io::split(client);
    let mut up = 0u64;
    let mut down = 0u64;
    let recover = tokio::spawn(ch.clone().recover());

    let upload = async {
        loop {
            let (body, _quick) = match read_packet(&mut cr, &mut clt_dec, proto).await {
                Ok(x) => x,
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok("client closed"),
                Err(e) => return Err(e),
            };
            up += body.len() as u64;
            ch.send(Bytes::from(body), false).await?;
        }
    };
    let download = async {
        while let Some(m) = rx.recv().await {
            let (body, end) = match m {
                Down::Reply(b) => {
                    let mut st = ch.state.lock().unwrap();
                    st.queued_replies -= 1;
                    st.delivering = true;
                    (b, None)
                }
                Down::Error(code) => (code.to_le_bytes().to_vec(), Some(code)),
                Down::Failed(e) => return Err(e),
            };
            let mut framed = encode_reply(&body, proto)?;
            clt_enc.apply_keystream(&mut framed);
            let r = async {
                cw.write_all(&framed).await?;
                cw.flush().await
            }
            .await;
            ch.state.lock().unwrap().delivering = false;
            r?;
            down += body.len() as u64;
            ch.wake.notify_one();
            if let Some(code) = end {
                log::info!("H2 {}: transport error {code} passed to the client", ch.lane.host);
                return Ok("telegram error");
            }
        }
        Ok("h2 channel closed")
    };
    let reason = tokio::select! {
        r = upload => r,
        r = download => r,
    };
    recover.abort();
    let _ = cw.shutdown().await;
    (reason, up, down)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::obfs::{accept_client, make_header};

    fn pair(proto: Proto) -> (Cipher, Cipher) {
        let (header, client) = make_header(proto, 2, None);
        let server = accept_client(&header, None).unwrap();
        (client.enc, server.ciphers.dec)
    }

    async fn roundtrip(proto: Proto, framed: Vec<u8>) -> io::Result<(Vec<u8>, bool)> {
        let (mut enc, mut dec) = pair(proto);
        let mut wire = framed;
        enc.apply_keystream(&mut wire);
        read_packet(&mut &wire[..], &mut dec, proto).await
    }

    #[tokio::test]
    async fn reads_every_transport() {
        let body: Vec<u8> = (0..40u8).collect();
        let mut ab = vec![10u8 | 0x80];
        ab.extend_from_slice(&body);
        assert_eq!(roundtrip(Proto::Abridged, ab).await.unwrap(), (body.clone(), true));

        let mut im = 40u32.to_le_bytes().to_vec();
        im.extend_from_slice(&body);
        assert_eq!(roundtrip(Proto::Intermediate, im).await.unwrap(), (body.clone(), false));

        // Encrypted packet (non-zero key id) with 3 bytes of padding.
        let mut pd = 43u32.to_le_bytes().to_vec();
        pd.extend_from_slice(&body);
        pd.extend_from_slice(&[9, 9, 9]);
        assert_eq!(roundtrip(Proto::Padded, pd).await.unwrap().0, body);

        // Long abridged length.
        let big = vec![1u8; 0x7f * 4 + 8];
        let mut ab = vec![0x7f];
        ab.extend_from_slice(&((big.len() / 4) as u32).to_le_bytes()[..3]);
        ab.extend_from_slice(&big);
        assert_eq!(roundtrip(Proto::Abridged, ab).await.unwrap().0, big);
    }

    #[tokio::test]
    async fn rejects_bad_lengths() {
        let mut im = 8u32.to_le_bytes().to_vec();
        im.extend_from_slice(&[0; 8]);
        assert!(roundtrip(Proto::Intermediate, im).await.is_err());
        let mut im = 26u32.to_le_bytes().to_vec();
        im.extend_from_slice(&[1; 26]);
        assert!(roundtrip(Proto::Intermediate, im).await.is_err());
    }

    #[test]
    fn encodes_replies() {
        let body = vec![5u8; 24];
        assert_eq!(encode_reply(&body, Proto::Abridged).unwrap()[0], 6);
        assert_eq!(&encode_reply(&body, Proto::Intermediate).unwrap()[..4], &24u32.to_le_bytes());
        let p = encode_reply(&body, Proto::Padded).unwrap();
        let n = u32::from_le_bytes(p[..4].try_into().unwrap()) as usize;
        assert!((24..28).contains(&n) && p.len() == 4 + n);
        let long = vec![0u8; 0x80 * 4];
        assert_eq!(&encode_reply(&long, Proto::Abridged).unwrap()[..4], &[0x7f, 0x80, 0, 0]);
        assert!(encode_reply(&[1, 2, 3], Proto::Abridged).is_err());
    }

    fn state_with_last(now: Instant) -> ChState {
        let mut st = ChState::default();
        st.last = Some(Last {
            seq: 1,
            body: Bytes::from_static(&[1; 24]),
            sent_at: now,
            attempts: 0,
            last_attempt: None,
            reply_id: None,
        });
        st
    }

    #[test]
    fn replay_rules() {
        let now = Instant::now();
        let mut st = state_with_last(now);
        // Nothing in flight: poll at once.
        assert!(st.replay_due(now));
        // Original in flight without headers: not before 3 s.
        st.pending.insert(1, (now, false, false));
        assert!(!st.replay_due(now + Duration::from_secs(1)));
        assert!(st.replay_due(now + Duration::from_secs(3)));
        // Headers arrived: the body is coming, no replay.
        st.pending.insert(1, (now, true, false));
        assert!(!st.replay_due(now + Duration::from_secs(5)));
        st.pending.clear();
        // Replies waiting for the client: no replay.
        st.queued_replies = 1;
        assert!(!st.replay_due(now));
        st.queued_replies = 0;
        // Budget and age.
        st.last.as_mut().unwrap().attempts = REPLAY_MAX_ATTEMPTS;
        assert!(!st.replay_due(now));
        st.last.as_mut().unwrap().attempts = 0;
        assert!(!st.replay_due(now + REPLAY_MAX_AGE + Duration::from_secs(1)));
        // After a replay: wait 2 s and 1 s of silence.
        st.last.as_mut().unwrap().last_attempt = Some(now);
        st.last_progress = Some(now + Duration::from_millis(1500));
        assert!(!st.replay_due(now + Duration::from_secs(1)));
        assert!(!st.replay_due(now + Duration::from_millis(2100)));
        assert!(st.replay_due(now + Duration::from_secs(3)));
    }
}
