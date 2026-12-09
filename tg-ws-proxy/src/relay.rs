//! One client connection: read its MTProto header, pick a route to Telegram,
//! re-encrypt both directions.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use ctr::cipher::StreamCipher;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::cfproxy::CfProxy;
use crate::cfworker::{self, CfWorker};
use crate::faketls::{FakeTls, Outcome};
use crate::h2media::{self, H2Pool};
use crate::net::{tcp_connect, BoxIo};
use crate::obfs::{self, CipherPair, ClientInit, HANDSHAKE_LEN};
use crate::pool::{Key, Pool};
use crate::splitter::Splitter;
use crate::ws::Ws;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const READ_BUF: usize = 64 * 1024;
const TCP_BACKOFF_START: u64 = 30;
const TCP_BACKOFF_MAX: u64 = 3600;

pub const DC_IPS: [(u16, Ipv4Addr); 6] = [
    (1, Ipv4Addr::new(149, 154, 175, 50)),
    (2, Ipv4Addr::new(149, 154, 167, 51)),
    (3, Ipv4Addr::new(149, 154, 175, 100)),
    (4, Ipv4Addr::new(149, 154, 167, 91)),
    (5, Ipv4Addr::new(149, 154, 171, 5)),
    (203, Ipv4Addr::new(91, 105, 192, 100)),
];
pub const TEST_DC_IPS: [(u16, Ipv4Addr); 3] = [
    (1, Ipv4Addr::new(149, 154, 175, 10)),
    (2, Ipv4Addr::new(149, 154, 167, 40)),
    (3, Ipv4Addr::new(149, 154, 175, 117)),
];

fn dc_ip(dc: u16, test: bool) -> Option<IpAddr> {
    let table: &[(u16, Ipv4Addr)] = if test { &TEST_DC_IPS } else { &DC_IPS };
    table.iter().find(|(d, _)| *d == dc).map(|(_, ip)| IpAddr::V4(*ip))
}

#[derive(Default)]
pub struct Stats {
    pub active: AtomicU64,
    pub total: AtomicU64,
    pub ws: AtomicU64,
    pub worker: AtomicU64,
    pub h2: AtomicU64,
    pub cf: AtomicU64,
    pub masked: AtomicU64,
    pub tcp: AtomicU64,
    pub passthrough: AtomicU64,
    pub rejected: AtomicU64,
    pub up: AtomicU64,
    pub down: AtomicU64,
}

pub struct Ctx {
    pub secret: [u8; 16],
    pub pool: Arc<Pool>,
    pub cf: Option<Arc<CfProxy>>,
    pub cf_secure: bool,
    pub worker: Option<Arc<CfWorker>>,
    pub h2: Option<Arc<H2Pool>>,
    pub fake_tls: Option<FakeTls>,
    pub tcp_fallback: bool,
    pub force_test_dc: bool,
    pub stats: Stats,
    tcp_retry_after: Mutex<HashMap<IpAddr, (u32, Instant)>>,
}

/// Routes and options for [`Ctx::new`].
pub struct Routes {
    pub cf: Option<Arc<CfProxy>>,
    pub cf_secure: bool,
    pub worker: Option<Arc<CfWorker>>,
    pub h2: Option<Arc<H2Pool>>,
    pub fake_tls: Option<FakeTls>,
    pub tcp_fallback: bool,
    pub force_test_dc: bool,
}

impl Ctx {
    pub fn new(secret: [u8; 16], pool: Arc<Pool>, r: Routes) -> Arc<Ctx> {
        Arc::new(Ctx {
            secret,
            pool,
            cf: r.cf,
            cf_secure: r.cf_secure,
            worker: r.worker,
            h2: r.h2,
            fake_tls: r.fake_tls,
            tcp_fallback: r.tcp_fallback,
            force_test_dc: r.force_test_dc,
            stats: Stats::default(),
            tcp_retry_after: Mutex::new(HashMap::new()),
        })
    }
}

/// How the client reached us.
#[derive(Clone, Copy)]
pub enum Mode {
    /// Telegram configured with our proxy and secret.
    Proxy,
    /// Traffic to a Telegram IP redirected here by the firewall; the client thinks
    /// it talks to Telegram directly. Carries the address it was going to.
    Transparent(SocketAddr),
}

