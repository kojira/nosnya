use super::*;
use crate::push_wire::{digest, seal, Change, Request, MUTED_MAX, MUTED_PREFIX_LEN, RELAYS, REQUEST};
use futures_util::{stream::FuturesUnordered, StreamExt};
#[path = "../push_exchange.rs"]
mod transport;

fn invalid() -> NosnyaError {
    NosnyaError::Msg("通知の登録に失敗しました".into())
}

/// Escaped body bytes that keep the sealed request under `push_wire::fresh`'s limit.
const BODY_BUDGET: usize = 30_000;

/// Newest first; both sources keep their newest entries when the list is cut.
fn muted_prefixes(synced: Vec<String>, local: Vec<String>) -> Vec<String> {
    let (mut a, mut b) = (synced.into_iter().rev(), local.into_iter().rev());
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    loop {
        let (x, y) = (a.next(), b.next());
        if x.is_none() && y.is_none() {
            return out;
        }
        for pk in [x, y].into_iter().flatten() {
            if pk.len() == 64 && pk.bytes().all(|c| c.is_ascii_hexdigit()) {
                let prefix = pk[..MUTED_PREFIX_LEN].to_ascii_lowercase();
                if out.len() < MUTED_MAX && seen.insert(prefix.clone()) {
                    out.push(prefix);
                }
            }
        }
    }
}

/// Adds `settings.muted_prefixes`, dropping the oldest entries to fit `budget`.
fn with_muted(body: String, mut prefixes: Vec<String>, budget: usize) -> Result<String, NosnyaError> {
    let mut value: serde_json::Value = serde_json::from_str(&body).map_err(|_| invalid())?;
    if !value.get("settings").is_some_and(serde_json::Value::is_object) {
        return Ok(body);
    }
    loop {
        let settings = value["settings"].as_object_mut().ok_or_else(invalid)?;
        if prefixes.is_empty() {
            settings.remove("muted_prefixes");
        } else {
            settings.insert("muted_prefixes".into(), prefixes.clone().into());
        }
        let out = value.to_string();
        let escaped = serde_json::to_string(&out).map_err(|_| invalid())?.len();
        if escaped <= budget {
            return Ok(out);
        }
        if prefixes.is_empty() {
            return Err(invalid());
        }
        // Each escaped entry is `\"<16 hex>\",`.
        let over = (escaped - budget).div_ceil(MUTED_PREFIX_LEN + 5).min(prefixes.len());
        prefixes.truncate(prefixes.len() - over);
    }
}

impl Engine {
    /// Public, private (when readable) and device-only muted people for the push server.
    pub(super) fn push_muted_prefixes(&self) -> Vec<String> {
        let local = self.local_mutes.lock().unwrap().pubkeys.clone();
        let synced = self.my_pubkey().map(|me| self.current_mute_list(&me).0).unwrap_or_default();
        let synced = synced.into_iter().filter(|t| t.first().map(String::as_str) == Some("p")).filter_map(|t| t.get(1).cloned()).collect();
        muted_prefixes(synced, local)
    }

    /// Changes whenever the muted list sent with push settings changes.
    pub(super) fn muted_revision_for_push(&self) -> String {
        let generation = self.mute_gen.load(std::sync::atomic::Ordering::Acquire);
        let mut cache = self.push_muted_cache.lock().unwrap();
        if let Some((_, revision)) = cache.as_ref().filter(|(g, _)| *g == generation) {
            return revision.clone();
        }
        let revision = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(self.push_muted_prefixes().join(",")));
        *cache = Some((generation, revision.clone()));
        revision
    }
}

