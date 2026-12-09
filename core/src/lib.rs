//! nosra core: Nostr protocol, storage and relay selection for the iOS app.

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