pub async fn handle(client: TcpStream, peer: SocketAddr, mode: Mode, ctx: Arc<Ctx>) {
    let _ = client.set_nodelay(true);
    ctx.stats.total.fetch_add(1, Ordering::Relaxed);
    ctx.stats.active.fetch_add(1, Ordering::Relaxed);
    if let Err(e) = serve(client, peer, mode, &ctx).await {
        log::debug!("[{peer}] {e}");
    }
    ctx.stats.active.fetch_sub(1, Ordering::Relaxed);
}

async fn serve(mut tcp: TcpStream, peer: SocketAddr, mode: Mode, ctx: &Arc<Ctx>) -> io::Result<()> {
    let (client, header): (BoxIo, [u8; HANDSHAKE_LEN]) = match (mode, &ctx.fake_tls) {
        (Mode::Proxy, Some(ft)) => match ft.accept(tcp, &ctx.secret, &peer.to_string()).await? {
            Outcome::Client(tls, header) => (tls as BoxIo, header),
            Outcome::Handled => {
                ctx.stats.masked.fetch_add(1, Ordering::Relaxed);
                return Ok(());
            }
        },
        _ => {
            let mut header = [0u8; HANDSHAKE_LEN];
            timeout(HANDSHAKE_TIMEOUT, tcp.read_exact(&mut header))
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "no MTProto header"))??;
            (Box::new(tcp) as BoxIo, header)
        }
    };

    let secret = match mode {
        Mode::Proxy => Some(&ctx.secret[..]),
        Mode::Transparent(_) => None,
    };
    let Some(init) = obfs::accept_client(&header, secret) else {
        return match mode {
            Mode::Proxy => {
                ctx.stats.rejected.fetch_add(1, Ordering::Relaxed);
                log::info!("[{peer}] bad handshake (wrong secret or not MTProto)");
                drain(client).await;
                Ok(())
            }
            Mode::Transparent(dst) => passthrough(client, &header, dst, ctx).await,
        };
    };

    let (dc, test) = {
        let raw = init.dc();
        let test = ctx.force_test_dc || raw >= 10000;
        (if raw >= 10000 { raw - 10000 } else { raw }, test)
    };
    let dc = match (mode, dc) {
        (_, 1..=5 | 203) => dc,
        (Mode::Transparent(dst), _) => match dc_by_ip(dst.ip()) {
            Some(d) => d,
            None => return passthrough(client, &header, dst, ctx).await,
        },
        (Mode::Proxy, _) => {
            log::info!("[{peer}] unknown DC {dc}");
            return Ok(());
        }
    };
    let media = init.is_media();
    let tag = format!("DC{dc}{}{}", if media { "m" } else { "" }, if test { "t" } else { "" });

    // Our own connection to Telegram, as a direct client.
    let tg_dc_idx = if test { (dc as i16 + 10000) * if media { -1 } else { 1 } } else { init.dc_idx };
    let (tg_header, tg) = obfs::make_header(init.proto, tg_dc_idx, None);

    let key = Key { dc, media, test };
    if let Some(ws) = ctx.pool.get(key).await {
        ctx.stats.ws.fetch_add(1, Ordering::Relaxed);
        log::info!("[{peer}] {tag} -> websocket");
        return bridge_ws(client, init, ws, &tg_header, tg, ctx, &tag, peer, true).await;
    }

    // Where a plain TCP connection would go: the Worker and the TCP fallback need it.
    let dst_ip = match mode {
        Mode::Transparent(dst) => Some(dst.ip()),
        Mode::Proxy => dc_ip(dc, test),
    };

    if let (Some(worker), Some(ip)) = (&ctx.worker, dst_ip) {
        let pooled = if test { None } else { worker.take(dc, ip) };
        let got = match pooled {
            Some(x) => Some(x),
            None => worker.connect(ip, dc, cfworker::CONNECT_TIMEOUT).await,
        };
        if let Some((ws, domain)) = got {
            ctx.stats.worker.fetch_add(1, Ordering::Relaxed);
            log::info!("[{peer}] {tag} -> CF worker {domain}");
            // Upstream sends through the Worker without splitting into packets.
            return bridge_ws(client, init, ws, &tg_header, tg, ctx, &tag, peer, false).await;
        }
    }

    if let (Some(cf), false) = (&ctx.cf, test) {
        if let (true, Some(h2)) = (media && ctx.cf_secure, &ctx.h2) {
            if let Some((lane, host)) = h2.open(dc, &peer.to_string()).await {
                ctx.stats.h2.fetch_add(1, Ordering::Relaxed);
                ctx.stats.cf.fetch_add(1, Ordering::Relaxed);
                log::info!("[{peer}] {tag} -> HTTP/2 {host}");
                let started = Instant::now();
                let CipherPair { dec, enc } = init.ciphers;
                let (reason, up, down) = h2media::bridge(client, init.proto, dec, enc, lane).await;
                finish(ctx, peer, &tag, reason, up, down, started);
                return Ok(());
            }
        }
        log::info!("[{peer}] {tag} -> trying Cloudflare proxy");
        if let Some(ws) = cf.connect(dc, ctx.cf_secure).await {
            ctx.stats.cf.fetch_add(1, Ordering::Relaxed);
            log::info!("[{peer}] {tag} -> Cloudflare proxy");
            return bridge_ws(client, init, ws, &tg_header, tg, ctx, &tag, peer, true).await;
        }
    }

    if let (true, Some(ip)) = (ctx.tcp_fallback, dst_ip) {
        if let Some(up) = tcp_fallback(ip, ctx).await {
            ctx.stats.tcp.fetch_add(1, Ordering::Relaxed);
            log::info!("[{peer}] {tag} -> direct TCP {ip}");
            return bridge_tcp(client, init, up, &tg_header, tg, ctx, &tag, peer).await;
        }
    }
    log::warn!("[{peer}] {tag}: no route to Telegram");
    Ok(())
}

