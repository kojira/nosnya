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
        // whole keys, or prefixes kept from the last registration
        .filter(|pk| matches!(pk.len(), 64 | MUTED_PREFIX_LEN) && pk.bytes().all(|c| c.is_ascii_hexdigit()))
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

/// The synced mutes of the last accepted registration, for when the list cannot be read.
/// Stored encrypted to the installation key, which is in the Keychain.
#[derive(Clone, Default, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
struct SyncedMutes {
    account: String,
    /// Prefixes and words, oldest first like the list itself.
    prefixes: Vec<String>,
    words: Vec<String>,
}

/// One registration, unchanged across its retries: the server refuses another digest for the same `seq`.
#[derive(Clone)]
pub(super) struct Prepared {
    request: String,
    account: Option<String>,
    body: String,
    /// Only when the list was readable.
    synced: Option<SyncedMutes>,
    proof: Option<Event>,
}

/// The server takes a proof for 60 seconds; leave time to deliver it.
const PROOF_SECS: u64 = 50;

struct Sealed {
    event: Event,
    revision: String,
    device: Keys,
    service: PublicKey,
}

impl Engine {
    fn synced_mutes_path(&self) -> std::path::PathBuf {
        std::path::Path::new(&self.local_mutes_path).with_file_name("push_synced_mutes")
    }

    fn load_synced_mutes(&self, device: &Keys, account: &str) -> Option<SyncedMutes> {
        let data = std::fs::read_to_string(self.synced_mutes_path()).ok()?;
        let plain = device.nip44_decrypt(&device.public_key(), &data).ok()?;
        serde_json::from_str(&plain).ok().filter(|m: &SyncedMutes| m.account == account)
    }

    fn save_synced_mutes(&self, device: &Keys, mutes: &SyncedMutes) {
        let path = self.synced_mutes_path();
        let data = serde_json::to_string(mutes).ok().and_then(|s| device.nip44_encrypt(&device.public_key(), &s).ok());
        let next = path.with_extension("new");
        if data.is_none_or(|d| std::fs::write(&next, d).and_then(|_| std::fs::rename(&next, &path)).is_err()) {
            // An older copy would bring back mutes that were removed.
            let _ = std::fs::remove_file(path);
        }
    }

    /// Public, private and device-only mutes, and the link setting, for the push server.
    /// While the private ones cannot be read, those of the last registration stand in for the synced list.
    /// Also the synced part when it was read, and whether it is still being read with nothing to stand in.
    fn push_mutes(&self, device: &Keys) -> (PushMutes, Option<SyncedMutes>, bool) {
        use super::private_mutes::MuteRead;
        let local = self.local_mutes.lock().unwrap().clone();
        let me = self.my_pubkey();
        let (tags, read) = me.as_ref().map_or((vec![], MuteRead::Missing), |me| self.read_mute_list(me));
        let kept = me.as_ref().filter(|_| read != MuteRead::Complete).and_then(|me| self.load_synced_mutes(device, me));
        let waiting = read == MuteRead::Reading && kept.is_none();
        let readable = kept.is_none() && matches!(read, MuteRead::Complete | MuteRead::Missing);
        let synced = kept.unwrap_or_else(|| {
            let own = |name: &str| tags.iter().filter(|t| t.first().is_some_and(|k| k == name)).filter_map(|t| t.get(1).cloned()).collect();
            let oldest_first = |mut v: Vec<String>| {
                v.reverse();
                v
            };
            SyncedMutes {
                account: me.unwrap_or_default(),
                prefixes: oldest_first(muted_prefixes(own("p"), vec![])),
                words: oldest_first(muted_words(own("word"), vec![])),
            }
        });
        let mutes = PushMutes {
            prefixes: muted_prefixes(synced.prefixes.clone(), local.pubkeys),
            words: muted_words(synced.words.clone(), local.words),
            hide_stranger_links: self.hide_stranger_links.load(std::sync::atomic::Ordering::Acquire),
        };
        (mutes, readable.then_some(synced), waiting)
    }

