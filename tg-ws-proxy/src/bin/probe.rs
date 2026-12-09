//! tg-probe: checks a running tg-ws-proxy end to end. It connects like a Telegram
//! client, sends `req_pq_multi` (the first message of a Telegram login) and waits
//! for `resPQ` with the same nonce. Exit code 0 means Telegram answered.
//!
//!   tg-probe --server 192.168.1.1:1443 --secret dd<hex> --dc 2
//!   tg-probe --server 192.168.1.1:1443 --secret ee<hex><domain hex> --dc 2   (fake TLS)
//!   tg-probe --server 149.154.167.51:443 --direct --dc 2   (no proxy: plain Telegram)

#[path = "../obfs.rs"]
#[allow(dead_code)]
mod obfs;

#[path = "../net.rs"]
#[allow(dead_code)]
mod net;

#[path = "../faketls.rs"]
#[allow(dead_code)]
mod faketls;

use std::net::SocketAddr;
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use clap::Parser;
use ctr::cipher::StreamCipher;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use obfs::Proto;

#[derive(Parser)]
#[command(about = "Send req_pq_multi through an MTProto proxy and wait for resPQ")]
struct Args {
    /// Proxy (or Telegram) address.
    #[arg(long)]
    server: SocketAddr,
    /// Proxy secret: 32 hex, dd<32 hex>, or ee<32 hex><domain hex> for fake TLS.
    #[arg(long, required_unless_present = "direct")]
    secret: Option<String>,
    /// Talk to Telegram directly: no proxy secret.
    #[arg(long)]
    direct: bool,
    /// DC number; negative for a media connection, +10000 for a test DC.
    #[arg(long, default_value_t = 2, allow_hyphen_values = true)]
    dc: i16,
    /// Transport: abridged, intermediate or padded.
    #[arg(long, default_value = "intermediate")]
    proto: String,
    /// Seconds to wait for the answer.
    #[arg(long, default_value_t = 15)]
    timeout: u64,
}

const REQ_PQ_MULTI: u32 = 0xbe7e8ef1;
const RES_PQ: u32 = 0x05162463;

/// The 16-byte secret and, for an "ee" secret, the fake TLS domain.
fn secret_bytes(s: &str) -> Result<(Vec<u8>, Option<String>), String> {
    let s = s.trim();
    let hex = |h: &str| -> Result<Vec<u8>, String> {
        if h.len() % 2 != 0 || !h.is_ascii() {
            return Err("odd or non-ASCII hex".into());
        }
        (0..h.len() / 2).map(|i| u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).map_err(|e| e.to_string())).collect()
    };
    if s.len() > 34 && s.is_ascii() && s[..2].eq_ignore_ascii_case("ee") {
        let domain = String::from_utf8(hex(&s[34..])?).map_err(|_| "domain in the ee secret is not text")?;
        return Ok((hex(&s[2..34])?, Some(domain)));
    }
    let s = if s.len() == 34 && s[..2].eq_ignore_ascii_case("dd") { &s[2..] } else { s };
    if s.len() != 32 {
        return Err("secret must be 32 hex characters".into());
    }
    Ok((hex(s)?, None))
}

fn frame(proto: Proto, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    match proto {
        Proto::Abridged => {
            let words = payload.len() / 4;
            if words < 0x7f {
                out.push(words as u8);
            } else {
                out.push(0x7f);
                out.extend_from_slice(&(words as u32).to_le_bytes()[..3]);
            }
            out.extend_from_slice(payload);
        }
        Proto::Intermediate => {
            out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            out.extend_from_slice(payload);
        }
        Proto::Padded => {
            let mut pad = [0u8; 1];
            obfs::random_bytes(&mut pad);
            let pad = (pad[0] % 16) as usize;
            out.extend_from_slice(&((payload.len() + pad) as u32).to_le_bytes());
            out.extend_from_slice(payload);
            let mut p = vec![0u8; pad];
            obfs::random_bytes(&mut p);
            out.extend_from_slice(&p);
        }
    }
    out
}

