//! tg-ws-proxy: a local MTProto proxy that sends Telegram traffic over WebSocket
//! (the transport of Telegram Web), so it survives DPI that breaks plain MTProto.

mod cfproxy;
mod cfworker;
mod faketls;
mod h2media;
mod net;
mod obfs;
mod pool;
mod relay;
mod splitter;
mod ws;

use std::collections::HashMap;
use std::io::Write;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use tokio::net::{TcpListener, TcpStream};

use relay::{human, Ctx, Mode, Routes};

#[derive(Parser, Debug)]
#[command(version, about = "MTProto proxy that carries Telegram over WebSocket. Made for OpenWrt routers.")]
struct Args {
    /// Address to listen on for Telegram clients (use the router's LAN address).
    #[arg(long, default_value = "127.0.0.1", env = "TGWS_HOST")]
    host: IpAddr,

    /// Port for Telegram clients.
    #[arg(long, default_value_t = 1443, env = "TGWS_PORT")]
    port: u16,

    /// Proxy secret, 32 hex characters (a leading "dd" is accepted). Random if omitted.
    #[arg(long, env = "TGWS_SECRET")]
    secret: Option<String>,

    /// WebSocket target IP for a DC, as DC:IP. Repeatable. Replaces the defaults.
    #[arg(long = "dc-ip", value_name = "DC:IP")]
    dc_ip: Vec<String>,

    /// Pre-opened WebSockets per DC and kind (0 = connect on demand only).
    #[arg(long, default_value_t = 4)]
    pool_size: usize,

    /// Do not fall back to the Cloudflare-proxied domains.
    #[arg(long)]
    no_cfproxy: bool,

    /// Own Cloudflare-proxied domain (replaces the built-in list). Repeatable.
    #[arg(long = "cfproxy-domain", value_name = "DOMAIN")]
    cfproxy_domain: Vec<String>,

    /// Own Cloudflare Worker domain, tried before every other fallback. Repeatable.
    /// See upstream docs/RU/CfWorker.md for the Worker itself.
    #[arg(long = "cfproxy-worker-domain", value_name = "DOMAIN")]
    cfproxy_worker_domain: Vec<String>,

    /// Do not carry media over HTTP/2 to the Cloudflare domains (WebSocket only).
    #[arg(long)]
    no_h2: bool,

    /// Reach the Cloudflare domains and Workers over port 80 instead of 443.
    #[arg(long)]
    no_secure: bool,

    /// Fake TLS: clients use an "ee" link and their traffic looks like TLS to this
    /// domain. Connections without the secret are passed to the real site.
    /// Plain "dd" clients are refused while this is on.
    #[arg(long, value_name = "DOMAIN")]
    fake_tls_domain: Option<String>,

    /// Do not fall back to a plain TCP connection to the DC.
    #[arg(long)]
    no_tcp_fallback: bool,

    /// Also accept firewall-redirected Telegram traffic on this address (Linux).
    /// Clients then need no proxy settings. See README, "Transparent mode".
    #[arg(long, value_name = "ADDR:PORT")]
    transparent: Option<SocketAddr>,

    /// Send everything to Telegram test DCs.
    #[arg(long)]
    force_test_dc: bool,

    /// Host to print in the tg:// link (defaults to --host).
    #[arg(long)]
    link_host: Option<String>,

    /// Seconds between statistics lines in the log (0 = off).
    #[arg(long, default_value_t = 300)]
    stats_interval: u64,

    /// Debug logging.
    #[arg(short, long)]
    verbose: bool,

    /// Print a new random secret (32 hex characters) and exit.
    #[arg(long)]
    gen_secret: bool,
}

struct Logger {
    level: log::LevelFilter,
}

impl log::Log for Logger {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= self.level && m.target().starts_with("tg_ws_proxy")
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            let mut e = std::io::stderr().lock();
            let _ = writeln!(e, "{:5} {}", r.level(), r.args());
        }
    }
    fn flush(&self) {}
}

fn parse_secret(s: Option<&str>) -> Result<([u8; 16], bool), String> {
    let Some(s) = s else {
        let mut b = [0u8; 16];
        obfs::random_bytes(&mut b);
        return Ok((b, true));
    };
    let s = s.trim();
    // Accept the secret as it appears in links: dd<32 hex> or ee<32 hex><domain hex>.
    let s = if s.len() == 34 && s[..2].eq_ignore_ascii_case("dd") {
        &s[2..]
    } else if s.len() > 34 && s.is_ascii() && s[..2].eq_ignore_ascii_case("ee") {
        &s[2..34]
    } else {
        s
    };
    if s.len() != 32 {
        return Err("secret must be 32 hex characters".into());
    }
    let mut b = [0u8; 16];
    for (i, out) in b.iter_mut().enumerate() {
        *out = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|_| "secret is not hex".to_string())?;
    }
    Ok((b, false))
}