    pub(super) fn mute_state_for_push(&self, secret: &str) -> PushMuteState {
        use std::sync::atomic::Ordering::Acquire;
        let state = (self.mute_gen.load(Acquire), self.hide_stranger_links.load(Acquire));
        let mut cache = self.push_muted_cache.lock().unwrap();
        if let Some((_, known)) = cache.as_ref().filter(|(s, _)| *s == state) {
            return known.clone();
        }
        let Ok(device) = Keys::parse(secret) else { return PushMuteState { revision: String::new(), reading: false } };
        let (mutes, _, reading) = self.push_mutes(&device);
        let sent = serde_json::json!([mutes.prefixes, mutes.words, mutes.hide_stranger_links]).to_string();
        let now = PushMuteState { revision: hex::encode(<sha2::Sha256 as sha2::Digest>::digest(sent)), reading };
        *cache = Some((state, now.clone()));
        now
    }

    /// The account's signature over `revision`. `None`: the signer refused or did not answer.
    fn push_proof(&self, revision: &str, account: &Option<String>) -> Result<Option<Event>, NosnyaError> {
        let signer = self.keys.lock().unwrap().clone().ok_or_else(invalid)?;
        if Some(signer.pubkey().to_hex()) != *account {
            return Err(invalid());
        }
        let builder = EventBuilder::new(Kind::Custom(REQUEST), revision);
        Ok(match signer {
            Signer::ReadOnly(_) => return Err(invalid()),
            Signer::Local(k) => Some(builder.finalize(&k)?),
            Signer::Remote(r) => {
                let unsigned = builder.finalize_unsigned(r.user_pubkey());
                let expected = unsigned.compute_id();
                self.rt.block_on(r.sign(unsigned)).ok().filter(|ev| ev.id == expected && ev.verify().is_ok())
            }
        })
    }

    /// `None`: the account did not sign.
    fn seal_installation(
        &self,
        service: &str,
        secret: &str,
        request: String,
        challenge: Option<String>,
        account: Option<String>,
    ) -> Result<Option<Sealed>, NosnyaError> {
        let service = PublicKey::from_hex(service).map_err(|_| invalid())?;
        let device = Keys::parse(secret).map_err(|_| invalid())?;
        let change: Change = serde_json::from_str(&request).map_err(|_| invalid())?;
        let (body, proof) = if change.settings.is_some() {
            let login = self.mute_session();
            let retry = self.push_prepared.lock().unwrap().clone().filter(|p| p.request == request && p.account == account);
            let mut now = match retry {
                Some(p) => p,
                None => {
                    let (mutes, synced, _) = self.push_mutes(&device);
                    let body = with_mutes(request.clone(), mutes, BODY_BUDGET)?;
                    Prepared { request, account: account.clone(), body, synced, proof: None }
                }
            };
            let age = |ev: &Event| ev.created_at.as_secs().abs_diff(Timestamp::now().as_secs());
            if now.proof.as_ref().is_none_or(|ev| age(ev) > PROOF_SECS) {
                now.proof = self.push_proof(&digest(service, device.public_key(), &now.body), &account)?;
            }
            // The mutes above must belong to the account that signed.
            if self.my_pubkey() != account || self.mute_session() != login {
                return Err(invalid());
            }
            let Some(proof) = now.proof.as_ref().map(|ev| ev.as_json()) else { return Ok(None) };
            let body = now.body.clone();
            *self.push_prepared.lock().unwrap() = Some(now);
            (body, Some(proof))
        } else {
            if change.read.is_none() && change.inbox.is_none() {
                // Revoked: nothing of the account stays behind.
                *self.push_prepared.lock().unwrap() = None;
                let _ = std::fs::remove_file(self.synced_mutes_path());
                *self.push_muted_cache.lock().unwrap() = None;
            }
            (request, None)
        };
        let revision = digest(service, device.public_key(), &body);
        let event = seal(&device, service, REQUEST, &Request { body, proof, challenge }).ok_or_else(invalid)?;
        Ok(Some(Sealed { event, revision, device, service }))
    }

    /// The server accepted the prepared registration.
    fn installation_accepted(&self, device: &Keys, request: &str) {
        let mut prepared = self.push_prepared.lock().unwrap();
        if let Some(done) = prepared.take_if(|p| p.request == request) {
            if let Some(synced) = done.synced {
                self.save_synced_mutes(device, &synced);
            }
        }
    }

