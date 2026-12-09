//! nosnya core: Nostr protocol, storage and relay selection for the iOS app.

pub mod blossom;
pub mod chanindex;
pub mod cluster;
pub mod content;
pub mod nip46;
pub mod ogp;
pub mod discovery;
pub mod engine;
pub mod relay;
pub mod store;

uniffi::setup_scaffolding!();

#[uniffi::export]
pub fn core_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// `note1…` for an event id hex.
#[uniffi::export]
pub fn note_bech32(id: String) -> Result<String, engine::NosnyaError> {
    use nostr::prelude::*;
    let e = EventId::from_hex(&id).map_err(|e| engine::NosnyaError::Msg(e.to_string()))?;
    e.to_bech32().map_err(|e| engine::NosnyaError::Msg(e.to_string()))
}