fn dc_by_ip(ip: IpAddr) -> Option<u16> {
    let IpAddr::V4(v4) = ip else { return None };
    DC_IPS.iter().find(|(_, a)| *a == v4).map(|(d, _)| *d)
}

/// Probes get silence, not an error: read for a while, then close.
async fn drain(mut client: BoxIo) {
    let mut buf = vec![0u8; 4096];
    let mut total = 0;
    let _ = timeout(HANDSHAKE_TIMEOUT, async {
        while total < 64 * 1024 {
            match client.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => total += n,
            }
        }
    })
    .await;
}

async fn tcp_fallback(ip: IpAddr, ctx: &Ctx) -> Option<TcpStream> {
    {
        let map = ctx.tcp_retry_after.lock().unwrap();
        if map.get(&ip).is_some_and(|(_, t)| Instant::now() < *t) {
            return None;
        }
    }
    match tcp_connect(SocketAddr::new(ip, 443), HANDSHAKE_TIMEOUT).await {
        Ok(s) => {
            ctx.tcp_retry_after.lock().unwrap().remove(&ip);
            Some(s)
        }
        Err(e) => {
            let mut map = ctx.tcp_retry_after.lock().unwrap();
            let failures = map.get(&ip).map(|(n, _)| n + 1).unwrap_or(1);
            let delay = (TCP_BACKOFF_START << (failures - 1).min(7)).min(TCP_BACKOFF_MAX);
            map.insert(ip, (failures, Instant::now() + Duration::from_secs(delay)));
            log::warn!("direct TCP to {ip} failed: {e}; next try in {delay}s");
            None
        }
    }
}

