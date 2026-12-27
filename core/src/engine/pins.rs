//! Posts someone pinned to their profile (NIP-51 kind 10001). The list may hold
//! anything other apps put there: only `e` tags naming a kind 1 are shown, and
//! an edit leaves everything else as it was.
use super::badge_edit::{newer, sign_list};
use super::badges::*;
use super::*;
use crate::store::FeedNote;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) const KIND_PINS: u32 = 10001;
/// pins read, from the end of the list
const MAX_PINS: usize = 20;

const NOT_READ: &str = "今のピン留めをリレーで確かめられませんでした。変更は保存していません。もう一度試してください";
const CHANGED: &str = "保存している間に、別の端末でピン留めが変わりました。もう一度試してください";
const TOO_BIG: &str = "ピン留めの一覧が大きすぎて保存できません";

/// What the rows were made from.
type Key = (String, Vec<String>, [u64; 6], [bool; 2], Option<String>);

#[derive(Default)]
pub(super) struct PinState {
    /// people whose pins are being fetched
    running: Mutex<HashSet<String>>,
    /// person -> (list, when): everything in it was looked for
    looked: Mutex<HashMap<String, (String, u64)>>,
    cache: Mutex<HashMap<String, (Key, Vec<FeedRow>)>>,
    /// one save at a time
    saving: Mutex<()>,
}

#[derive(Clone, PartialEq, Debug)]
struct Pin {
    id: String,
    hint: Option<String>,
}

fn pin_id(t: &[String]) -> Option<String> {
    named(t, "e").filter(|id| is_hex64(id)).map(str::to_lowercase)
}

/// The pins, newest first (new ones are appended), each once.
fn pins(tags: &[Vec<String>]) -> Vec<Pin> {
    let mut seen = HashSet::new();
    tags.iter()
        .rev()
        .filter_map(|t| pin_id(t).map(|id| Pin { id, hint: t.get(2).cloned() }))
        .filter(|p| seen.insert(p.id.clone()))
        .take(MAX_PINS)
        .collect()
}

fn stored_list(store: &Store, pubkey: &str) -> Option<FeedNote> {
    store.feed(&serde_json::json!({"kinds": [KIND_PINS], "authors": [pubkey]}), 1, None).ok()?.into_iter().last()
}

/// Fetches the posts a list names that are not stored yet, and their deletions.
async fn complete(fetch: &Fetch, state: &PinState, list: &FeedNote) {
    let now = Timestamp::now().as_secs();
    if state.looked.lock().unwrap().get(&fetch.owner).is_some_and(|(id, at)| *id == list.id && now.abs_diff(*at) < RETRY) {
        return;
    }
    let pins = pins(&list.tags);
    if pins.is_empty() {
        return;
    }
    let ids: Vec<&str> = pins.iter().map(|p| p.id.as_str()).collect();
    let missing = || pins.iter().filter(|p| !fetch.store.has_note(&p.id)).collect::<Vec<_>>();
    let filters = |missing: &[&Pin]| {
        let mut f = vec![serde_json::json!({"kinds": [5], "#e": ids}).to_string()];
        if !missing.is_empty() {
            f.push(serde_json::json!({"ids": missing.iter().map(|p| &p.id).collect::<Vec<_>>()}).to_string());
        }
        f
    };
    let (_, _, answered) = fetch.pool.query_eose(&filters(&missing()), POOL_TIMEOUT).await;
    settle().await;
    let lacking = missing();
    if !lacking.is_empty() {
        let mut urls = fetch.person_relays();
        let mut skip = fetch.pool.urls();
        skip.extend(urls.iter().cloned());
        let hinted: Vec<Vec<String>> = lacking.iter().map(|p| p.hint.as_deref().and_then(stranger_relay).into_iter().collect()).collect();
        urls.extend(pick_relays(&hinted, &skip, OTHER_RELAYS));
        ask_all(urls, &filters(&lacking), &fetch.store).await;
    }
    if answered > 0 {
        let mut looked = state.looked.lock().unwrap();
        if looked.len() >= 500 {
            looked.clear();
        }
        looked.insert(fetch.owner.clone(), (list.id.clone(), now));
    }
}

