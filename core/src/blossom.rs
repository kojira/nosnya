//! Blossom media upload (BUD-01/02, upload auth = kind 24242).
//!
//! The app compresses the image first; this module hashes it, builds the
//! authorization event (signed locally or by the NIP-46 signer), PUTs the
//! bytes to `<server>/upload`, and returns the blob descriptor.

use std::time::Duration;

use nostr::prelude::*;
use sha2::{Digest, Sha256};

pub const DEFAULT_SERVER: &str = "https://share.yabu.me";

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct UploadedBlob {
    pub url: String,
    pub sha256: String,
    pub size: u64,
    pub mime: String,
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

/// Unsigned BUD-02 upload authorization (kind 24242).
pub fn auth_event(pubkey: PublicKey, sha256: &str, size: u64, server: &str) -> UnsignedEvent {
    let exp = Timestamp::now().as_secs() + 300;
    let mut tags = vec![
        Tag::parse(["t", "upload"]).unwrap(),
        Tag::parse(["x", sha256]).unwrap(),
        Tag::parse(["expiration", exp.to_string().as_str()]).unwrap(),
        Tag::parse(["size", size.to_string().as_str()]).unwrap(),
    ];
    if let Some(host) = url::Url::parse(server).ok().and_then(|u| u.host_str().map(str::to_string)) {
        tags.push(Tag::parse(["server", host.as_str()]).unwrap());
    }
    EventBuilder::new(Kind::Custom(24242), "Upload image from nosnya").tags(tags).finalize_unsigned(pubkey)
}

/// Normalize a server base URL: https, no trailing slash.
pub fn normalize_server(s: &str) -> Option<String> {
    let s = s.trim();
    let s = if s.contains("://") { s.to_string() } else { format!("https://{s}") };
    let u = url::Url::parse(&s).ok()?;
    if u.scheme() != "https" && u.scheme() != "http" {
        return None;
    }
    Some(u.as_str().trim_end_matches('/').to_string())
}

/// PUT the blob with the signed authorization. Blocking (run off async threads).
pub fn put(server: &str, data: &[u8], mime: &str, auth: &Event) -> Result<UploadedBlob, String> {
    use base64::Engine as _;
    let token = base64::engine::general_purpose::STANDARD.encode(auth.as_json());
    let agent: ureq::Agent = ureq::Agent::config_builder().tls_config(crate::tls::ureq_tls())
        .timeout_global(Some(Duration::from_secs(120)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut resp = agent
        .put(&format!("{server}/upload"))
        .header("Authorization", &format!("Nostr {token}"))
        .header("Content-Type", mime)
        .send(data)
        .map_err(|e| format!("アップロードに失敗しました: {e}"))?;
    let status = resp.status().as_u16();
    let reason = resp.headers().get("x-reason").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let body = resp.body_mut().read_to_string().unwrap_or_default();
    if !(200..300).contains(&status) {
        let why = if reason.is_empty() { body.chars().take(200).collect() } else { reason };
        return Err(format!("サーバーが受け付けませんでした（{status}）: {why}"));
    }
    let v: serde_json::Value = serde_json::from_str(&body).map_err(|_| format!("サーバーの応答を読めません: {}", body.chars().take(120).collect::<String>()))?;
    let url = v.get("url").and_then(|x| x.as_str()).ok_or("応答に url がありません")?.to_string();
    let expected = sha256_hex(data);
    let got = v.get("sha256").and_then(|x| x.as_str()).unwrap_or(&expected).to_string();
    if got != expected {
        // the server changed the file (allowed by BUD-05 media servers); keep its hash
    }
    Ok(UploadedBlob { url, sha256: got, size: v.get("size").and_then(|x| x.as_u64()).unwrap_or(data.len() as u64), mime: v.get("type").and_then(|x| x.as_str()).unwrap_or(mime).to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_event_has_required_tags() {
        let k = Keys::generate();
        let ev = auth_event(k.public_key(), "ab".repeat(32).as_str(), 1234, "https://share.yabu.me").finalize(&k).unwrap();
        assert_eq!(ev.kind.as_u16(), 24242);
        let tags: Vec<Vec<String>> = ev.tags.iter().map(|t| t.as_slice().to_vec()).collect();
        assert!(tags.contains(&vec!["t".into(), "upload".into()]));
        assert!(tags.contains(&vec!["x".into(), "ab".repeat(32)]));
        assert!(tags.contains(&vec!["server".into(), "share.yabu.me".into()]));
        assert!(tags.iter().any(|t| t[0] == "expiration"));
        assert_eq!(normalize_server("share.yabu.me/").as_deref(), Some("https://share.yabu.me"));
        assert_eq!(normalize_server("ftp://x"), None);
    }
}
