//! TLS for relays, signer apps and HTTP: certificates are checked by the OS
//! trust store (rustls-platform-verifier). On iOS that is Security.framework,
//! so a CA the user turned on in Settings → General → About → Certificate
//! Trust Settings (e.g. a local signer app's own CA on wss://127.0.0.1) is
//! accepted, as in Safari.

#![allow(deprecated)]
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use sha2::{Digest, Sha256};

/// Shared by relay WebSockets and every ureq agent, so the certificate
/// chain checks are cached (CachingVerifier) and TLS sessions resumed across all of them.
pub fn client_config() -> Arc<rustls::ClientConfig> {
    static CFG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    CFG.get_or_init(|| {
        let provider = Arc::new(rustls::crypto::ring::default_provider() /* ring: no post-quantum, fine for relays */);
        let platform = rustls_platform_verifier::Verifier::new(provider.clone()).expect("platform verifier");
        let cfg = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("tls versions")
            .dangerous() // not dangerous: the platform verifier still checks every new chain
            .with_custom_certificate_verifier(Arc::new(CachingVerifier::new(Arc::new(platform), VERIFIED_TTL, VERIFIED_MAX)))
            .with_no_client_auth();
        Arc::new(cfg)
    })
    .clone()
}

const VERIFIED_TTL: Duration = Duration::from_secs(60 * 60);
const VERIFIED_MAX: usize = 256;

/// Remembers chains the inner verifier accepted, keyed by server name and the
/// SHA-256 of the end-entity and intermediate certificates, for `ttl`. A
/// repeat of the same chain within that time skips the platform check (on
/// Android a JVM PKIX run that fetches and parses CRLs; on iOS a
/// Security.framework trust evaluation). Failures are never remembered, and
/// handshake signatures are always checked by the inner verifier.
#[derive(Debug)]
pub struct CachingVerifier {
    inner: Arc<dyn ServerCertVerifier>,
    ttl: Duration,
    max: usize,
    verified: Mutex<HashMap<[u8; 32], Instant>>,
}

impl CachingVerifier {
    pub fn new(inner: Arc<dyn ServerCertVerifier>, ttl: Duration, max: usize) -> Self {
        Self { inner, ttl, max, verified: Mutex::new(HashMap::new()) }
    }

    fn chain_key(server_name: &ServerName<'_>, end_entity: &CertificateDer<'_>, intermediates: &[CertificateDer<'_>]) -> [u8; 32] {
        let mut h = Sha256::new();
        let name = server_name.to_str();
        for part in std::iter::once(name.as_bytes()).chain(std::iter::once(end_entity.as_ref())).chain(intermediates.iter().map(|c| c.as_ref())) {
            h.update((part.len() as u64).to_be_bytes());
            h.update(part);
        }
        h.finalize().into()
    }
}

impl ServerCertVerifier for CachingVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let key = Self::chain_key(server_name, end_entity, intermediates);
        if let Some(at) = self.verified.lock().unwrap().get(&key) {
            if at.elapsed() < self.ttl {
                return Ok(ServerCertVerified::assertion());
            }
        }
        let ok = self.inner.verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)?;
        let mut verified = self.verified.lock().unwrap();
        let ttl = self.ttl;
        verified.retain(|_, at| at.elapsed() < ttl);
        if verified.len() >= self.max {
            if let Some(oldest) = verified.iter().min_by_key(|(_, at)| **at).map(|(k, _)| *k) {
                verified.remove(&oldest);
            }
        }
        verified.insert(key, Instant::now());
        Ok(ok)
    }

    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &rustls::DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &rustls::DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.inner.supported_verify_schemes()
    }

    fn requires_raw_public_keys(&self) -> bool {
        self.inner.requires_raw_public_keys()
    }

    fn root_hint_subjects(&self) -> Option<&[rustls::DistinguishedName]> {
        self.inner.root_hint_subjects()
    }
}

pub type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// WebSocket connect (ws:// or wss://) using the platform verifier.
pub async fn connect_ws(url: &str) -> Result<(Ws, tokio_tungstenite::tungstenite::handshake::client::Response), tokio_tungstenite::tungstenite::Error> {
    tokio_tungstenite::connect_async_tls_with_config(url, None, false, Some(tokio_tungstenite::Connector::Rustls(client_config()))).await
}