async fn run(args: Args) -> Result<Duration, String> {
    let proto = match args.proto.as_str() {
        "abridged" => Proto::Abridged,
        "intermediate" => Proto::Intermediate,
        "padded" => Proto::Padded,
        p => return Err(format!("unknown proto {p}")),
    };
    let (secret, domain) = match (&args.secret, args.direct) {
        (_, true) => (None, None),
        (Some(s), false) => {
            let (b, d) = secret_bytes(s)?;
            (Some(b), d)
        }
        (None, false) => return Err("--secret is required".into()),
    };

    let started = Instant::now();
    let tcp = TcpStream::connect(args.server).await.map_err(|e| format!("connect: {e}"))?;
    let _ = tcp.set_nodelay(true);
    let mut s: net::BoxIo = match (&domain, &secret) {
        (Some(d), Some(sec)) => Box::new(
            faketls::client_handshake(tcp, sec, d).await.map_err(|e| format!("fake TLS handshake: {e}"))?,
        ),
        _ => Box::new(tcp),
    };
    let (header, mut c) = obfs::make_header(proto, args.dc, secret.as_deref());

    let mut nonce = [0u8; 16];
    obfs::random_bytes(&mut nonce);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let msg_id = ((now.as_secs() << 32) | ((now.subsec_nanos() as u64) << 2)) & !3;
    let mut msg = Vec::with_capacity(40);
    msg.extend_from_slice(&0u64.to_le_bytes()); // auth_key_id = 0: unencrypted message
    msg.extend_from_slice(&msg_id.to_le_bytes());
    msg.extend_from_slice(&20u32.to_le_bytes());
    msg.extend_from_slice(&REQ_PQ_MULTI.to_le_bytes());
    msg.extend_from_slice(&nonce);

    let mut data = frame(proto, &msg);
    c.enc.apply_keystream(&mut data);
    let mut out = header.to_vec();
    out.extend_from_slice(&data);
    s.write_all(&out).await.map_err(|e| format!("send: {e}"))?;
    s.flush().await.map_err(|e| format!("send: {e}"))?;

    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = s.read(&mut chunk).await.map_err(|e| format!("read: {e}"))?;
        if n == 0 {
            return Err(format!("connection closed after {} bytes, no resPQ", buf.len()));
        }
        let mut part = chunk[..n].to_vec();
        c.dec.apply_keystream(&mut part);
        buf.extend_from_slice(&part);
        let (hdr, len) = match proto {
            Proto::Abridged if !buf.is_empty() && buf[0] < 0x7f => (1, buf[0] as usize * 4),
            Proto::Abridged if buf.len() >= 4 => (4, u32::from_le_bytes([buf[1], buf[2], buf[3], 0]) as usize * 4),
            Proto::Intermediate | Proto::Padded if buf.len() >= 4 => {
                (4, u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize)
            }
            _ => continue,
        };
        if len == 4 && buf.len() >= hdr + 4 {
            let code = i32::from_le_bytes(buf[hdr..hdr + 4].try_into().unwrap());
            return Err(format!("Telegram returned transport error {code}"));
        }
        if buf.len() < hdr + len {
            continue;
        }
        let m = &buf[hdr..hdr + len];
        if m.len() < 40 {
            return Err(format!("short answer: {} bytes", m.len()));
        }
        let ctor = u32::from_le_bytes(m[20..24].try_into().unwrap());
        if ctor != RES_PQ {
            return Err(format!("unexpected constructor {ctor:#010x}"));
        }
        if m[24..40] != nonce {
            return Err("resPQ nonce mismatch".into());
        }
        return Ok(started.elapsed());
    }
}

fn main() -> ExitCode {
    let args = Args::parse();
    let limit = Duration::from_secs(args.timeout);
    let (dc, proto) = (args.dc, args.proto.clone());
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    match rt.block_on(async { tokio::time::timeout(limit, run(args)).await }) {
        Ok(Ok(t)) => {
            println!("OK: resPQ from DC{dc} ({proto}) in {} ms", t.as_millis());
            ExitCode::SUCCESS
        }
        Ok(Err(e)) => {
            println!("FAIL: DC{dc} ({proto}): {e}");
            ExitCode::FAILURE
        }
        Err(_) => {
            println!("FAIL: DC{dc} ({proto}): no answer in {}s", limit.as_secs());
            ExitCode::FAILURE
        }
    }
}
