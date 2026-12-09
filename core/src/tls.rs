//! TLS for relays, signer apps and HTTP: certificates are checked by the OS
//! trust store (rustls-platform-verifier). On iOS that is Security.framework,
//! so a CA the user turned on in Settings → General → About → Certificate
//! Trust Settings (e.g. a local signer app's own CA on wss://127.0.0.1) is
//! accepted, as in Safari.

#![allow(deprecated)]
use std::sync::{Arc, OnceLock};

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
pub fn ureq_tls() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider() /* ring: no post-quantum, fine for relays */))
        .build()
}
