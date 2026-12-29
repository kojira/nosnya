use super::*;
use crate::push_wire::{digest, seal, Change, Request, MUTED_MAX, MUTED_PREFIX_LEN, MUTED_WORDS_MAX, MUTED_WORD_LEN, RELAYS, REQUEST};
use futures_util::{stream::FuturesUnordered, StreamExt};
#[path = "../push_exchange.rs"]
mod transport;

fn invalid() -> NosnyaError {
    NosnyaError::Msg("通知の登録に失敗しました".into())
}

/// Escaped body bytes that keep the sealed request under `push_wire::fresh`'s limit.
const BODY_BUDGET: usize = 30_000;

/// Escaped bytes for muted words, so they leave room for a full list of people.
const WORDS_BUDGET: usize = 8_000;

/// The mutes the server needs to stay quiet about what the app hides.
#[derive(Clone, Default)]
struct PushMutes {
    prefixes: Vec<String>,
    words: Vec<String>,
    hide_stranger_links: bool,
}

/// Newest first, taking turns, so both sources keep their newest entries when the list is cut.
fn newest_first(synced: Vec<String>, local: Vec<String>) -> Vec<String> {
    let (mut a, mut b) = (synced.into_iter().rev(), local.into_iter().rev());
    let mut out = Vec::new();
    loop {
        let (x, y) = (a.next(), b.next());
        if x.is_none() && y.is_none() {
            return out;
        }
        out.extend([x, y].into_iter().flatten());
    }
}

fn muted_prefixes(synced: Vec<String>, local: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    newest_first(synced, local)
        .into_iter()
        .filter(|pk| pk.len() == 64 && pk.bytes().all(|c| c.is_ascii_hexdigit()))
        .map(|pk| pk[..MUTED_PREFIX_LEN].to_ascii_lowercase())
        .filter(|prefix| seen.insert(prefix.clone()))
        .take(MUTED_MAX)
        .collect()
}

/// Length inside the request, where the body is a string: escaped twice.
fn escaped_len(json: &serde_json::Value) -> usize {
    serde_json::Value::String(json.to_string()).to_string().len()
}

fn muted_words(synced: Vec<String>, local: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut left = WORDS_BUDGET;
    newest_first(synced, local)
        .into_iter()
        .map(|w| w.trim().to_lowercase())
        .filter(|w| !w.is_empty() && w.len() <= MUTED_WORD_LEN && seen.insert(w.clone()))
        .filter(|w| match left.checked_sub(escaped_len(&w.as_str().into())) {
            Some(rest) => {
                left = rest;
                true
            }
            None => false,
        })
        .take(MUTED_WORDS_MAX)
        .collect()
}

/// Adds the mutes to `settings`. Over `budget` the oldest people go first, then the oldest words.
fn with_mutes(body: String, mut mutes: PushMutes, budget: usize) -> Result<String, NosnyaError> {
    let mut value: serde_json::Value = serde_json::from_str(&body).map_err(|_| invalid())?;
    if !value.get("settings").is_some_and(serde_json::Value::is_object) {
        return Ok(body);
    }
    loop {
        let settings = value["settings"].as_object_mut().ok_or_else(invalid)?;
        for (name, list) in [("muted_prefixes", &mutes.prefixes), ("muted_words", &mutes.words)] {
            if list.is_empty() {
                settings.remove(name);
            } else {
                settings.insert(name.into(), list.clone().into());
            }
        }
        if mutes.hide_stranger_links {
            settings.insert("hide_stranger_links".into(), true.into());
        }
        let escaped = escaped_len(&value);
        if escaped <= budget {
            return Ok(value.to_string());
        }
        if !mutes.prefixes.is_empty() {
            // Each escaped entry is `\"<16 hex>\",`.
            let over = (escaped - budget).div_ceil(MUTED_PREFIX_LEN + 5).min(mutes.prefixes.len());
            mutes.prefixes.truncate(mutes.prefixes.len() - over);
        } else if mutes.words.pop().is_none() {
            return Err(invalid());
        }
    }
}

