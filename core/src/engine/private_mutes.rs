//! Only the encrypted payload of a kind 10000 can contain mute entries on write.
use super::private_list::{self, Tags};
use super::*;
use crate::store::FeedNote;
use std::sync::atomic::Ordering;

const SYNC: &str = "ミュートリストの同期を確認できません。リレーへの接続を確認してください。";
const CRYPTO: &str = "ミュートリストを復号または暗号化できません。変更は送信していません。";
const SIGN: &str = "ミュートリストに署名できません。変更は送信していません。";
const CHANGED: &str = "アカウントまたはミュートリストが変わりました。再確認してください。";
const MIGRATE: &str = "設定のミュート画面で公開項目を非公開に移してから変更してください。";

fn err(message: &str) -> NosnyaError { NosnyaError::Msg(message.into()) }

#[derive(Default)]
pub(super) struct PrivateMutes {
    pub(super) session: std::sync::atomic::AtomicU64,
    editing: Mutex<()>,
    // Plaintext stays in memory only. Never reuse a decryption across logins.
    decoded: Mutex<Option<Decoded>>,
}
struct Decoded {
    session: u64,
    id: String,
    tags: Option<Tags>,
    /// the remote signer has not answered yet
    reading: bool,
}
/// How much of the synced list the tags of `read_mute_list` hold.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum MuteRead {
    /// No list is stored (it may not have arrived yet).
    Missing,
    /// The private part is with the signer; `mutes_changed` follows.
    Reading,
    /// The private part cannot be read in this login.
    Unreadable,
    Complete,
}

/// None when an entry has no value.
fn mute_tags(tags: Option<Tags>) -> Option<Tags> {
    tags.filter(|tags| !tags.iter().any(|t| matches!(t[0].as_str(), "word" | "p") && t.len() < 2))
}
fn has_entries(n: &FeedNote) -> bool {
    n.tags.iter().any(|t| t.first().map(String::as_str) != Some("client"))
}

impl Engine {
    pub(super) fn set_mute_session(&self, signer: Option<Signer>) {
        let mut keys = self.keys.lock().unwrap();
        if keys.as_ref().map(Signer::pubkey) != signer.as_ref().map(Signer::pubkey) {
            self.install_watches(Default::default(), &[]);
        }
        if let Some(s) = &signer {
            self.remember_account(&s.pubkey().to_hex());
        }
        let new = signer.clone();
        let old = std::mem::replace(&mut *keys, signer);
        self.private_mutes.session.fetch_add(1, Ordering::AcqRel);
        *self.private_mutes.decoded.lock().unwrap() = None;
        self.forget_private_bookmarks();
        self.mutes_changed();
        drop(keys);
        self.music_session_changed(old, new.as_ref());
    }

    fn latest_mutes(&self, me: &str) -> Result<Option<FeedNote>, NosnyaError> {
        let filter = serde_json::json!({"kinds": [10000], "authors": [me]});
        let mut notes = self.store.feed(&filter, 2, None).map_err(|_| err(SYNC))?;
        if notes.len() == 2 && notes[0].created_at == notes[1].created_at { return Err(err(CHANGED)); }
        Ok(notes.pop())
    }

