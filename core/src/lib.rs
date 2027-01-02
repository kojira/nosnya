//! nosnya core: Nostr protocol, storage and relay selection for the iOS app.

#[cfg(target_os = "android")]
mod android;
pub mod blossom;
pub mod chanindex;
pub mod cluster;
pub mod content;
pub mod cover;
pub mod draw;
pub mod emoji_image;
pub mod curation;
pub mod disk_cache;
pub mod keyderive;
pub mod nip05;
pub mod nip46;
pub mod ogp;
pub mod prune;
pub mod shown;
pub mod discovery;
pub mod engine;
pub mod relay;
mod mute_rules;
pub mod now_playing;
mod push_wire;
pub mod store;
pub mod song;
pub mod svgimg;
mod svglimit;
pub mod tls;
pub mod webp;
pub mod yo;
pub mod zap;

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
    // encoding a valid id cannot fail (Infallible)
    Ok(e.to_bech32()?)
}

/// Encode RGBA pixels to WebP, embedding the ICC colour profile (if any).
#[uniffi::export]
pub fn encode_webp(rgba: Vec<u8>, width: u32, height: u32, quality: f32, icc: Vec<u8>) -> Result<Vec<u8>, engine::NosnyaError> {
    webp::encode_rgba(&rgba, width, height, quality, &icc).map_err(|e| engine::NosnyaError::Msg(e.to_string()))
}
