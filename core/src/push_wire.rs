//! Shared wire format. Only encrypted envelopes leave the device; the account
//! signs a domain-separated digest inside the envelope (also for NIP-46).
use nostr::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const REQUEST: u16 = 24781;
pub const RESPONSE: u16 = 24782;
/// First hex digits of a muted key compared by the server.
pub const MUTED_PREFIX_LEN: usize = 16;
pub const MUTED_MAX: usize = 1000;
pub const MUTED_WORDS_MAX: usize = 500;
/// UTF-8 bytes. A longer word is left out: cut short it would hide more.
pub const MUTED_WORD_LEN: usize = 256;
pub const RELAYS: [&str; 3] = [
    "wss://x.kojira.io/",
    "wss://n.kojira.io/",
    "wss://r.kojira.io/",
];
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(default)]
    pub images: bool,
    #[serde(default)]
    pub keywords: std::collections::BTreeMap<String, bool>,
    pub token: String,
    pub channels: Vec<String>,
    pub language: String,
    /// Random account-session handle; absent on legacy installations.
    pub session: Option<String>,
    /// Author hex -> opt-in bits: 1 replies, 2 public chat. Ordinary posts always included.
    #[serde(default)]
    pub authors: std::collections::BTreeMap<String, u8>,
    /// First 16 hex digits of muted authors' keys, newest first; absent on legacy apps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub muted_prefixes: Vec<String>,
    /// Muted words, trimmed and lowercase, newest first; absent on legacy apps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub muted_words: Vec<String>,
    /// Hide replies and mentions with a link from people the account does not follow.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_stranger_links: bool,
    /// Where an Android installation receives; `token` is empty then. Absent for APNs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_push: Option<WebPush>,
}
/// A Web Push subscription (RFC 8030 and 8291), as UnifiedPush gives it to the app.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebPush {
    pub endpoint: String,
    /// Uncompressed P-256 point and 16 random bytes, both base64url without padding.
    pub p256dh: String,
    pub auth: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub inbox: Option<Inbox>,
    pub nonce: String,
    pub read: Option<Read>,
    pub seq: u64,
    pub settings: Option<Settings>, // None = revoke, authenticated by installation key even after logout
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inbox {
    pub session: String,
    pub owner: String,
    pub revision: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Read {
    pub session: String,
    pub through_ms: u64,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub body: String,
    pub proof: Option<String>,
    pub challenge: Option<String>,
}
#[derive(Serialize, Deserialize, PartialEq, Debug)]
pub struct Ack {
    pub event: String,
    pub revision: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ids: Option<Vec<String>>,
}
pub fn digest(service: PublicKey, device: PublicKey, body: &str) -> String {
    hex::encode(Sha256::digest(format!(
        "nosnya.push.v1:{}:{}:{body}",
        service.to_hex(),
        device.to_hex()
    )))
}
pub fn fresh(event: &Event, kind: u16) -> bool {
    event.kind.as_u16() == kind
        && event
            .created_at
            .as_secs()
            .abs_diff(Timestamp::now().as_secs())
            <= 60
        && event.content.len() <= 48_000
        && event.verify().is_ok()
}
pub fn seal<T: Serialize>(keys: &Keys, peer: PublicKey, kind: u16, data: &T) -> Option<Event> {
    let cipher = keys
        .nip44_encrypt(&peer, &serde_json::to_string(data).ok()?)
        .ok()?;
    EventBuilder::new(Kind::Custom(kind), cipher)
        .tag(Tag::parse(["p", &peer.to_hex()]).ok()?)
        .finalize(keys)
        .ok()
}
pub fn open<T: serde::de::DeserializeOwned>(keys: &Keys, event: &Event, kind: u16) -> Option<T> {
    if event.tags.len() != 1
        || event.tags.iter().next()?.as_slice() != ["p", keys.public_key().to_hex().as_str()]
        || !fresh(event, kind)
    {
        return None;
    }
    serde_json::from_str(&keys.nip44_decrypt(&event.pubkey, &event.content).ok()?).ok()
}