async fn run(fetch: &Fetch, state: &PinState) {
    fetch.connected().await;
    let asked = AtomicBool::new(false);
    let lists = async {
        fetch.ask_lists(&[serde_json::json!({"kinds": [KIND_PINS], "authors": [fetch.owner]}).to_string()]).await;
        asked.store(true, Ordering::Release);
    };
    // the first list to arrive is worked on while slower relays still answer
    let first = async {
        loop {
            if let Some(l) = stored_list(&fetch.store, &fetch.owner) {
                complete(fetch, state, &l).await;
                return Some(l.id);
            }
            if asked.load(Ordering::Acquire) {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    };
    let (_, first) = tokio::join!(lists, first);
    if let Some(l) = stored_list(&fetch.store, &fetch.owner).filter(|l| Some(&l.id) != first.as_ref()) {
        complete(fetch, state, &l).await;
    }
}

/// Ends the "being fetched" state however the task ends.
struct Running(Arc<PinState>, Arc<AtomicBool>, String);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.running.lock().unwrap().remove(&self.2);
        self.1.store(true, Ordering::Release);
    }
}

#[uniffi::export]
impl Engine {
    /// A profile opened: asks for its pin list and the pinned posts not stored yet.
    pub fn open_pins(&self, pubkey: String) {
        let Ok(owner) = PublicKey::parse(&pubkey).map(|p| p.to_hex()) else { return };
        if !self.pins.running.lock().unwrap().insert(owner.clone()) {
            return;
        }
        let running = Running(self.pins.clone(), self.dirty.clone(), owner.clone());
        let fetch = Fetch { owner, store: self.store.clone(), pool: self.pool.clone(), state: self.badges.clone() };
        let state = self.pins.clone();
        self.rt.spawn(async move {
            let _running = running;
            run(&fetch, &state).await;
        });
    }

    /// The posts pinned to a profile, newest pin first, as rows of a feed. Those
    /// that are not here, deleted or muted are left out.
    pub fn pinned_posts(&self, pubkey: String) -> Vec<FeedRow> {
        let Ok(owner) = PublicKey::parse(&pubkey).map(|p| p.to_hex()) else { return vec![] };
        let Some(list) = stored_list(&self.store, &owner) else { return vec![] };
        // read before the data: something arriving meanwhile makes the next call look again
        let g = |a: &std::sync::atomic::AtomicU64| a.load(Ordering::Acquire);
        let reactions = self.feed_reactions.load(Ordering::Acquire);
        let gens = [g(&self.meta_gen), g(&self.del_gen), g(&self.card_gen), g(&self.mute_gen), g(&self.cat_gen), if reactions { g(&self.rx_gen) } else { 0 }];
        let notes: Vec<FeedNote> = pins(&list.tags).into_iter().filter_map(|p| self.store.note(&p.id)).filter(|n| n.kind == 1).collect();
        if notes.is_empty() {
            return vec![];
        }
        // a reply shows the start of the post it answers
        let known = |n: &FeedNote| parent_of(&n.tags).filter(|t| self.store.has_note(t));
        let shown = notes.iter().flat_map(|n| [Some(n.id.clone()), known(n)]).flatten().collect();
        let key: Key = (list.id, shown, gens, [reactions, self.hide_stranger_links.load(Ordering::Acquire)], self.my_pubkey());
        if let Some((k, v)) = self.pins.cache.lock().unwrap().get(&owner) {
            if *k == key {
                return v.clone();
            }
        }
        let rows = self.render_feed("pins", notes);
        let mut cache = self.pins.cache.lock().unwrap();
        if cache.len() >= 16 {
            cache.clear();
        }
        cache.insert(owner, (key, rows.clone()));
        rows
    }

    /// Whether this post is on our own pin list, as far as known here.
    pub fn is_pinned(&self, id: String) -> bool {
        let Some(list) = self.my_pubkey().and_then(|me| stored_list(&self.store, &me)) else { return false };
        list.tags.iter().any(|t| pin_id(t).as_deref() == Some(id.as_str()))
    }

    /// Whether we may pin this post: a kind 1 of our own, and a key that can sign.
    pub fn can_pin(&self, id: String) -> bool {
        let signs = self.keys.lock().unwrap().as_ref().is_some_and(|k| !matches!(k, Signer::ReadOnly(_)));
        signs && self.own_post(&id)
    }

