//! Minimal WebSocket client (RFC 6455): binary messages, ping/pong, close.

use std::io::{self, Cursor};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Chain, ReadHalf, WriteHalf};
use tokio::sync::Mutex;
use tokio::time::timeout;

use crate::net::{timed_out, BoxIo};
use crate::obfs::random_bytes;

const OP_CONT: u8 = 0x0;
const OP_TEXT: u8 = 0x1;
const OP_BINARY: u8 = 0x2;
const OP_CLOSE: u8 = 0x8;
const OP_PING: u8 = 0x9;
const OP_PONG: u8 = 0xA;
const MAX_MESSAGE: usize = 16 * 1024 * 1024;
const MAX_RESPONSE_HEADER: usize = 16 * 1024;

type Reader = BufReader<Chain<Cursor<Vec<u8>>, ReadHalf<BoxIo>>>;

pub struct Ws {
    reader: Reader,
    writer: Arc<Mutex<WriteHalf<BoxIo>>>,
    frag: Vec<u8>,
    closed: bool,
}

/// The server answered the upgrade with something other than 101.
#[derive(Debug)]
pub struct Refused {
    pub status: u16,
    detail: String,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "WS upgrade refused: HTTP {}{}", self.status, self.detail)
    }
}

impl std::error::Error for Refused {}

#[cfg(test)]
impl Refused {
    pub fn for_test(status: u16) -> Refused {
        Refused { status, detail: String::new() }
    }
}

/// HTTP status of a refused upgrade, if that is what `e` is.
pub fn refused_status(e: &io::Error) -> Option<u16> {
    e.get_ref()?.downcast_ref::<Refused>().map(|r| r.status)
}

#[derive(Clone)]
pub struct WsWriter(Arc<Mutex<WriteHalf<BoxIo>>>);

