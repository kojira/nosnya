//! The private part of a NIP-51 list: a JSON array of tags in `content`, encrypted to
//! ourselves. Written with NIP-44; what older apps wrote with NIP-04 is read too. Errors
//! say nothing about the text, which must stay in memory.
use super::Signer;
use crate::nip46::RemoteSigner;
use nostr::prelude::*;

pub(super) type Tags = Vec<Vec<String>>;

/// None unless it is an array of tags, each with a name.
pub(super) fn parse(plain: &str) -> Option<Tags> {
    serde_json::from_str::<Tags>(plain).ok().filter(|tags| tags.iter().all(|t| !t.is_empty()))
}

pub(super) fn decrypt_local(keys: &Keys, content: &str) -> Option<Tags> {
    let me = keys.public_key();
    let plain = if content.contains("?iv=") { keys.nip04_decrypt(&me, content).ok() } else { keys.nip44_decrypt(&me, content).ok() };
    parse(&plain?)
}

/// None also when the signer refuses or does not answer.
pub(super) async fn decrypt_remote(signer: &RemoteSigner, content: String) -> Option<Tags> {
    parse(&signer.private_list(content, false).await.ok()?)
}

/// What a remote signer made is read back once: it replaces the only copy.
pub(super) async fn encrypt(signer: &Signer, plain: &str) -> Option<String> {
    match signer {
        Signer::Local(k) => k.nip44_encrypt(&k.public_key(), plain).ok(),
        Signer::Remote(r) => {
            use base64::Engine as _;
            let data = r.private_list(plain.into(), true).await.ok()?;
            let bytes = base64::engine::general_purpose::STANDARD.decode(&data).ok()?;
            let sound = bytes.len() >= 99 && bytes[0] == 2 && r.private_list(data.clone(), false).await.ok()? == plain;
            sound.then_some(data)
        }
        Signer::ReadOnly(_) => None,
    }
}