impl Engine {
    pub(super) fn sync_installation(
        &self,
        service: &str,
        secret: &str,
        body: String,
        challenge: Option<String>,
        account: Option<String>,
    ) -> Result<String, NosnyaError> {
        let service = PublicKey::from_hex(service).map_err(|_| invalid())?;
        let device = Keys::parse(secret).map_err(|_| invalid())?;
        let body = with_muted(body, self.push_muted_prefixes(), BODY_BUDGET)?;
        let change: Change = serde_json::from_str(&body).map_err(|_| invalid())?;
        let revision = digest(service, device.public_key(), &body);
        let proof = if change.settings.is_some() {
            let signer = self.keys.lock().unwrap().clone().ok_or_else(invalid)?;
            if Some(signer.pubkey().to_hex()) != account {
                return Err(invalid());
            }
            let builder = EventBuilder::new(Kind::Custom(REQUEST), revision.clone());
            let ev = match signer {
                Signer::ReadOnly(_) => return Err(invalid()),
                Signer::Local(k) => builder.finalize(&k)?,
                Signer::Remote(r) => {
                    let unsigned = builder.finalize_unsigned(r.user_pubkey());
                    let expected = unsigned.compute_id();
                    let ev = self.rt.block_on(r.sign(unsigned)).map_err(|_| invalid())?;
                    if ev.id != expected || ev.verify().is_err() {
                        return Err(invalid());
                    }
                    ev
                }
            };
            if self.my_pubkey() != account {
                return Err(invalid());
            }
            Some(ev.as_json())
        } else {
            None
        };
        let event = seal(
            &device,
            service,
            REQUEST,
            &Request {
                body,
                proof,
                challenge,
            },
        )
        .ok_or_else(invalid)?;
        self.rt.block_on(async {
            let mut jobs = RELAYS
                .into_iter()
                .map(|url| {
                    let (event, device, revision) = (&event, &device, revision.as_str());
                    tokio::time::timeout(Duration::from_secs(10), async move {
                        let (ws, _) = crate::tls::connect_ws(url).await.ok()?;
                        transport::exchange(ws, event, device, service, revision).await
                    })
                })
                .collect::<FuturesUnordered<_>>();
            while let Some(result) = jobs.next().await {
                if let Ok(Some(status)) = result {
                    return Ok(format!("{status}:{revision}"));
                }
            }
            Err(invalid())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(n: usize) -> String {
        format!("{n:016x}{}", "a".repeat(48))
    }

    #[test]
    fn muted_prefixes_merge_sources_newest_first_and_cap() {
        let synced = vec![key(1), key(2), "bad".into()];
        let local = vec![key(2).to_uppercase(), key(3)];
        assert_eq!(muted_prefixes(synced, local), [key(3)[..16].to_owned(), key(2)[..16].to_owned(), key(1)[..16].to_owned()]);
        let many: Vec<String> = (0..1500).map(key).collect();
        let out = muted_prefixes(many, vec![]);
        assert_eq!(out.len(), MUTED_MAX);
        assert_eq!(out[0], key(1499)[..16]);
    }

    #[test]
    fn muted_prefixes_drop_oldest_over_budget() {
        let body = serde_json::json!({"seq": 1, "nonce": "n", "settings": {"token": "t", "channels": [], "language": "ja"}}).to_string();
        let prefixes: Vec<String> = (0..1000).map(|n| key(n)[..16].to_owned()).collect();
        let out = with_muted(body.clone(), prefixes.clone(), 5_000).unwrap();
        assert!(serde_json::to_string(&out).unwrap().len() <= 5_000);
        let change: Change = serde_json::from_str(&out).unwrap();
        let sent = change.settings.unwrap().muted_prefixes;
        assert!(sent.len() > 100 && sent.len() < 1000);
        assert_eq!(sent, prefixes[..sent.len()]);
        let all = with_muted(body.clone(), prefixes.clone(), BODY_BUDGET).unwrap();
        let change: Change = serde_json::from_str(&all).unwrap();
        assert_eq!(change.settings.unwrap().muted_prefixes.len(), 1000);
        let revoke = serde_json::json!({"seq": 2, "nonce": "n"}).to_string();
        assert_eq!(with_muted(revoke.clone(), prefixes, 10).unwrap(), revoke);
        assert!(!with_muted(body, vec![], BODY_BUDGET).unwrap().contains("muted_prefixes"));
    }

    #[test]
    fn push_muted_revision_follows_local_and_synced_mutes() {
        let me = Keys::generate();
        let other = Keys::generate().public_key().to_hex();
        let dir = std::env::temp_dir().join(format!("nosnya-push-mute-{}", me.public_key()));
        let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
        e.set_fallback_relays(vec!["ws://localhost:1/".into()]);
        *e.keys.lock().unwrap() = Some(Signer::Local(me.clone()));
        let empty = e.push_muted_revision();
        e.set_muted_local(other.clone(), true).unwrap();
        let local = e.push_muted_revision();
        assert_ne!(empty, local);
        assert_eq!(e.push_muted_prefixes(), [other[..16].to_owned()]);
        e.set_muted_local(other.clone(), false).unwrap();
        assert_eq!(e.push_muted_revision(), empty);
        let data = serde_json::json!([["p", other]]).to_string();
        let list = EventBuilder::new(Kind::MuteList, me.nip44_encrypt(&me.public_key(), &data).unwrap()).finalize(&me).unwrap();
        e.store.ingest_own_event(&list.as_json()).unwrap();
        e.mutes_changed();
        assert_eq!(e.push_muted_revision(), local);
        let _ = std::fs::remove_dir_all(dir);
    }
}
