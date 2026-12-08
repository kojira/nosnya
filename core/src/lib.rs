//! nosra core: Nostr protocol, storage and relay selection for the iOS app.

pub mod cluster;

uniffi::setup_scaffolding!();

#[uniffi::export]
pub fn core_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}
