//! The service side of `push_wire`'s open and seal with the corrected time.
//! The shared file reads the device clock, which is right for the app only.
use nostr::prelude::*;
use serde::{de::DeserializeOwned, Serialize};

pub(super) fn fresh(event: &Event, kind: u16, now: u64) -> bool {
    event.kind.as_u16() == kind
        && event.created_at.as_secs().abs_diff(now) <= 60
        && event.content.len() <= 48_000
        && event.verify().is_ok()
}
pub(super) fn seal<T: Serialize>(
    keys: &Keys,
    peer: PublicKey,
    kind: u16,
    now: u64,
    data: &T,
) -> Option<Event> {
    let cipher = keys
        .nip44_encrypt(&peer, &serde_json::to_string(data).ok()?)
        .ok()?;
    EventBuilder::new(Kind::Custom(kind), cipher)
        .tag(Tag::parse(["p", &peer.to_hex()]).ok()?)
        .custom_created_at(Timestamp::from(now))
        .finalize(keys)
        .ok()
}
pub(super) fn open<T: DeserializeOwned>(
    keys: &Keys,
    event: &Event,
    kind: u16,
    now: u64,
) -> Option<T> {
    if event.tags.len() != 1
        || event.tags.iter().next()?.as_slice() != ["p", keys.public_key().to_hex().as_str()]
        || !fresh(event, kind, now)
    {
        return None;
    }
    serde_json::from_str(&keys.nip44_decrypt(&event.pubkey, &event.content).ok()?).ok()
}