    // Check the signed snapshots against the DB, including events still in the ingest queue.
    fn synced_mutes(&self, me: &str) -> Result<Option<FeedNote>, NosnyaError> {
        let events = self.rt.block_on(self.pool.mute_snapshot(me)).ok_or_else(|| err(SYNC))?;
        let mut heads = Vec::new();
        for raw in events {
            let (_, _, ev): (String, String, Event) = serde_json::from_str(&raw).map_err(|_| err(SYNC))?;
            if ev.kind != Kind::MuteList || ev.pubkey.to_hex() != me || ev.verify().is_err() { return Err(err(SYNC)); }
            heads.push((ev.created_at.as_secs(), ev.id.to_hex()));
        }
        for _ in 0..50 {
            let latest = self.latest_mutes(me)?;
            if heads.iter().all(|(at, id)| latest.as_ref().is_some_and(|n| n.created_at > *at || &n.id == id)) {
                return Ok(latest);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err(err(SYNC))
    }

    pub(super) fn public_revision(&self) -> Option<String> {
        self.latest_mutes(&self.my_pubkey()?).ok()?.filter(has_entries).map(|n| n.id)
    }

    // Never wait for a bunker from a view or on a runtime worker. The first read
    // starts one decryption per signed event, completion invalidates #86's views.
    pub(super) fn current_mute_list(&self, me: &str) -> (Tags, bool) {
        let (tags, read) = self.read_mute_list(me);
        (tags, matches!(read, MuteRead::Missing | MuteRead::Complete))
    }

    pub(super) fn read_mute_list(&self, me: &str) -> (Tags, MuteRead) {
        let Ok(Some(n)) = self.latest_mutes(me) else { return (vec![], MuteRead::Missing) };
        let mut tags = n.tags;
        if n.content.is_empty() { return (tags, MuteRead::Complete); }
        let signer = self.keys.lock().unwrap();
        let Some(signer) = signer.as_ref().filter(|s| s.pubkey().to_hex() == me) else { return (vec![], MuteRead::Unreadable) };
        let session = self.private_mutes.session.load(Ordering::Acquire);
        let mut cached = self.private_mutes.decoded.lock().unwrap();
        if cached.as_ref().is_none_or(|d| d.session != session || d.id != n.id) {
            let plain = match signer {
                Signer::Local(keys) => mute_tags(private_list::decrypt_local(keys, &n.content)),
                Signer::ReadOnly(_) => None,
                Signer::Remote(remote) => {
                    let weak = self.weak_self();
                    let remote = remote.clone();
                    let id = n.id.clone();
                    self.rt.spawn(async move {
                        let result = mute_tags(private_list::decrypt_remote(&remote, n.content).await);
                        if let Some(e) = weak.upgrade() {
                            let mut cache = e.private_mutes.decoded.lock().unwrap();
                            if let Some(d) = cache.as_mut().filter(|d| d.session == session && d.id == id) {
                                d.tags = result;
                                d.reading = false;
                                e.mutes_changed();
                            }
                        }
                    });
                    None
                }
            };
            *cached = Some(Decoded { session, id: n.id, tags: plain, reading: matches!(signer, Signer::Remote(_)) });
        }
        match cached.as_ref() {
            Some(Decoded { tags: Some(private), .. }) => {
                tags.extend(private.iter().cloned());
                (tags, MuteRead::Complete)
            }
            Some(Decoded { reading: true, .. }) => (tags, MuteRead::Reading),
            _ => (tags, MuteRead::Unreadable),
        }
    }

    pub(super) fn edit_mute_list(&self, session: u64, migration: Option<String>, edit: impl FnOnce(&mut Tags)) -> Result<Vec<String>, NosnyaError> {
        let _guard = self.private_mutes.editing.try_lock().map_err(|_| err(CHANGED))?;
        let signer = self.keys.lock().unwrap().clone().ok_or_else(|| err(SIGN))?;
        let unchanged = || self.private_mutes.session.load(Ordering::Acquire) == session;
        if !unchanged() { return Err(err(CHANGED)); }
        if matches!(signer, Signer::ReadOnly(_)) { return Err(err(SIGN)); }
        let me = signer.pubkey().to_hex();
        let snapshot = self.synced_mutes(&me)?;
        if let Some(id) = migration {
            if !snapshot.as_ref().is_some_and(|n| n.id == id && has_entries(n)) { return Err(err(CHANGED)); }
        } else if snapshot.as_ref().is_some_and(has_entries) { return Err(err(MIGRATE)); }
        let mut tags = Vec::new();
        let mut at = Timestamp::now().as_secs();
        if let Some(n) = &snapshot {
            at = at.max(n.created_at.checked_add(1).ok_or_else(|| err(CHANGED))?);
            if !n.content.is_empty() {
                let read = match &signer {
                    Signer::Local(k) => private_list::decrypt_local(k, &n.content),
                    Signer::Remote(r) => self.rt.block_on(private_list::decrypt_remote(r, n.content.clone())),
                    Signer::ReadOnly(_) => return Err(err(SIGN)),
                };
                tags = mute_tags(read).ok_or_else(|| err(CRYPTO))?;
            }
            // Includes unsupported tag types: move them intact only with consent.
            tags.extend(n.tags.iter().filter(|t| t.first().map(String::as_str) != Some("client")).cloned());
        }
        edit(&mut tags);
        let plain = serde_json::to_string(&tags).map_err(|_| err(CRYPTO))?;
        let ciphertext = self.rt.block_on(private_list::encrypt(&signer, &plain)).ok_or_else(|| err(CRYPTO))?;
        let builder = EventBuilder::new(Kind::MuteList, ciphertext).custom_created_at(Timestamp::from(at));
        let event = match &signer {
            Signer::Local(k) => builder.finalize(k).map_err(|_| err(SIGN))?,
            Signer::Remote(r) => {
                let unsigned = builder.finalize_unsigned(r.user_pubkey());
                let expected = unsigned.compute_id();
                let ev = self.rt.block_on(r.sign(unsigned)).map_err(|_| err(SIGN))?;
                if ev.id != expected { return Err(err(SIGN)); }
                ev
            }
            Signer::ReadOnly(_) => return Err(err(SIGN)),
        };
        if !event.tags.is_empty() || event.as_json().len() > 127_000 { return Err(err(CRYPTO)); }
        // Signing may take minutes. Recheck the relay snapshot before publishing.
        if !unchanged() || self.synced_mutes(&me)? != snapshot { return Err(err(CHANGED)); }
        let _keys = self.keys.lock().unwrap();
        if !unchanged() || self.latest_mutes(&me)? != snapshot { return Err(err(CHANGED)); }
        let json = event.as_json();
        self.store.ingest_own_event(&json).map_err(|_| err(SYNC))?;
        let id = event.id.to_hex();
        if self.latest_mutes(&me)?.is_none_or(|n| n.id != id) { return Err(err(CHANGED)); }
        *self.private_mutes.decoded.lock().unwrap() = Some(Decoded { session, id, tags: Some(tags), reading: false });
        let sent = self.pool.publish(&json);
        self.mutes_changed();
        Ok(sent)
    }
}