fn parse_dc_ips(items: &[String]) -> Result<HashMap<u16, IpAddr>, String> {
    let items: Vec<String> = if items.is_empty() {
        // Upstream default: only these DCs answer WebSocket on a direct IP.
        vec!["2:149.154.167.220".into(), "4:149.154.167.220".into()]
    } else {
        items.iter().flat_map(|s| s.split([',', ' ']).map(str::to_string)).filter(|s| !s.is_empty()).collect()
    };
    let mut map = HashMap::new();
    for it in items {
        let (dc, ip) = it.split_once(':').ok_or(format!("--dc-ip {it}: expected DC:IP"))?;
        let dc: u16 = dc.parse().map_err(|_| format!("--dc-ip {it}: bad DC number"))?;
        let ip: IpAddr = ip.parse().map_err(|_| format!("--dc-ip {it}: bad IP"))?;
        map.insert(dc, ip);
    }
    Ok(map)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(target_os = "linux")]
fn original_dst(s: &TcpStream) -> std::io::Result<SocketAddr> {
    use std::os::fd::AsRawFd;
    const SO_ORIGINAL_DST: libc::c_int = 80;
    let mut addr: libc::sockaddr_in = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
    // SAFETY: valid fd, buffer and length for a sockaddr_in.
    let r = unsafe {
        libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_IP,
            SO_ORIGINAL_DST,
            &mut addr as *mut _ as *mut libc::c_void,
            &mut len,
        )
    };
    if r != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let ip = std::net::Ipv4Addr::from(u32::from_be(addr.sin_addr.s_addr));
    Ok(SocketAddr::new(IpAddr::V4(ip), u16::from_be(addr.sin_port)))
}

#[cfg(not(target_os = "linux"))]
fn original_dst(_: &TcpStream) -> std::io::Result<SocketAddr> {
    Err(std::io::Error::other("transparent mode needs Linux (SO_ORIGINAL_DST)"))
}

async fn accept_loop(listener: TcpListener, transparent: bool, ctx: Arc<Ctx>) {
    loop {
        let (stream, peer) = match listener.accept().await {
            Ok(x) => x,
            Err(e) => {
                log::warn!("accept failed: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let mode = if transparent {
            match original_dst(&stream) {
                Ok(dst) if Some(dst) != stream.local_addr().ok() => Mode::Transparent(dst),
                Ok(_) => {
                    log::warn!("[{peer}] came to the transparent port directly, not via redirect; dropped");
                    continue;
                }
                Err(e) => {
                    log::warn!("[{peer}] no original destination: {e}");
                    continue;
                }
            }
        } else {
            Mode::Proxy
        };
        tokio::spawn(relay::handle(stream, peer, mode, ctx.clone()));
    }
}

fn main() {
    let args = Args::parse();
    if args.gen_secret {
        let mut b = [0u8; 16];
        obfs::random_bytes(&mut b);
        println!("{}", hex(&b));
        return;
    }
    let level = if args.verbose { log::LevelFilter::Debug } else { log::LevelFilter::Info };
    log::set_boxed_logger(Box::new(Logger { level })).expect("logger");
    log::set_max_level(level);

    let (secret, generated) = match parse_secret(args.secret.as_deref()) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
    };
    let targets = match parse_dc_ips(&args.dc_ip) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
    };

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(run(args, secret, generated, targets));
}