    /// Pins our post to our profile, or takes it off (waits for the relays and a
    /// remote signer: call off the main thread). After an error nothing was
    /// published, and the same call can be made again.
    pub fn set_pinned(&self, id: String, pinned: bool) -> Result<(), NosnyaError> {
        let signer = self.keys.lock().unwrap().clone().ok_or_else(|| NosnyaError::Msg("鍵を設定してください".into()))?;
        if matches!(signer, Signer::ReadOnly(_)) {
            return Err(NosnyaError::Msg("閲覧専用のため投稿できません".into()));
        }
        let slow = matches!(signer, Signer::Remote(_));
        self.edit_pins(&signer.pubkey().to_hex(), &id, pinned, |b| self.sign_now(b, &signer), slow)
    }
}

impl Engine {
    fn own_post(&self, id: &str) -> bool {
        self.store.note(id).is_some_and(|n| n.kind == 1 && Some(&n.pubkey) == self.my_pubkey().as_ref() && !self.is_deleted(&n.id, &n.pubkey))
    }

    /// The newest list, only when the write relays could be read for certain.
    fn newest_pins(&self, me: &str) -> Result<Option<FeedNote>, NosnyaError> {
        let filter = serde_json::json!({"kinds": [KIND_PINS], "authors": [me], "limit": 1}).to_string();
        let read = self.read_own(me, &filter, 8).ok_or_else(|| NosnyaError::Msg(NOT_READ.into()))?;
        // the stored one counts too: a save of a moment ago may not be on the relays yet
        Ok(read.into_iter().filter(|n| n.kind == KIND_PINS).fold(stored_list(&self.store, me), |a, n| newer(a, Some(n))))
    }