/// Transparent mode, traffic we cannot or need not decode: forward it untouched.
async fn passthrough(mut client: BoxIo, prefix: &[u8], dst: SocketAddr, ctx: &Ctx) -> io::Result<()> {
    ctx.stats.passthrough.fetch_add(1, Ordering::Relaxed);
    let mut up = tcp_connect(dst, HANDSHAKE_TIMEOUT).await?;
    up.write_all(prefix).await?;
    tokio::io::copy_bidirectional(&mut client, &mut up).await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn bridge_ws(
    client: BoxIo,
    init: ClientInit,
    mut ws: Ws,
    tg_header: &[u8],
    tg: CipherPair,
    ctx: &Ctx,
    tag: &str,
    peer: SocketAddr,
    split: bool,
) -> io::Result<()> {
    let started = Instant::now();
    let w = ws.writer();
    w.send(tg_header).await?;

    let proto = init.proto;
    let CipherPair { dec: mut clt_dec, enc: mut clt_enc } = init.ciphers;
    let CipherPair { dec: mut tg_dec, enc: mut tg_enc } = tg;
    let (mut cr, mut cw) = tokio::io::split(client);
    let mut up_bytes = 0u64;
    let mut down_bytes = 0u64;

    let up = async {
        let mut splitter = Splitter::new(proto);
        if !split {
            splitter.disable();
        }
        let mut buf = vec![0u8; READ_BUF];
        loop {
            let n = cr.read(&mut buf).await?;
            if n == 0 {
                if let Some(tail) = splitter.flush() {
                    w.send(&tail).await?;
                }
                return Ok::<_, io::Error>("client closed");
            }
            up_bytes += n as u64;
            let plain = &mut buf[..n];
            clt_dec.apply_keystream(plain);
            let mut enc = plain.to_vec();
            tg_enc.apply_keystream(&mut enc);
            let parts = splitter.split(&enc, plain);
            if !parts.is_empty() {
                w.send_many(&parts).await?;
            }
        }
    };
    let down = async {
        loop {
            let Some(mut data) = ws.recv().await? else { return Ok("telegram closed") };
            down_bytes += data.len() as u64;
            tg_dec.apply_keystream(&mut data);
            clt_enc.apply_keystream(&mut data);
            cw.write_all(&data).await?;
            cw.flush().await?;
        }
    };
    let reason = tokio::select! {
        r = up => r,
        r = down => r,
    };
    w.close().await;
    finish(ctx, peer, tag, reason, up_bytes, down_bytes, started);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn bridge_tcp(
    client: BoxIo,
    init: ClientInit,
    mut up_stream: TcpStream,
    tg_header: &[u8],
    tg: CipherPair,
    ctx: &Ctx,
    tag: &str,
    peer: SocketAddr,
) -> io::Result<()> {
    let started = Instant::now();
    up_stream.write_all(tg_header).await?;
    let CipherPair { dec: mut clt_dec, enc: mut clt_enc } = init.ciphers;
    let CipherPair { dec: mut tg_dec, enc: mut tg_enc } = tg;
    let (mut cr, mut cw) = tokio::io::split(client);
    let (mut tr, mut tw) = up_stream.into_split();
    let mut up_bytes = 0u64;
    let mut down_bytes = 0u64;

    let up = async {
        let mut buf = vec![0u8; READ_BUF];
        loop {
            let n = cr.read(&mut buf).await?;
            if n == 0 {
                return Ok::<_, io::Error>("client closed");
            }
            up_bytes += n as u64;
            clt_dec.apply_keystream(&mut buf[..n]);
            tg_enc.apply_keystream(&mut buf[..n]);
            tw.write_all(&buf[..n]).await?;
        }
    };
    let down = async {
        let mut buf = vec![0u8; READ_BUF];
        loop {
            let n = tr.read(&mut buf).await?;
            if n == 0 {
                return Ok("telegram closed");
            }
            down_bytes += n as u64;
            tg_dec.apply_keystream(&mut buf[..n]);
            clt_enc.apply_keystream(&mut buf[..n]);
            cw.write_all(&buf[..n]).await?;
            cw.flush().await?;
        }
    };
    let reason = tokio::select! {
        r = up => r,
        r = down => r,
    };
    finish(ctx, peer, tag, reason, up_bytes, down_bytes, started);
    Ok(())
}

fn finish(
    ctx: &Ctx,
    peer: SocketAddr,
    tag: &str,
    reason: io::Result<&str>,
    up: u64,
    down: u64,
    started: Instant,
) {
    ctx.stats.up.fetch_add(up, Ordering::Relaxed);
    ctx.stats.down.fetch_add(down, Ordering::Relaxed);
    let reason = match reason {
        Ok(r) => r.to_string(),
        Err(e) => e.to_string(),
    };
    log::info!(
        "[{peer}] {tag} closed ({reason}): up {} down {} in {:.1}s",
        human(up),
        human(down),
        started.elapsed().as_secs_f64()
    );
}

pub fn human(n: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n}B")
    } else {
        format!("{v:.1}{}", U[i])
    }
}