/// Upgrade `io` to a WebSocket. `host` goes into the Host header.
pub async fn connect(mut io: BoxIo, host: &str, path: &str, limit: Duration) -> io::Result<Ws> {
    let mut key = [0u8; 16];
    random_bytes(&mut key);
    let key = base64::engine::general_purpose::STANDARD.encode(key);
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: binary\r\n\r\n"
    );
    let handshake = async {
        io.write_all(req.as_bytes()).await?;
        io.flush().await?;
        let mut buf = Vec::with_capacity(1024);
        let mut chunk = [0u8; 1024];
        let end = loop {
            let n = io.read(&mut chunk).await?;
            if n == 0 {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "closed during WS upgrade"));
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(p) = find(&buf, b"\r\n\r\n") {
                break p + 4;
            }
            if buf.len() > MAX_RESPONSE_HEADER {
                return Err(io::Error::other("WS upgrade response too large"));
            }
        };
        Ok::<_, io::Error>((buf, end))
    };
    let (buf, end) = timeout(limit, handshake).await.map_err(|_| timed_out("ws upgrade"))??;

    let head = String::from_utf8_lossy(&buf[..end]);
    let status: u16 = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    if status != 101 {
        let location = head
            .lines()
            .find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case("location")))
            .map(|(_, v)| format!(" -> {}", v.trim()))
            .unwrap_or_default();
        return Err(io::Error::other(Refused { status, detail: location }));
    }

    let leftover = buf[end..].to_vec();
    let (r, w) = tokio::io::split(io);
    Ok(Ws {
        reader: BufReader::with_capacity(64 * 1024, Cursor::new(leftover).chain(r)),
        writer: Arc::new(Mutex::new(w)),
        frag: Vec::new(),
        closed: false,
    })
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn frame(opcode: u8, payload: &[u8], out: &mut Vec<u8>) {
    out.push(0x80 | opcode);
    let len = payload.len();
    if len < 126 {
        out.push(0x80 | len as u8);
    } else if len <= 0xffff {
        out.push(0x80 | 126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    let mut mask = [0u8; 4];
    random_bytes(&mut mask);
    out.extend_from_slice(&mask);
    let start = out.len();
    out.extend_from_slice(payload);
    apply_mask(&mut out[start..], mask);
}

fn apply_mask(data: &mut [u8], mask: [u8; 4]) {
    let m8 = u64::from_ne_bytes([mask[0], mask[1], mask[2], mask[3], mask[0], mask[1], mask[2], mask[3]]);
    let mut chunks = data.chunks_exact_mut(8);
    for c in &mut chunks {
        let v = u64::from_ne_bytes(c[..].try_into().unwrap()) ^ m8;
        c.copy_from_slice(&v.to_ne_bytes());
    }
    for (i, b) in chunks.into_remainder().iter_mut().enumerate() {
        *b ^= mask[i % 4];
    }
}

impl WsWriter {
    pub async fn send(&self, payload: &[u8]) -> io::Result<()> {
        self.send_many(std::slice::from_ref(&payload.to_vec())).await
    }

    /// Send each part as its own binary message, with one flush.
    pub async fn send_many(&self, parts: &[Vec<u8>]) -> io::Result<()> {
        let mut out = Vec::with_capacity(parts.iter().map(|p| p.len() + 14).sum());
        for p in parts {
            frame(OP_BINARY, p, &mut out);
        }
        let mut w = self.0.lock().await;
        w.write_all(&out).await?;
        w.flush().await
    }

    async fn control(&self, opcode: u8, payload: &[u8]) -> io::Result<()> {
        let mut out = Vec::with_capacity(payload.len() + 14);
        frame(opcode, payload, &mut out);
        let mut w = self.0.lock().await;
        w.write_all(&out).await?;
        w.flush().await
    }

    pub async fn close(&self) {
        let _ = timeout(Duration::from_secs(2), async {
            let _ = self.control(OP_CLOSE, &[]).await;
            let _ = self.0.lock().await.shutdown().await;
        })
        .await;
    }
}

impl Ws {
    pub fn writer(&self) -> WsWriter {
        WsWriter(self.writer.clone())
    }

    /// True if nothing has arrived on an idle connection (no close, no EOF).
    pub async fn is_idle_and_open(&mut self) -> bool {
        if self.closed {
            return false;
        }
        match timeout(Duration::from_millis(1), self.reader.fill_buf()).await {
            Err(_) => true,     // nothing to read: still open
            Ok(_) => false,     // EOF, error or an unexpected frame: do not reuse
        }
    }

    /// Next binary message, or `None` when the server closed the WebSocket.
    pub async fn recv(&mut self) -> io::Result<Option<Vec<u8>>> {
        while !self.closed {
            let mut h = [0u8; 2];
            if let Err(e) = self.reader.read_exact(&mut h).await {
                if e.kind() == io::ErrorKind::UnexpectedEof {
                    self.closed = true;
                    return Ok(None);
                }
                return Err(e);
            }
            let fin = h[0] & 0x80 != 0;
            let opcode = h[0] & 0x0f;
            let masked = h[1] & 0x80 != 0;
            let mut len = (h[1] & 0x7f) as u64;
            if len == 126 {
                let mut b = [0u8; 2];
                self.reader.read_exact(&mut b).await?;
                len = u16::from_be_bytes(b) as u64;
            } else if len == 127 {
                let mut b = [0u8; 8];
                self.reader.read_exact(&mut b).await?;
                len = u64::from_be_bytes(b);
            }
            if len as usize > MAX_MESSAGE || self.frag.len() + len as usize > MAX_MESSAGE {
                return Err(io::Error::other("WS message too large"));
            }
            let mut mask = [0u8; 4];
            if masked {
                self.reader.read_exact(&mut mask).await?;
            }
            let mut payload = vec![0u8; len as usize];
            self.reader.read_exact(&mut payload).await?;
            if masked {
                apply_mask(&mut payload, mask);
            }

            match opcode {
                OP_CLOSE => {
                    self.closed = true;
                    let echo = if payload.len() >= 2 { payload[..2].to_vec() } else { Vec::new() };
                    let _ = self.writer().control(OP_CLOSE, &echo).await;
                    return Ok(None);
                }
                OP_PING => {
                    let _ = self.writer().control(OP_PONG, &payload).await;
                }
                OP_PONG => {}
                OP_CONT | OP_TEXT | OP_BINARY => {
                    if fin && self.frag.is_empty() {
                        return Ok(Some(payload));
                    }
                    self.frag.extend_from_slice(&payload);
                    if fin {
                        return Ok(Some(std::mem::take(&mut self.frag)));
                    }
                }
                _ => {}
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_is_involutive_for_odd_lengths() {
        for len in [0usize, 1, 7, 8, 9, 100, 1001] {
            let orig: Vec<u8> = (0..len).map(|i| i as u8).collect();
            let mut d = orig.clone();
            apply_mask(&mut d, [1, 2, 3, 4]);
            if len > 0 {
                assert_eq!(d[0], 0 ^ 1);
            }
            apply_mask(&mut d, [1, 2, 3, 4]);
            assert_eq!(d, orig);
        }
    }

    #[test]
    fn frame_lengths() {
        for (len, hdr) in [(10usize, 2 + 4), (200, 4 + 4), (70000, 10 + 4)] {
            let mut out = Vec::new();
            frame(OP_BINARY, &vec![0u8; len], &mut out);
            assert_eq!(out.len(), hdr + len);
            assert_eq!(out[0], 0x82);
        }
    }
}