async fn run(args: Args, secret: [u8; 16], generated: bool, targets: HashMap<u16, IpAddr>) {
    let pool = pool::Pool::new(args.pool_size, targets.clone());
    let cf = if args.no_cfproxy {
        None
    } else {
        let cf = cfproxy::CfProxy::new(args.cfproxy_domain.clone());
        cf.spawn_refresh();
        Some(cf)
    };
    // As upstream: HTTP/2 needs the Cloudflare route, TLS, and real (not test) DCs.
    let h2 = match (&cf, args.no_h2 || args.no_secure || args.force_test_dc) {
        (Some(cf), false) => Some(h2media::H2Pool::new(cf.clone())),
        _ => None,
    };
    let worker_domains: Vec<String> = args
        .cfproxy_worker_domain
        .iter()
        .flat_map(|s| s.split([',', ' ', ';']).map(str::trim).map(str::to_string))
        .filter(|s| !s.is_empty())
        .collect();
    let worker = (!worker_domains.is_empty())
        .then(|| cfworker::CfWorker::new(worker_domains, !args.no_secure, args.pool_size > 0));

    // Measure the masking site before listening, so a domain that points back at
    // this proxy fails fast instead of answering itself.
    let fake_tls = match args.fake_tls_domain.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        None => None,
        Some(domain) => {
            let len = match faketls::probe_appdata_len(domain).await {
                Ok(n) => {
                    log::info!("fake TLS profile of {domain}: first encrypted record {n} bytes");
                    Some(n)
                }
                Err(e) => {
                    log::warn!("fake TLS profile of {domain} unavailable ({e}); using random record sizes");
                    None
                }
            };
            Some(faketls::FakeTls::new(domain.to_string(), len))
        }
    };
    let ee = fake_tls.as_ref().map(|f| faketls::ee_secret(&secret, &f.domain));

    let routes = Routes {
        cf: cf.clone(),
        cf_secure: !args.no_secure,
        worker: worker.clone(),
        h2: h2.clone(),
        fake_tls,
        tcp_fallback: !args.no_tcp_fallback,
        force_test_dc: args.force_test_dc,
    };
    let ctx = Ctx::new(secret, pool.clone(), routes);

    let addr = SocketAddr::new(args.host, args.port);
    let listener = match TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            log::error!("cannot listen on {addr}: {e}");
            std::process::exit(1);
        }
    };

    let link_host = args.link_host.clone().unwrap_or_else(|| args.host.to_string());
    let mut dcs: Vec<_> = targets.iter().map(|(d, ip)| format!("DC{d}->{ip}")).collect();
    dcs.sort();
    log::info!("tg-ws-proxy {} listening on {addr}", env!("CARGO_PKG_VERSION"));
    log::info!("WebSocket targets: {}", dcs.join(", "));
    if generated {
        log::warn!("no --secret given, using a random one: it changes on every start");
    }
    if let Some(w) = &worker {
        log::info!("CF worker: {}", w.domains().join(", "));
    }
    if h2.is_some() {
        log::info!("media over HTTP/2 to the Cloudflare domains: on");
    }
    let link_secret = ee.unwrap_or_else(|| format!("dd{}", hex(&secret)));
    log::info!("secret: {link_secret}");
    log::info!("link: tg://proxy?server={link_host}&port={}&secret={link_secret}", args.port);

    pool.warmup(args.force_test_dc);
    if let Some(w) = &worker {
        let without_ws: Vec<(u16, IpAddr)> = relay::DC_IPS
            .iter()
            .filter(|(dc, _)| !targets.contains_key(dc))
            .map(|(dc, ip)| (*dc, IpAddr::V4(*ip)))
            .collect();
        if !args.force_test_dc {
            w.warmup(&without_ws);
        }
    }
    tokio::spawn(accept_loop(listener, false, ctx.clone()));

    if let Some(taddr) = args.transparent {
        match TcpListener::bind(taddr).await {
            Ok(l) => {
                log::info!("transparent mode on {taddr}");
                tokio::spawn(accept_loop(l, true, ctx.clone()));
            }
            Err(e) => {
                log::error!("cannot listen on {taddr}: {e}");
                std::process::exit(1);
            }
        }
    }

    if args.stats_interval > 0 {
        let ctx = ctx.clone();
        let every = Duration::from_secs(args.stats_interval);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(every).await;
                let s = &ctx.stats;
                log::info!(
                    "stats: active {} total {} (ws {}, worker {}, cf {} of which h2 {}, tcp {}, passthrough {}, rejected {}, masked {}) up {} down {}",
                    s.active.load(Ordering::Relaxed),
                    s.total.load(Ordering::Relaxed),
                    s.ws.load(Ordering::Relaxed),
                    s.worker.load(Ordering::Relaxed),
                    s.cf.load(Ordering::Relaxed),
                    s.h2.load(Ordering::Relaxed),
                    s.tcp.load(Ordering::Relaxed),
                    s.passthrough.load(Ordering::Relaxed),
                    s.rejected.load(Ordering::Relaxed),
                    s.masked.load(Ordering::Relaxed),
                    human(s.up.load(Ordering::Relaxed)),
                    human(s.down.load(Ordering::Relaxed)),
                );
            }
        });
    }

    shutdown_signal().await;
    log::info!("stopping");
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut term = signal(SignalKind::terminate()).expect("SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {},
            _ = term.recv() => {},
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets() {
        let (s, g) = parse_secret(Some("dd00112233445566778899aabbccddeeff")).unwrap();
        assert!(!g);
        assert_eq!(s[0], 0x00);
        assert_eq!(s[15], 0xff);
        assert!(parse_secret(Some("xyz")).is_err());
        let (s, _) = parse_secret(Some("ee00112233445566778899aabbccddeeff6578616d706c652e636f6d")).unwrap();
        assert_eq!(s[15], 0xff);
        assert!(parse_secret(None).unwrap().1);
    }

    #[test]
    fn dc_ips() {
        let m = parse_dc_ips(&[]).unwrap();
        assert_eq!(m.len(), 2);
        let m = parse_dc_ips(&["2:1.2.3.4 4:5.6.7.8".into()]).unwrap();
        assert_eq!(m[&4].to_string(), "5.6.7.8");
        assert!(parse_dc_ips(&["2-1.2.3.4".into()]).is_err());
    }
}