impl Engine {
    /// Public, private (when readable) and device-only mutes, and the link setting, for the push server.
    fn push_mutes(&self) -> PushMutes {
        let local = self.local_mutes.lock().unwrap().clone();
        let tags = self.my_pubkey().map(|me| self.current_mute_list(&me).0).unwrap_or_default();
        let synced = |name: &str| tags.iter().filter(|t| t.first().is_some_and(|k| k == name)).filter_map(|t| t.get(1).cloned()).collect();
        PushMutes {
            prefixes: muted_prefixes(synced("p"), local.pubkeys),
            words: muted_words(synced("word"), local.words),
            hide_stranger_links: self.hide_stranger_links.load(std::sync::atomic::Ordering::Acquire),
        }
    }

    /// Changes whenever the mutes or the link setting sent with push settings change.
    pub(super) fn muted_revision_for_push(&self) -> String {
        use std::sync::atomic::Ordering::Acquire;
        let state = (self.mute_gen.load(Acquire), self.hide_stranger_links.load(Acquire));
        let mut cache = self.push_muted_cache.lock().unwrap();
        if let Some((_, revision)) = cache.as_ref().filter(|(s, _)| *s == state) {
            return revision.clone();
        }
        let mutes = self.push_mutes();
        let sent = serde_json::json!([mutes.prefixes, mutes.words, state.1]).to_string();
        let revision = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(sent));
        *cache = Some((state, revision.clone()));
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
        let login = self.mute_session();
        let body = with_mutes(body, self.push_mutes(), BODY_BUDGET)?;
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
            // The mutes above must belong to the account that signed.
            if self.my_pubkey() != account || self.mute_session() != login {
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

    fn people(prefixes: &[String]) -> PushMutes {
        PushMutes { prefixes: prefixes.to_vec(), ..Default::default() }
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
        let out = with_mutes(body.clone(), people(&prefixes), 5_000).unwrap();
        assert!(serde_json::to_string(&out).unwrap().len() <= 5_000);
        let change: Change = serde_json::from_str(&out).unwrap();
        let sent = change.settings.unwrap().muted_prefixes;
        assert!(sent.len() > 100 && sent.len() < 1000);
        assert_eq!(sent, prefixes[..sent.len()]);
        let all = with_mutes(body.clone(), people(&prefixes), BODY_BUDGET).unwrap();
        let change: Change = serde_json::from_str(&all).unwrap();
        assert_eq!(change.settings.unwrap().muted_prefixes.len(), 1000);
        let revoke = serde_json::json!({"seq": 2, "nonce": "n"}).to_string();
        assert_eq!(with_mutes(revoke.clone(), people(&prefixes), 10).unwrap(), revoke);
        let plain = with_mutes(body, PushMutes::default(), BODY_BUDGET).unwrap();
        assert!(["muted_prefixes", "muted_words", "hide_stranger_links"].iter().all(|k| !plain.contains(k)));
    }

    #[test]
    fn muted_words_merge_sources_and_leave_out_what_does_not_fit() {
        let own = |v: &[&str]| v.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        let long = "あ".repeat(MUTED_WORD_LEN / 3 + 1);
        assert_eq!(muted_words(own(&["old", " 懸賞 ", ""]), own(&["AirDrop", "OLD", &long])), ["懸賞", "old", "airdrop"]);
        let many = muted_words((0..1000).map(|n| format!("w{n}")).collect(), vec![]);
        assert_eq!(many.len(), MUTED_WORDS_MAX);
        assert_eq!(many[0], "w999");
        // quotes and backslashes grow when escaped, and still fit
        let heavy = muted_words((0..200).map(|n| format!("{n}{}", "\"\\".repeat(100))).collect(), vec![]);
        assert!(!heavy.is_empty() && heavy.len() < 200);
        assert!(heavy.iter().map(|w| escaped_len(&w.as_str().into())).sum::<usize>() <= WORDS_BUDGET);
    }

    #[test]
    fn a_full_registration_still_fits_one_control_event() {
        let id = |n: usize| format!("{n:064x}");
        let authors: std::collections::BTreeMap<_, _> = (0..128).map(|n| (id(n), 3)).collect();
        let channels: Vec<_> = (0..256).map(id).collect();
        let full = serde_json::json!({"seq": u64::MAX, "nonce": id(1), "settings": {"token": id(2), "session": id(3), "channels": channels, "authors": authors, "keywords": {}, "images": true, "language": "ja"}});
        let small = serde_json::json!({"seq": 1, "nonce": id(1), "settings": {"token": id(2), "session": id(3), "channels": [], "language": "ja"}});
        let mutes = PushMutes {
            prefixes: (0..MUTED_MAX).map(|n| key(n)[..16].to_owned()).collect(),
            words: muted_words((0..MUTED_WORDS_MAX).map(|n| format!("懸賞{n}")).collect(), vec![]),
            hide_stranger_links: true,
        };
        let (device, service, user) = (Keys::generate(), Keys::generate(), Keys::generate());
        for (body, everyone) in [(full, false), (small, true)] {
            let body = with_mutes(body.to_string(), mutes.clone(), BODY_BUDGET).unwrap();
            let sent = serde_json::from_str::<Change>(&body).unwrap().settings.unwrap();
            assert_eq!(sent.muted_prefixes.len() == MUTED_MAX, everyone);
            assert!(!sent.muted_words.is_empty() && sent.hide_stranger_links);
            let proof = EventBuilder::new(Kind::Custom(REQUEST), id(4)).finalize(&user).unwrap().as_json();
            let request = Request { body, proof: Some(proof), challenge: Some(id(5)) };
            let event = seal(&device, service.public_key(), REQUEST, &request).unwrap();
            assert!(crate::push_wire::open::<Request>(&service, &event, REQUEST).is_some());
        }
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
        assert_eq!(e.push_mutes().prefixes, [other[..16].to_owned()]);
        e.set_muted_local(other.clone(), false).unwrap();
        assert_eq!(e.push_muted_revision(), empty);
        let data = serde_json::json!([["p", other]]).to_string();
        let list = EventBuilder::new(Kind::MuteList, me.nip44_encrypt(&me.public_key(), &data).unwrap()).finalize(&me).unwrap();
        e.store.ingest_own_event(&list.as_json()).unwrap();
        e.mutes_changed();
        assert_eq!(e.push_muted_revision(), local);
        // words, synced and device-only, and the link setting
        let data = serde_json::json!([["p", other], ["word", "Synced"]]).to_string();
        let newer = Timestamp::from(list.created_at.as_secs() + 1);
        let list = EventBuilder::new(Kind::MuteList, me.nip44_encrypt(&me.public_key(), &data).unwrap()).custom_created_at(newer).finalize(&me).unwrap();
        e.store.ingest_own_event(&list.as_json()).unwrap();
        e.mutes_changed();
        assert_ne!(e.push_muted_revision(), local);
        e.set_muted_word_local("Device".into(), true).unwrap();
        assert_eq!(e.push_mutes().words, ["synced", "device"]);
        let on = e.push_muted_revision();
        e.set_hide_stranger_links(false);
        assert!(!e.push_mutes().hide_stranger_links);
        assert_ne!(e.push_muted_revision(), on);
        e.set_hide_stranger_links(true);
        assert_eq!(e.push_muted_revision(), on);
        // the next account does not get the synced words of this one
        e.set_mute_session(Some(Signer::Local(Keys::generate())));
        assert_eq!(e.push_mutes().words, ["device"]);
        assert_ne!(e.push_muted_revision(), on);
        let _ = std::fs::remove_dir_all(dir);
    }
}