    /// `sign` may wait for minutes (a remote signer).
    fn edit_pins(&self, me: &str, id: &str, pinned: bool, sign: impl Fn(EventBuilder) -> Result<Event, NosnyaError>, slow: bool) -> Result<(), NosnyaError> {
        let _one = self.pins.saving.lock().unwrap();
        if pinned && !self.own_post(id) {
            return Err(NosnyaError::Msg("この投稿はピン留めできません".into()));
        }
        let list = self.newest_pins(me)?;
        let (old, content, prev) = list.as_ref().map(|n| (n.tags.clone(), n.content.clone(), n.created_at)).unwrap_or_default();
        let is_it = |t: &Vec<String>| pin_id(t).as_deref() == Some(id);
        let mut tags = old.clone();
        if !pinned {
            tags.retain(|t| !is_it(t));
        } else if !old.iter().any(is_it) {
            let mut e = vec!["e".to_string(), id.to_string()];
            e.extend(self.store.seen_on(id).into_iter().find(|u| u.starts_with("wss://")));
            tags.push(e);
        }
        if tags == old {
            // changed so on another device: bring that list here
            if list.is_some_and(|l| !self.store.has_note(&l.id)) {
                self.open_pins(me.to_string());
            }
            return Ok(());
        }
        let (ev, json) = sign_list(me, KIND_PINS, &tags, &content, prev, &sign, TOO_BIG)?;
        if slow && self.newest_pins(me)?.map(|n| n.id) != list.map(|n| n.id) {
            return Err(NosnyaError::Msg(CHANGED.into()));
        }
        self.store.ingest_own_event(&json)?;
        self.pool.publish_signed(&ev, &json);
        self.badges_changed();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::badge_edit::tests::{world, World};
    use super::super::badges::tests::*;
    use super::super::profile_refresh::tests::{relay, until};
    use super::*;

    fn post(k: &Keys, text: &str) -> Event {
        EventBuilder::new(Kind::TextNote, text).custom_created_at(Timestamp::from(100)).finalize(k).unwrap()
    }

    fn e(ev: &Event) -> Vec<String> {
        t(&["e", &ev.id.to_hex()])
    }

    fn shown(e: &Engine, who: &Keys) -> Vec<String> {
        e.pinned_posts(hex_of(who)).into_iter().map(|r| r.content).collect()
    }

    /// Our own post, here and on the relay.
    fn mine(w: &World, text: &str) -> Event {
        let ev = post(&w.me, text);
        w.relay.lock().unwrap().push(ev.clone());
        put(&w.e, &[&ev]);
        ev
    }

    fn set(w: &World, ev: &Event, on: bool) -> Result<(), NosnyaError> {
        w.e.set_pinned(ev.id.to_hex(), on)
    }

    #[test]
    fn pins_are_read_from_the_end_once_each_and_capped() {
        let id = |i: usize| format!("{i:064x}");
        let mut tags: Vec<_> = (0..300).map(|i| t(&["e", &id(i)])).collect();
        tags.push(t(&["e", &id(5), "wss://hint.example"]));
        for other in [&["a", "30023:x:y"][..], &["wss://relay.example"], &["e"], &["e", "short"], &["e", &"zz".repeat(32)], &["p", &id(7)], &[]] {
            tags.push(t(other));
        }
        let p = pins(&tags);
        assert_eq!(p.len(), MAX_PINS);
        assert_eq!(p[0], Pin { id: id(5), hint: Some("wss://hint.example".into()) });
        assert_eq!((p[1].id.clone(), p[19].id.clone()), (id(299), id(281)));
        assert!(pins(&[]).is_empty());
    }

    #[test]
    fn only_posts_that_can_be_seen_are_shown() {
        let engine = engine("pins-shown");
        let (who, other, muted) = (Keys::generate(), Keys::generate(), Keys::generate());
        let (a, b, gone) = (post(&who, "a"), post(&other, "by someone else"), post(&who, "gone"));
        let (spam, word, lost) = (post(&muted, "muted person"), post(&other, "badword here"), post(&who, "not here"));
        let channel = event(&who, 42, &[], 100);
        let deletion = event(&who, 5, &[e(&gone)], 200);
        // a deletion by anyone else means nothing
        let forged = event(&other, 5, &[e(&a)], 200);
        put(&engine, &[&a, &b, &gone, &spam, &word, &channel, &deletion, &forged]);
        let all = [&a, &b, &gone, &spam, &word, &channel, &lost].map(e);
        put(&engine, &[&event(&who, KIND_PINS, &all, 100)]);
        engine.set_muted_local(hex_of(&muted), true).unwrap();
        engine.set_muted_word_local("badword".into(), true).unwrap();
        assert_eq!(shown(&engine, &who), ["by someone else", "a"]);
        assert_eq!(engine.pinned_posts(hex_of(&who))[0].pubkey, hex_of(&other));
        // the missing one arrives, then a newer list, then an empty one
        put(&engine, &[&lost]);
        assert_eq!(shown(&engine, &who), ["not here", "by someone else", "a"]);
        put(&engine, &[&event(&who, KIND_PINS, &[e(&a)], 200)]);
        assert_eq!(shown(&engine, &who), ["a"]);
        engine.set_muted_local(hex_of(&who), true).unwrap();
        assert!(shown(&engine, &who).is_empty());
        engine.set_muted_local(hex_of(&who), false).unwrap();
        put(&engine, &[&event(&who, KIND_PINS, &[], 300)]);
        assert!(shown(&engine, &who).is_empty());
    }

    #[test]
    fn opening_a_profile_fetches_the_list_and_its_posts() {
        let w = world("pins-open");
        let who = Keys::generate();
        let (a, hinted, gone) = (post(&who, "a"), post(&who, "hinted"), post(&who, "gone"));
        // this one only the hinted relay has
        let (url, _) = relay(&w.rt, Arc::new(Mutex::new(vec![hinted.clone()])));
        let mut far = e(&hinted);
        far.push(url);
        let list = event(&who, KIND_PINS, &[e(&a), far, e(&gone)], 100);
        w.relay.lock().unwrap().extend([a, gone.clone(), event(&who, 5, &[e(&gone)], 200), list]);
        let before = w.e.pool.urls();
        w.e.open_pins(hex_of(&who));
        until("pins", || w.e.pins.running.lock().unwrap().is_empty());
        until("shown", || shown(&w.e, &who) == ["hinted", "a"]);
        assert_eq!(w.e.pool.urls(), before);
    }

    #[test]
    fn an_edit_leaves_everything_else_as_it_was() {
        let w = world("pins-keep");
        let (a, b) = (mine(&w, "a"), mine(&w, "b"));
        let old = [t(&["a", "30023:x:y", "wss://r.example"]), e(&a), t(&["wss://odd.example"]), t(&["e", "broken"]), t(&["e", &"ab".repeat(32), "wss://h.example", "x"])];
        w.list(KIND_PINS, &old, "encrypted?iv=1", 100);
        // far in the future: the next one still has to be newer
        let ahead = Timestamp::now().as_secs() + 500;
        w.list(KIND_PINS, &old, "encrypted?iv=2", ahead);
        set(&w, &b, true).unwrap();
        assert!(w.e.is_pinned(b.id.to_hex()));
        assert_eq!(shown(&w.e, &w.me), ["b", "a"]);
        set(&w, &a, false).unwrap();
        assert_eq!(shown(&w.e, &w.me), ["b"]);
        let sent = w.sent();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].tags, [&old[..], &[e(&b)]].concat());
        assert_eq!(sent[1].tags, [&old[..1], &old[2..], &[e(&b)]].concat());
        assert!(sent.iter().all(|n| n.content == "encrypted?iv=2" && n.kind == KIND_PINS));
        assert_eq!([sent[0].created_at, sent[1].created_at], [ahead + 1, ahead + 2]);
        // already so: nothing is signed
        set(&w, &b, true).unwrap();
        set(&w, &a, false).unwrap();
        assert_eq!(w.sent().len(), 2);
    }

    #[test]
    fn two_in_a_row_are_both_kept() {
        // the relay never returns what we send, like one that is slow to store it
        let w = world("pins-two");
        let (a, b) = (mine(&w, "a"), mine(&w, "b"));
        std::thread::scope(|s| {
            s.spawn(|| set(&w, &a, true).unwrap());
            s.spawn(|| set(&w, &b, true).unwrap());
        });
        let sent = w.sent();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[1].tags.len(), 2);
        assert!(sent[1].created_at > sent[0].created_at);
        assert_eq!(shown(&w.e, &w.me).len(), 2);
    }

    #[test]
    fn an_old_copy_here_is_never_written_back() {
        let w = world("pins-stale");
        let (a, b, c) = (mine(&w, "a"), mine(&w, "b"), mine(&w, "c"));
        put(&w.e, &[&event(&w.me, KIND_PINS, &[e(&a)], 100)]);
        // written on another device
        w.list(KIND_PINS, &[e(&b)], "", 200);
        set(&w, &c, true).unwrap();
        assert_eq!(w.sent()[0].tags, [e(&b), e(&c)]);
    }

    #[test]
    fn nothing_is_published_when_the_list_cannot_be_read() {
        let w = world("pins-unread");
        let a = mine(&w, "a");
        put(&w.e, &[&event(&w.me, KIND_PINS, &[], 100)]);
        let up = w.e.pool.urls()[0].clone();
        // one of three write relays answers
        let relays = [t(&["r", &up]), t(&["r", "ws://127.0.0.1:1"]), t(&["r", "ws://127.0.0.1:2"])];
        put(&w.e, &[&event(&w.me, 10002, &relays, Timestamp::now().as_secs())]);
        assert_eq!(set(&w, &a, true).unwrap_err().to_string(), NOT_READ);
        assert!(!w.e.is_pinned(a.id.to_hex()));
        assert!(w.sent().iter().all(|n| n.kind != KIND_PINS));
    }

    #[test]
    fn a_signer_may_refuse_or_take_long() {
        let w = world("pins-signer");
        let (a, b) = (mine(&w, "a"), mine(&w, "b"));
        let (me, id) = (hex_of(&w.me), a.id.to_hex());
        assert!(w.e.edit_pins(&me, &id, true, |_| Err(NosnyaError::Msg("no".into())), true).is_err());
        assert!(!w.e.is_pinned(id.clone()));
        // changed on another device while the signer was asked
        let changed = w.e.edit_pins(&me, &id, true, |x| {
            w.list(KIND_PINS, &[e(&b)], "", 200);
            Ok(x.finalize(&w.me)?)
        }, true);
        assert_eq!(changed.unwrap_err().to_string(), CHANGED);
        assert!(w.sent().is_empty());
        w.e.edit_pins(&me, &id, true, |x| Ok(x.finalize(&w.me)?), true).unwrap();
        assert_eq!(w.sent()[0].tags, [e(&b), e(&a)]);
    }

    #[test]
    fn only_our_own_posts_can_be_pinned() {
        let w = world("pins-own");
        let (a, theirs, channel) = (mine(&w, "a"), post(&Keys::generate(), "theirs"), event(&w.me, 42, &[], 100));
        put(&w.e, &[&theirs, &channel]);
        assert!(w.e.can_pin(a.id.to_hex()));
        for ev in [&theirs, &channel] {
            assert!(!w.e.can_pin(ev.id.to_hex()));
            assert!(set(&w, ev, true).is_err());
        }
        *w.e.keys.lock().unwrap() = Some(Signer::ReadOnly(w.me.public_key()));
        assert!(!w.e.can_pin(a.id.to_hex()));
        assert!(set(&w, &a, true).is_err());
        assert!(w.sent().is_empty());
    }
}