/// One ureq agent per use, kept for the whole run so its connection pool and
/// TLS sessions are reused (a new agent per request redoes the full handshake
/// and certificate check every time). TLS goes through `client_config()`.
fn shared_agent(cell: &'static OnceLock<ureq::Agent>, config: fn(ureq::config::ConfigBuilder<ureq::typestate::AgentScope>) -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope>) -> ureq::Agent {
    cell.get_or_init(|| agent(config(ureq::Agent::config_builder()).build(), ureq::unversioned::resolver::DefaultResolver::default())).clone()
}

fn agent(config: ureq::config::Config, resolver: impl ureq::unversioned::resolver::Resolver) -> ureq::Agent {
    use ureq::unversioned::transport::{ConnectProxyConnector, Connector, TcpConnector};
    let connector = ().chain(ConnectProxyConnector::default()).chain(TcpConnector::default()).chain(ureq_rustls::SharedConfigConnector);
    ureq::Agent::with_parts(config, connector, resolver)
}

/// Link previews: 8 s, and the crawler User-Agent many sites (YouTube, X)
/// require before they put OG tags in the page.
pub fn preview_agent() -> ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    shared_agent(&AGENT, |b| b.timeout_global(Some(Duration::from_secs(8))).user_agent("facebookexternalhit/1.1 (compatible; nosnya)"))
}

/// X embed data (cdn.syndication.twimg.com): 8 s.
pub fn x_embed_agent() -> ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    shared_agent(&AGENT, |b| b.timeout_global(Some(Duration::from_secs(8))))
}

/// NIP-05 lookups of an address the user typed: no redirects. The caller sets the time limit.
pub fn nip05_agent() -> ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    shared_agent(&AGENT, |b| b.max_redirects(0))
}

/// The same for addresses other people wrote; `resolver` decides where it may connect.
/// No proxy: it would look the name up itself, past that check.
pub fn nip05_public_agent(resolver: impl ureq::unversioned::resolver::Resolver) -> ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| agent(ureq::Agent::config_builder().max_redirects(0).proxy(None).build(), resolver)).clone()
}

/// Covers of songs: https only, no redirects, and no proxy, as above. The caller sets the time limit.
pub fn cover_agent(resolver: impl ureq::unversioned::resolver::Resolver) -> ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| agent(ureq::Agent::config_builder().https_only(true).max_redirects(0).proxy(None).build(), resolver)).clone()
}

/// Relay NIP-11 documents: 6 s.
pub fn nip11_agent() -> ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    shared_agent(&AGENT, |b| b.timeout_global(Some(Duration::from_secs(6))))
}

/// LNURL / zap requests: 15 s, error statuses returned as responses.
pub fn zap_agent() -> ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    shared_agent(&AGENT, |b| b.timeout_global(Some(Duration::from_secs(15))).http_status_as_error(false))
}

