//! TCP and TLS connection helpers.

use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;

pub trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}
pub type BoxIo = Box<dyn Io>;

#[allow(deprecated)] // ring has no post-quantum key exchange; Telegram does not need it
fn provider() -> Arc<CryptoProvider> {
    static P: OnceLock<Arc<CryptoProvider>> = OnceLock::new();
    P.get_or_init(|| Arc::new(rustls::crypto::ring::default_provider())).clone()
}

fn roots() -> Arc<RootCertStore> {
    static R: OnceLock<Arc<RootCertStore>> = OnceLock::new();
    R.get_or_init(|| Arc::new(RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() }))
        .clone()
}

fn base_builder() -> rustls::ConfigBuilder<ClientConfig, rustls::WantsVerifier> {
    ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .expect("ring supports the default TLS versions")
}

/// Normal TLS: the certificate must be valid for the SNI name.
fn plain_config() -> Arc<ClientConfig> {
    static C: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    C.get_or_init(|| Arc::new(base_builder().with_root_certificates(roots()).with_no_client_auth()))
        .clone()
}

/// Domain fronting: the SNI shows a harmless name, but the certificate is still
/// checked in full against the name we really mean to reach.
#[derive(Debug)]
struct FrontingVerifier {
    inner: Arc<WebPkiServerVerifier>,
    real: ServerName<'static>,
}

impl ServerCertVerifier for FrontingVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _sni: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        self.inner.verify_server_cert(end_entity, intermediates, &self.real, ocsp, now)
    }
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

fn fronting_config(real: &str) -> io::Result<Arc<ClientConfig>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<ClientConfig>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(c) = cache.lock().unwrap().get(real) {
        return Ok(c.clone());
    }
    let inner = WebPkiServerVerifier::builder_with_provider(roots(), provider())
        .build()
        .map_err(|e| io::Error::other(e.to_string()))?;
    let real_name = ServerName::try_from(real.to_string()).map_err(|e| io::Error::other(e.to_string()))?;
    let cfg = base_builder()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(FrontingVerifier { inner, real: real_name }))
        .with_no_client_auth();
    let cfg = Arc::new(cfg);
    cache.lock().unwrap().insert(real.to_string(), cfg.clone());
    Ok(cfg)
}

/// Normal TLS that offers only HTTP/2 through ALPN.
fn h2_config() -> Arc<ClientConfig> {
    static C: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    C.get_or_init(|| {
        let mut c = base_builder().with_root_certificates(roots()).with_no_client_auth();
        c.alpn_protocols = vec![b"h2".to_vec()];
        Arc::new(c)
    })
    .clone()
}

/// TLS for HTTP/2: fails unless the server picks `h2`.
pub async fn tls_wrap_h2(
    tcp: TcpStream,
    host: &str,
    limit: Duration,
) -> io::Result<tokio_rustls::client::TlsStream<TcpStream>> {
    let name = ServerName::try_from(host.to_string()).map_err(|e| io::Error::other(e.to_string()))?;
    let tls = timeout(limit, TlsConnector::from(h2_config()).connect(name, tcp))
        .await
        .map_err(|_| timed_out("tls handshake"))??;
    if tls.get_ref().1.alpn_protocol() != Some(&b"h2"[..]) {
        return Err(io::Error::other(format!("{host} did not negotiate h2")));
    }
    Ok(tls)
}

/// A real TLS 1.3 ClientHello for `host`, as a browser-like client would send it.
/// Used only to look at the server's first flight; the handshake is never finished.
pub fn client_hello(host: &str) -> io::Result<Vec<u8>> {
    // Offer X25519 first, as browsers and Telegram clients do.
    let mut p = (*provider()).clone();
    p.kx_groups = vec![
        rustls::crypto::ring::kx_group::X25519,
        rustls::crypto::ring::kx_group::SECP256R1,
        rustls::crypto::ring::kx_group::SECP384R1,
    ];
    let mut c = ClientConfig::builder_with_provider(Arc::new(p))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| io::Error::other(e.to_string()))?
        .with_root_certificates(roots())
        .with_no_client_auth();
    c.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    let name = ServerName::try_from(host.to_string()).map_err(|e| io::Error::other(e.to_string()))?;
    let mut conn =
        rustls::ClientConnection::new(Arc::new(c), name).map_err(|e| io::Error::other(e.to_string()))?;
    let mut out = Vec::new();
    while conn.wants_write() {
        conn.write_tls(&mut out)?;
    }
    Ok(out)
}

pub fn timed_out(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, format!("{what} timed out"))
}

pub async fn tcp_connect(addr: SocketAddr, limit: Duration) -> io::Result<TcpStream> {
    let s = timeout(limit, TcpStream::connect(addr)).await.map_err(|_| timed_out("tcp connect"))??;
    let _ = s.set_nodelay(true);
    Ok(s)
}

/// Resolve `host` (a name or an IP literal) and connect to the first address that answers.
pub async fn tcp_connect_host(host: &str, port: u16, limit: Duration) -> io::Result<TcpStream> {
    let addrs: Vec<SocketAddr> = timeout(limit, tokio::net::lookup_host((host, port)))
        .await
        .map_err(|_| timed_out("dns"))??
        .collect();
    let mut last = io::Error::new(io::ErrorKind::NotFound, format!("no address for {host}"));
    for a in addrs {
        match tcp_connect(a, limit).await {
            Ok(s) => return Ok(s),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// TLS over an existing TCP stream. `sni` is what goes on the wire; `verify_as`
/// is the name the certificate must be valid for (normally the same).
pub async fn tls_wrap(tcp: TcpStream, sni: &str, verify_as: &str, limit: Duration) -> io::Result<BoxIo> {
    let cfg = if sni == verify_as { plain_config() } else { fronting_config(verify_as)? };
    let name = ServerName::try_from(sni.to_string()).map_err(|e| io::Error::other(e.to_string()))?;
    let tls = timeout(limit, TlsConnector::from(cfg).connect(name, tcp))
        .await
        .map_err(|_| timed_out("tls handshake"))??;
    Ok(Box::new(tls))
}