    pub(super) fn sync_installation(
        &self,
        service: &str,
        secret: &str,
        body: String,
        challenge: Option<String>,
        account: Option<String>,
    ) -> Result<String, NosnyaError> {
        let Some(Sealed { event, revision, device, service }) = self.seal_installation(service, secret, body.clone(), challenge, account)? else {
            return Ok("unsigned".into());
        };
        let status = self.rt.block_on(async {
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
                    return Ok(status);
                }
            }
            Err(invalid())
        })?;
        if status == "ok" {
            self.installation_accepted(&device, &body);
        }
        Ok(format!("{status}:{revision}"))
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
        let (me, device) = (Keys::generate(), Keys::generate());
        let phone = device.secret_key().to_secret_hex();
        let other = Keys::generate().public_key().to_hex();
        let dir = std::env::temp_dir().join(format!("nosnya-push-mute-{}", me.public_key()));
        let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
        e.set_fallback_relays(vec!["ws://localhost:1/".into()]);
        *e.keys.lock().unwrap() = Some(Signer::Local(me.clone()));
        let empty = e.push_mute_state(phone.clone()).revision;
        e.set_muted_local(other.clone(), true).unwrap();
        let local = e.push_mute_state(phone.clone()).revision;
        assert_ne!(empty, local);
        assert_eq!(e.push_mutes(&device).0.prefixes, [other[..16].to_owned()]);
        e.set_muted_local(other.clone(), false).unwrap();
        assert_eq!(e.push_mute_state(phone.clone()).revision, empty);
        let data = serde_json::json!([["p", other]]).to_string();
        let list = EventBuilder::new(Kind::MuteList, me.nip44_encrypt(&me.public_key(), &data).unwrap()).finalize(&me).unwrap();
        e.store.ingest_own_event(&list.as_json()).unwrap();
        e.mutes_changed();
        assert_eq!(e.push_mute_state(phone.clone()).revision, local);
        // words, synced and device-only, and the link setting
        let data = serde_json::json!([["p", other], ["word", "Synced"]]).to_string();
        let newer = Timestamp::from(list.created_at.as_secs() + 1);
        let list = EventBuilder::new(Kind::MuteList, me.nip44_encrypt(&me.public_key(), &data).unwrap()).custom_created_at(newer).finalize(&me).unwrap();
        e.store.ingest_own_event(&list.as_json()).unwrap();
        e.mutes_changed();
        assert_ne!(e.push_mute_state(phone.clone()).revision, local);
        e.set_muted_word_local("Device".into(), true).unwrap();
        assert_eq!(e.push_mutes(&device).0.words, ["synced", "device"]);
        let on = e.push_mute_state(phone.clone()).revision;
        e.set_hide_stranger_links(false);
        assert!(!e.push_mutes(&device).0.hide_stranger_links);
        assert_ne!(e.push_mute_state(phone.clone()).revision, on);
        e.set_hide_stranger_links(true);
        assert_eq!(e.push_mute_state(phone.clone()).revision, on);
        // the next account does not get the synced words of this one
        e.set_mute_session(Some(Signer::Local(Keys::generate())));
        assert_eq!(e.push_mutes(&device).0.words, ["device"]);
        assert_ne!(e.push_mute_state(phone.clone()).revision, on);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn engine(name: &str) -> (Arc<Engine>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("nosnya-push-{name}-{}", Keys::generate().public_key()));
        let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
        e.set_fallback_relays(vec!["ws://localhost:1/".into()]);
        (e, dir)
    }

    fn mute_list(me: &Keys, at: u64, word: &str) -> String {
        let data = serde_json::json!([["word", word]]).to_string();
        let sealed = me.nip44_encrypt(&me.public_key(), &data).unwrap();
        EventBuilder::new(Kind::MuteList, sealed).custom_created_at(Timestamp::from(at)).finalize(me).unwrap().as_json()
    }

    /// A signer that never answers: its relay is a closed port.
    fn silent_signer(e: &Engine, user: &Keys) -> Signer {
        let session = crate::nip46::Session {
            client_secret: Keys::generate().secret_key().to_secret_hex(),
            signer_pubkey: user.public_key().to_hex(),
            user_pubkey: user.public_key().to_hex(),
            relays: vec!["ws://127.0.0.1:1/".into()],
        };
        Signer::Remote(Arc::new(crate::nip46::restore(e.rt.handle(), &session).unwrap()))
    }

    fn registration(seq: u64) -> String {
        serde_json::json!({"seq": seq, "nonce": "n", "settings": {"token": "t", "channels": [], "language": "ja"}}).to_string()
    }

    fn sealed(e: &Engine, phone: &Keys, service: &Keys, me: &Keys, body: &str, challenge: Option<&str>) -> Request {
        let account = Some(me.public_key().to_hex());
        let out = e.seal_installation(&service.public_key().to_hex(), &phone.secret_key().to_secret_hex(), body.into(), challenge.map(Into::into), account);
        crate::push_wire::open(service, &out.unwrap().unwrap().event, REQUEST).unwrap()
    }

    fn words(r: &Request) -> Vec<String> {
        serde_json::from_str::<Change>(&r.body).unwrap().settings.unwrap().muted_words
    }

    #[test]
    fn a_retry_keeps_the_body_and_the_signature() {
        let (me, phone, service) = (Keys::generate(), Keys::generate(), Keys::generate());
        let (e, dir) = engine("retry");
        e.set_mute_session(Some(Signer::Local(me.clone())));
        let first = sealed(&e, &phone, &service, &me, &registration(1), None);
        // the mutes change between the request and the answer to the challenge
        e.set_muted_word_local("late".into(), true).unwrap();
        let answer = sealed(&e, &phone, &service, &me, &registration(1), Some("code"));
        assert_eq!((&first.body, &first.proof), (&answer.body, &answer.proof));
        assert_eq!(answer.challenge.as_deref(), Some("code"));
        // too old for the server: signed again, the body stays
        let old = EventBuilder::new(Kind::Custom(REQUEST), "x").custom_created_at(Timestamp::from(Timestamp::now().as_secs() - PROOF_SECS - 5)).finalize(&me).unwrap();
        e.push_prepared.lock().unwrap().as_mut().unwrap().proof = Some(old.clone());
        let again = sealed(&e, &phone, &service, &me, &registration(1), None);
        assert_eq!(again.body, first.body);
        assert_ne!(again.proof, Some(old.as_json()));
        assert_eq!(words(&sealed(&e, &phone, &service, &me, &registration(2), None)), ["late"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn unread_mutes_do_not_replace_the_registered_ones() {
        let (me, phone, service) = (Keys::generate(), Keys::generate(), Keys::generate());
        let secret = phone.secret_key().to_secret_hex();
        let (e, dir) = engine("unread");
        e.store.ingest_own_event(&mute_list(&me, 1_700_000_000, "secretword")).unwrap();
        // nothing registered yet: wait for the signer
        e.set_mute_session(Some(silent_signer(&e, &me)));
        assert!(e.push_mute_state(secret.clone()).reading);
        // registered while readable
        e.set_mute_session(Some(Signer::Local(me.clone())));
        let known = e.push_mute_state(secret.clone());
        assert!(!known.reading);
        assert_eq!(words(&sealed(&e, &phone, &service, &me, &registration(1), None)), ["secretword"]);
        assert!(e.load_synced_mutes(&phone, &me.public_key().to_hex()).is_none(), "not before the server accepts it");
        e.installation_accepted(&phone, &registration(1));
        let file = std::fs::read_to_string(e.synced_mutes_path()).unwrap();
        assert!(!file.contains("secretword"));
        // the next launch, the signer silent: no change is seen and the words stay
        e.set_mute_session(Some(silent_signer(&e, &me)));
        assert_eq!(e.push_mute_state(secret.clone()), known);
        assert_eq!(e.push_mutes(&phone).0.words, ["secretword"]);
        // a newer list counts once it is read
        e.store.ingest_own_event(&mute_list(&me, 1_700_000_001, "newword")).unwrap();
        e.mutes_changed();
        assert_eq!(e.push_mute_state(secret.clone()), known);
        e.set_mute_session(Some(Signer::Local(me.clone())));
        assert_ne!(e.push_mute_state(secret.clone()), known);
        assert_eq!(e.push_mutes(&phone).0.words, ["newword"]);
        // another account does not get them, and revoking removes them
        let other = Keys::generate();
        e.set_mute_session(Some(Signer::Local(other)));
        assert!(e.push_mutes(&phone).0.words.is_empty());
        let revoke = serde_json::json!({"seq": 9, "nonce": "n"}).to_string();
        e.seal_installation(&service.public_key().to_hex(), &secret, revoke, None, None).unwrap().unwrap();
        assert!(!e.synced_mutes_path().exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
