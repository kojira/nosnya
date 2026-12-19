//! TLS for relays, signer apps and HTTP: certificates are checked by the OS
//! trust store (rustls-platform-verifier). On iOS that is Security.framework,
//! so a CA the user turned on in Settings → General → About → Certificate
//! Trust Settings (e.g. a local signer app's own CA on wss://127.0.0.1) is
//! accepted, as in Safari.

#![allow(deprecated)]
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use rustls_platform_verifier::BuilderVerifierExt;

pub fn client_config() -> Arc<rustls::ClientConfig> {
    static CFG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    CFG.get_or_init(|| {
        let provider = Arc::new(rustls::crypto::ring::default_provider() /* ring: no post-quantum, fine for relays */);
        let cfg = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("tls versions")
            .with_platform_verifier()
            .expect("platform verifier")
            .with_no_client_auth();
        Arc::new(cfg)
    })
    .clone()
}

pub type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// WebSocket connect (ws:// or wss://) using the platform verifier.
pub async fn connect_ws(url: &str) -> Result<(Ws, tokio_tungstenite::tungstenite::handshake::client::Response), tokio_tungstenite::tungstenite::Error> {
    tokio_tungstenite::connect_async_tls_with_config(url, None, false, Some(tokio_tungstenite::Connector::Rustls(client_config()))).await
}

/// ureq agent builder with the platform verifier.
fn ureq_tls() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider() /* ring: no post-quantum, fine for relays */))
        .build()
}

/// One ureq agent per use, kept for the whole run so its connection pool and
/// TLS sessions are reused (a new agent per request redoes the full handshake
/// and certificate check every time).
fn shared_agent(cell: &'static OnceLock<ureq::Agent>, config: fn(ureq::config::ConfigBuilder<ureq::typestate::AgentScope>) -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope>) -> ureq::Agent {
    cell.get_or_init(|| config(ureq::Agent::config_builder().tls_config(ureq_tls())).build().into()).clone()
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

/// NIP-05 lookups: 8 s, no redirects.
pub fn nip05_agent() -> ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    shared_agent(&AGENT, |b| b.timeout_global(Some(Duration::from_secs(8))).max_redirects(0))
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