/// Blossom uploads: 120 s, error statuses returned as responses.
pub fn upload_agent() -> ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    shared_agent(&AGENT, |b| b.timeout_global(Some(Duration::from_secs(120))).http_status_as_error(false))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Counts chain checks; rejects any chain whose end-entity starts with 0xff.
    #[derive(Debug, Default)]
    struct CountingVerifier {
        calls: AtomicUsize,
    }

    impl ServerCertVerifier for CountingVerifier {
        fn verify_server_cert(&self, end_entity: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if end_entity.as_ref().first() == Some(&0xff) {
                return Err(rustls::Error::InvalidCertificate(rustls::CertificateError::UnknownIssuer));
            }
            Ok(ServerCertVerified::assertion())
        }
        fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &rustls::DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
            Ok(HandshakeSignatureValid::assertion())
        }
        fn verify_tls13_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &rustls::DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
            Ok(HandshakeSignatureValid::assertion())
        }
        fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
            vec![]
        }
    }

    fn verify(v: &CachingVerifier, name: &str, leaf: &[u8], mid: &[u8]) -> bool {
        let name = ServerName::try_from(name.to_string()).unwrap();
        v.verify_server_cert(&CertificateDer::from(leaf.to_vec()), &[CertificateDer::from(mid.to_vec())], &name, &[], UnixTime::now()).is_ok()
    }

    fn caching(ttl: Duration, max: usize) -> (Arc<CountingVerifier>, CachingVerifier) {
        let inner = Arc::new(CountingVerifier::default());
        (inner.clone(), CachingVerifier::new(inner, ttl, max))
    }

    #[test]
    fn same_chain_twice_checks_once() {
        let (inner, v) = caching(VERIFIED_TTL, VERIFIED_MAX);
        assert!(verify(&v, "relay.example", &[1], &[2]));
        assert!(verify(&v, "relay.example", &[1], &[2]));
        assert_eq!(inner.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn failure_is_not_cached() {
        let (inner, v) = caching(VERIFIED_TTL, VERIFIED_MAX);
        assert!(!verify(&v, "relay.example", &[0xff], &[2]));
        assert!(!verify(&v, "relay.example", &[0xff], &[2]));
        assert_eq!(inner.calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn other_name_or_chain_is_checked_again() {
        let (inner, v) = caching(VERIFIED_TTL, VERIFIED_MAX);
        assert!(verify(&v, "a.example", &[1], &[2]));
        assert!(verify(&v, "b.example", &[1], &[2]));
        assert!(verify(&v, "a.example", &[1], &[3]));
        assert!(verify(&v, "a.example", &[4], &[2]));
        assert_eq!(inner.calls.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn expired_entry_is_checked_again() {
        let (inner, v) = caching(Duration::from_millis(20), VERIFIED_MAX);
        assert!(verify(&v, "relay.example", &[1], &[2]));
        std::thread::sleep(Duration::from_millis(40));
        assert!(verify(&v, "relay.example", &[1], &[2]));
        assert_eq!(inner.calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn keeps_at_most_max_entries() {
        let (inner, v) = caching(VERIFIED_TTL, 2);
        for leaf in [1u8, 2, 3] {
            assert!(verify(&v, "relay.example", &[leaf], &[9]));
        }
        assert_eq!(v.verified.lock().unwrap().len(), 2);
        assert!(verify(&v, "relay.example", &[1], &[9])); // oldest was dropped
        assert_eq!(inner.calls.load(Ordering::SeqCst), 4);
    }
}

/// ureq's own rustls connector builds its config from `TlsConfig` and cannot
/// take a custom verifier, so this one wraps the transport with `client_config()`.
mod ureq_rustls {
    use std::fmt;
    use std::io::{Read, Write};

    use rustls::pki_types::ServerName;
    use rustls::{ClientConnection, StreamOwned};
    use ureq::unversioned::transport::{Buffers, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout, Transport, TransportAdapter};

    #[derive(Debug)]
    pub struct SharedConfigConnector;

    impl<In: Transport> Connector<In> for SharedConfigConnector {
        type Out = Either<In, RustlsTransport>;

        fn connect(&self, details: &ConnectionDetails, chained: Option<In>) -> Result<Option<Self::Out>, ureq::Error> {
            let Some(transport) = chained else {
                return Err(ureq::Error::Tls("no transport to wrap in TLS"));
            };
            if !details.needs_tls() || transport.is_tls() {
                return Ok(Some(Either::A(transport)));
            }
            let host = details.uri.host().ok_or(ureq::Error::Tls("no host for TLS"))?;
            let host = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(host);
            let name = ServerName::try_from(host).map_err(|_| ureq::Error::Tls("invalid TLS server name"))?.to_owned();
            let mut conn = ClientConnection::new(super::client_config(), name)?;
            let mut sock = TransportAdapter::new(transport.boxed(), details.current_time.clone());
            sock.set_timeout(details.timeout);
            conn.complete_io(&mut sock)?;
            let buffers = LazyBuffers::new(details.config.input_buffer_size(), details.config.output_buffer_size());
            Ok(Some(Either::B(RustlsTransport { buffers, stream: StreamOwned { conn, sock } })))
        }
    }

    pub struct RustlsTransport {
        buffers: LazyBuffers,
        stream: StreamOwned<ClientConnection, TransportAdapter>,
    }

    impl fmt::Debug for RustlsTransport {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("RustlsTransport").field("chained", &self.stream.sock.inner()).finish()
        }
    }

    impl Transport for RustlsTransport {
        fn buffers(&mut self) -> &mut dyn Buffers {
            &mut self.buffers
        }

        fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
            self.stream.get_mut().set_timeout(timeout);
            let output = &self.buffers.output()[..amount];
            self.stream.write_all(output)?;
            Ok(())
        }

        fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
            self.stream.get_mut().set_timeout(timeout);
            let input = self.buffers.input_append_buf();
            let amount = self.stream.read(input)?;
            self.buffers.input_appended(amount);
            Ok(amount > 0)
        }

        fn is_open(&mut self) -> bool {
            self.stream.get_mut().get_mut().is_open()
        }

        fn is_tls(&self) -> bool {
            true
        }
    }
}
