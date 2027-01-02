//! Our public bookmarks (NIP-51 kind 10003). The list belongs to every app its owner
//! uses: an edit puts one change onto the newest version the write relays have, leaves
//! everything else as it was, and is refused when that version could not be read for
//! certain. Private bookmarks (`content`) are neither read nor changed.
use super::badge_edit::{newer, sign_list};
use super::badges::*;
use super::*;
use crate::store::FeedNote;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) const KIND_BOOKMARKS: u32 = 10003;
/// relays outside the pool asked for posts that are not here, per opening
const SEARCH_RELAYS: usize = 16;
/// posts looked for with one question
const SEARCH_AT_ONCE: usize = 100;
/// how long a relay may take to say that it has the list
const ACCEPT_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 12 });

const NOT_READ: &str = "今のブックマークをリレーで確かめられませんでした。変更は保存していません。もう一度試してください";
const CHANGED: &str = "保存している間に、別の端末でブックマークが変わりました。もう一度試してください";
const TOO_BIG: &str = "ブックマークの一覧が大きすぎて保存できません";
const SWITCHED: &str = "アカウントが変わったため、ブックマークを保存していません";
const NOT_ACCEPTED: &str = "ブックマークを受け取ったリレーを確認できませんでした。もう一度試してください";
const NOT_POSSIBLE: &str = "この投稿はブックマークできません";

#[derive(uniffi::Enum, Clone, Copy, PartialEq, Debug)]
pub enum BookmarkState {
    /// `row` is set
    Post,
    /// `address` is set
    Address,
    /// still being looked for
    Searching,
    Missing,
    Deleted,
    /// muted: nothing about it may be shown
    Hidden,
    /// nothing this app can draw: `label` tells what it is
    Other,
}

#[derive(uniffi::Record, Clone, PartialEq)]
pub struct Bookmark {
    /// names this entry in `begin_remove_bookmark`; stable
    pub key: String,
    pub state: BookmarkState,
    pub row: Option<FeedRow>,
    pub address: Option<AddrEvent>,
    /// of `Other`: "kind 1234", a hashtag or a link
    pub label: String,
}

#[derive(uniffi::Record, Clone, PartialEq)]
pub struct Bookmarks {
    /// newest bookmark first, as many as were asked for
    pub items: Vec<Bookmark>,
    /// there are more than that
    pub more: bool,
    /// another app keeps private bookmarks in the same list
    pub has_private: bool,
    pub loading: bool,
}

/// What a tag of the list names.
#[derive(Clone, PartialEq, Debug)]
enum Target {
    Event { id: String, author: Option<String> },
    Address { kind: u32, pubkey: String, identifier: String },
    /// a hashtag or link, as older versions of NIP-51 allowed
    Other(String),
}

#[derive(Clone, PartialEq, Debug)]
struct Entry {
    target: Target,
    hint: Option<String>,
}

impl Entry {
    fn key(&self) -> String {
        match &self.target {
            Target::Event { id, .. } => format!("e:{id}"),
            Target::Address { kind, pubkey, identifier } => format!("a:{kind}:{pubkey}:{identifier}"),
            Target::Other(label) => format!("o:{label}"),
        }
    }

    fn author(&self) -> Option<&str> {
        match &self.target {
            Target::Event { author, .. } => author.as_deref(),
            Target::Address { pubkey, .. } => Some(pubkey),
            Target::Other(_) => None,
        }
    }

    fn stored(&self, store: &Store) -> Option<FeedNote> {
        match &self.target {
            Target::Event { id, .. } => store.note(id),
            Target::Address { kind, pubkey, identifier } => store.feed(&address_of(*kind, pubkey, identifier), 1, None).ok()?.into_iter().last(),
            Target::Other(_) => None,
        }
    }
}

fn address_of(kind: u32, pubkey: &str, identifier: &str) -> serde_json::Value {
    if kind >= 30_000 {
        hidden::address_filter(kind, pubkey, identifier)
    } else {
        serde_json::json!({"kinds": [kind], "authors": [pubkey]})
    }
}

fn is_replaceable(kind: u32) -> bool {
    matches!(kind, 0 | 3 | 10_000..=19_999 | 30_000..=39_999)
}

/// None: not a bookmark (or a broken one), which is kept but not shown.
fn entry(t: &[String]) -> Option<Entry> {
    let value = t.get(1)?;
    let target = match t[0].as_str() {
        "e" if is_hex64(value) => Target::Event { id: value.to_lowercase(), author: t.get(3).filter(|p| is_hex64(p)).map(|p| p.to_lowercase()) },
        "a" => {
            let mut parts = value.splitn(3, ':');
            let (kind, pubkey) = (parts.next()?.parse().ok()?, parts.next().filter(|p| is_hex64(p))?.to_lowercase());
            Target::Address { kind, pubkey, identifier: parts.next().unwrap_or_default().to_string() }
        }
        "t" if !value.trim().is_empty() => Target::Other(format!("#{value}")),
        "r" if !value.trim().is_empty() => Target::Other(value.clone()),
        _ => return None,
    };
    Some(Entry { target, hint: t.get(2).filter(|_| matches!(t[0].as_str(), "e" | "a")).cloned() })
}

/// The bookmarks, newest first (new ones are appended), each once.
fn entries(tags: &[Vec<String>]) -> Vec<Entry> {
    let mut seen = HashSet::new();
    tags.iter().rev().filter_map(|t| entry(t)).filter(|e| seen.insert(e.key())).collect()
}

fn stored_list(store: &Store, pubkey: &str) -> Option<FeedNote> {
    store.feed(&serde_json::json!({"kinds": [KIND_BOOKMARKS], "authors": [pubkey]}), 1, None).ok()?.into_iter().last()
}

/// One tap, waiting for its turn.
#[derive(Clone)]
struct Edit {
    ticket: u64,
    /// the login it was made in
    session: u64,
    signer: Signer,
    /// what it names; any of them counts as the bookmark
    keys: Vec<String>,
    /// the tag to append, or None to take it off
    add: Option<Vec<String>>,
}

#[derive(Default)]
pub(super) struct BookmarkWork {
    next: AtomicU64,
    /// in the order of the taps; one stays here until it is done
    queue: Mutex<Vec<Edit>>,
    done: Mutex<HashMap<u64, Result<(), String>>>,
    /// one save at a time in each login: a signer that does not answer holds up only its own
    lanes: Mutex<HashMap<u64, Arc<Mutex<()>>>>,
    /// changes when the rows may
    generation: AtomicU64,
    running: Mutex<HashSet<String>>,
    /// how far down the list posts are looked for
    wanted: AtomicU64,
    /// entry -> when it was last looked for
    looked: Mutex<HashMap<String, u64>>,
    #[allow(clippy::type_complexity)]
    cache: Mutex<Option<((String, u32), Bookmarks)>>,
}

/// Ends the "being fetched" state however the task ends.
struct Running(Arc<BookmarkWork>, Arc<std::sync::atomic::AtomicBool>, String);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.running.lock().unwrap().remove(&self.2);
        self.0.generation.fetch_add(1, Ordering::AcqRel);
        self.1.store(true, Ordering::Release);
    }
}

/// Looks for the entries that are not here, and for deletions of all of them.
async fn search(fetch: &Fetch, work: &BookmarkWork, wanted: &[Entry]) {
    let now = Timestamp::now().as_secs();
    let due: Vec<&Entry> = {
        let looked = work.looked.lock().unwrap();
        wanted.iter().filter(|e| !matches!(e.target, Target::Other(_)) && looked.get(&e.key()).is_none_or(|at| now.abs_diff(*at) >= RETRY)).collect()
    };
    for due in due.chunks(SEARCH_AT_ONCE) {
        let filters = |entries: &[&Entry]| {
            let ids: Vec<&str> = entries.iter().filter_map(|e| if let Target::Event { id, .. } = &e.target { Some(id.as_str()) } else { None }).collect();
            let mut f: Vec<String> = vec![];
            if !ids.is_empty() {
                f.push(serde_json::json!({"ids": ids}).to_string());
            }
            f.extend(entries.iter().filter_map(|e| match &e.target {
                Target::Address { kind, pubkey, identifier } => Some(address_of(*kind, pubkey, identifier).to_string()),
                _ => None,
            }));
            f
        };
        let (mut events, mut addresses) = (vec![], vec![]);
        for e in due {
            match &e.target {
                Target::Event { id, .. } => events.push(id.as_str()),
                Target::Address { kind, pubkey, identifier } => addresses.push(format!("{kind}:{pubkey}:{identifier}")),
                Target::Other(_) => {}
            }
        }
        let mut deletions = vec![];
        if !events.is_empty() {
            deletions.push(serde_json::json!({"kinds": [5], "#e": events}).to_string());
        }
        if !addresses.is_empty() {
            deletions.push(serde_json::json!({"kinds": [5], "#a": addresses}).to_string());
        }
        let lacking = || due.iter().copied().filter(|e| e.stored(&fetch.store).is_none()).collect::<Vec<_>>();
        // an address may have a newer version, so it is asked for even when it is here
        let ask: Vec<&Entry> = due.iter().copied().filter(|e| matches!(e.target, Target::Address { .. }) || e.stored(&fetch.store).is_none()).collect();
        let (_, _, answered) = fetch.pool.query_eose(&[filters(&ask), deletions.clone()].concat(), POOL_TIMEOUT).await;
        settle().await;
        let missing = lacking();
        if !missing.is_empty() {
            let wanted: Vec<Vec<String>> = missing
                .iter()
                .map(|e| {
                    let of_author = e.author().and_then(|p| fetch.store.relay_list(p)).unwrap_or_default();
                    let writes = of_author.into_iter().filter(|(_, _, write)| *write).map(|(u, _, _)| u);
                    e.hint.iter().cloned().chain(writes).filter_map(|u| stranger_relay(&u)).collect()
                })
                .collect();
            let urls = pick_relays(&wanted, &fetch.pool.urls(), SEARCH_RELAYS);
            if !urls.is_empty() {
                ask_all(urls, &[filters(&missing), deletions].concat(), &fetch.store).await;
            }
        }
        if answered > 0 {
            let mut looked = work.looked.lock().unwrap();
            if looked.len() > 5000 {
                looked.clear();
            }
            looked.extend(due.iter().map(|e| (e.key(), now)));
        }
        work.generation.fetch_add(1, Ordering::AcqRel);
    }
}

#[uniffi::export]
impl Engine {
    /// Whether this post can be bookmarked: it is here, and we have a key that signs.
    pub fn can_bookmark(&self, id: String) -> bool {
        self.can_edit_bookmarks() && self.bookmark_of(&id).is_some()
    }

    /// Whether this login can change the list.
    pub fn can_edit_bookmarks(&self) -> bool {
        self.keys.lock().unwrap().as_ref().is_some_and(|k| !matches!(k, Signer::ReadOnly(_)))
    }

    /// Whether this post (the original of a repost) is bookmarked, counting what is being saved.
    pub fn is_bookmarked(&self, id: String) -> bool {
        let Some(me) = self.my_pubkey() else { return false };
        let keys = match self.bookmark_of(&id) {
            Some((keys, _)) => keys,
            None => vec![format!("e:{id}")],
        };
        if let Some(on) = self.waiting_edit(&keys) {
            return on;
        }
        stored_list(&self.store, &me).is_some_and(|l| l.tags.iter().filter_map(|t| entry(t)).any(|e| keys.contains(&e.key())))
    }

    /// A tap on "bookmark" or "remove bookmark": shown at once, and saved in the order of
    /// the taps by `finish_bookmark`, which has to be called with the number returned.
    pub fn begin_bookmark(&self, id: String, on: bool) -> Result<u64, NosnyaError> {
        let (keys, tag) = self.bookmark_of(&id).ok_or_else(|| NosnyaError::Msg(NOT_POSSIBLE.into()))?;
        self.queue_bookmark(keys, on.then_some(tag))
    }

    /// Takes an entry of the list off, by its `key`.
    pub fn begin_remove_bookmark(&self, key: String) -> Result<u64, NosnyaError> {
        self.queue_bookmark(vec![key], None)
    }

    /// Saves (waits for the relays and a remote signer: call off the main thread). After
    /// an error `is_bookmarked` is what it was before.
    pub fn finish_bookmark(&self, ticket: u64) -> Result<(), NosnyaError> {
        self.finish_edit(ticket, |b, signer| self.sign_now(b, signer))
    }

    /// The list is on screen down to `limit`: asks for its newest version and for posts
    /// that are not here. `again`: also for those not found a moment ago.
    pub fn open_bookmarks(&self, limit: u32, again: bool) {
        let Some(owner) = self.my_pubkey() else { return };
        if again {
            self.bookmarks.looked.lock().unwrap().clear();
        }
        self.bookmarks.wanted.fetch_max(limit.into(), Ordering::AcqRel);
        if !self.bookmarks.running.lock().unwrap().insert(owner.clone()) {
            return;
        }
        self.bookmarks.generation.fetch_add(1, Ordering::AcqRel);
        let running = Running(self.bookmarks.clone(), self.dirty.clone(), owner.clone());
        let fetch = Fetch { owner, store: self.store.clone(), pool: self.pool.clone(), state: self.badges.clone() };
        let work = self.bookmarks.clone();
        self.rt.spawn(async move {
            let _running = running;
            fetch.connected().await;
            fetch.ask_lists(&[serde_json::json!({"kinds": [KIND_BOOKMARKS], "authors": [fetch.owner]}).to_string()]).await;
            settle().await;
            loop {
                let limit = work.wanted.load(Ordering::Acquire);
                if let Some(l) = stored_list(&fetch.store, &fetch.owner) {
                    let mut wanted = entries(&l.tags);
                    wanted.truncate(limit as usize);
                    search(&fetch, &work, &wanted).await;
                }
                // scrolled on meanwhile
                if work.wanted.load(Ordering::Acquire) == limit {
                    break;
                }
            }
        });
    }

    /// Changes when `bookmarks` may.
    pub fn bookmarks_version(&self) -> String {
        let g = |a: &AtomicU64| a.load(Ordering::Acquire);
        let me = self.my_pubkey();
        let list = me.as_ref().and_then(|me| stored_list(&self.store, me)).map(|l| l.id);
        let reactions = self.feed_reactions.load(Ordering::Acquire);
        let settings = (reactions, self.hide_stranger_links.load(Ordering::Acquire));
        let gens = [&self.bookmarks.generation, &self.private_mutes.session, &self.meta_gen, &self.del_gen, &self.card_gen, &self.mute_gen, &self.cat_gen].map(g);
        format!("{me:?}:{list:?}:{gens:?}:{}:{settings:?}", if reactions { g(&self.rx_gen) } else { 0 })
    }

    /// Our bookmarks, newest first.
    pub fn bookmarks(&self, limit: u32) -> Bookmarks {
        // read before the data: something arriving meanwhile makes the next call look again
        let key = (self.bookmarks_version(), limit);
        if let Some((k, v)) = self.bookmarks.cache.lock().unwrap().as_ref() {
            if *k == key {
                return v.clone();
            }
        }
        let out = self.read_bookmarks(limit as usize);
        *self.bookmarks.cache.lock().unwrap() = Some((key, out.clone()));
        out
    }
}

impl Engine {
    /// What bookmarking this post means: the keys it may be listed under, and its tag.
    fn bookmark_of(&self, id: &str) -> Option<(Vec<String>, Vec<String>)> {
        let mut n = self.store.note(id)?;
        if matches!(n.kind, 6 | 16) {
            n = self.store.note(&last_e(&n.tags)?)?;
        }
        if self.is_deleted(&n.id, &n.pubkey) {
            return None;
        }
        // only relays anybody can reach: the list is public
        let hint = self.store.seen_on(&n.id).into_iter().filter(|u| u.starts_with("wss://")).find_map(|u| stranger_relay(&u));
        let by_id = format!("e:{}", n.id);
        if is_replaceable(n.kind) {
            let d = if n.kind >= 30_000 { n.tags.iter().find_map(|t| named(t, "d")).unwrap_or_default() } else { "" };
            let address = format!("{}:{}:{d}", n.kind, n.pubkey);
            let keys = vec![format!("a:{address}"), by_id];
            return Some((keys, ["a".to_string(), address].into_iter().chain(hint).collect()));
        }
        Some((vec![by_id], vec!["e".into(), n.id, hint.unwrap_or_default(), n.pubkey]))
    }

    /// Whether the last tap on one of these that is not saved yet turned it on.
    fn waiting_edit(&self, keys: &[String]) -> Option<bool> {
        let session = self.mute_session();
        let queue = self.bookmarks.queue.lock().unwrap();
        queue.iter().rev().find(|e| e.session == session && e.keys.iter().any(|k| keys.contains(k))).map(|e| e.add.is_some())
    }

    fn bookmarks_changed(&self) {
        self.bookmarks.generation.fetch_add(1, Ordering::AcqRel);
        self.dirty.store(true, Ordering::Release);
    }

    fn queue_bookmark(&self, keys: Vec<String>, add: Option<Vec<String>>) -> Result<u64, NosnyaError> {
        let ticket = {
            // the signer and its session belong together
            let signer = self.keys.lock().unwrap();
            let signer = signer.as_ref().ok_or_else(|| NosnyaError::Msg("鍵を設定してください".into()))?;
            if matches!(signer, Signer::ReadOnly(_)) {
                return Err(NosnyaError::Msg("閲覧専用のため投稿できません".into()));
            }
            let mut queue = self.bookmarks.queue.lock().unwrap();
            let ticket = self.bookmarks.next.fetch_add(1, Ordering::AcqRel);
            queue.push(Edit { ticket, session: self.mute_session(), signer: signer.clone(), keys, add });
            ticket
        };
        self.bookmarks_changed();
        Ok(ticket)
    }

    /// Saves everything tapped before `ticket` in the same login, then that.
    fn finish_edit(&self, ticket: u64, sign: impl Fn(EventBuilder, &Signer) -> Result<Event, NosnyaError>) -> Result<(), NosnyaError> {
        let work = &self.bookmarks;
        let session = work.queue.lock().unwrap().iter().find(|e| e.ticket == ticket).map(|e| e.session);
        let lane = session.map(|s| {
            let mut lanes = work.lanes.lock().unwrap();
            lanes.retain(|_, l| Arc::strong_count(l) > 1);
            lanes.entry(s).or_default().clone()
        });
        let _one = lane.as_ref().map(|l| l.lock().unwrap());
        loop {
            if let Some(done) = work.done.lock().unwrap().remove(&ticket) {
                return done.map_err(NosnyaError::Msg);
            }
            let next = work.queue.lock().unwrap().iter().find(|e| Some(e.session) == session && e.ticket <= ticket).cloned();
            let Some(edit) = next else { return Err(NosnyaError::Msg(NOT_POSSIBLE.into())) };
            let result = self.save_bookmark(&edit, |b| sign(b, &edit.signer)).map_err(|e| e.to_string());
            work.done.lock().unwrap().insert(edit.ticket, result);
            work.queue.lock().unwrap().retain(|e| e.ticket != edit.ticket);
            self.bookmarks_changed();
        }
    }

    /// The newest list, only when the write relays could be read for certain.
    fn newest_bookmarks(&self, me: &str) -> Result<Option<FeedNote>, NosnyaError> {
        let filter = serde_json::json!({"kinds": [KIND_BOOKMARKS], "authors": [me], "limit": 1}).to_string();
        let read = self.read_own(me, &filter, 8).ok_or_else(|| NosnyaError::Msg(NOT_READ.into()))?;
        let read = read.into_iter().filter(|n| n.kind == KIND_BOOKMARKS).fold(None, |a, n| newer(a, Some(n)));
        // the stored one counts too: a save of a moment ago may not be on all relays yet
        Ok(newer(read, stored_list(&self.store, me)))
    }

    fn save_bookmark(&self, edit: &Edit, sign: impl Fn(EventBuilder) -> Result<Event, NosnyaError>) -> Result<(), NosnyaError> {
        let same_login = || if self.mute_session() == edit.session { Ok(()) } else { Err(NosnyaError::Msg(SWITCHED.into())) };
        same_login()?;
        let me = edit.signer.pubkey().to_hex();
        let list = self.newest_bookmarks(&me)?;
        let (old, content, prev) = list.as_ref().map(|n| (n.tags.clone(), n.content.clone(), n.created_at)).unwrap_or_default();
        let is_it = |t: &Vec<String>| entry(t).is_some_and(|e| edit.keys.contains(&e.key()));
        let mut tags = old.clone();
        match &edit.add {
            None => tags.retain(|t| !is_it(t)),
            Some(tag) if !old.iter().any(is_it) => tags.push(tag.clone()),
            Some(_) => {}
        }
        if tags == old {
            // changed so on another device: bring that list here
            if let Some(l) = list.filter(|l| !self.store.has_note(&l.id)) {
                self.open_bookmarks(0, false);
                for _ in 0..100 {
                    if self.store.has_note(&l.id) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            return Ok(());
        }
        same_login()?;
        let (ev, json) = sign_list(&me, KIND_BOOKMARKS, &tags, &content, prev, &sign, TOO_BIG)?;
        same_login()?;
        if matches!(edit.signer, Signer::Remote(_)) && self.newest_bookmarks(&me)?.map(|n| n.id) != list.map(|n| n.id) {
            return Err(NosnyaError::Msg(CHANGED.into()));
        }
        same_login()?;
        let id = ev.id.to_hex();
        self.pool.publish_signed(&ev, &json);
        let end = std::time::Instant::now() + ACCEPT_TIMEOUT;
        let pool = self.pool.urls();
        let all_known = self.pool.write_relays(&me).iter().all(|u| pool.contains(u));
        while self.pool.accepted_by(&id).is_empty() {
            if (all_known && self.pool.refused(&id)) || std::time::Instant::now() >= end {
                self.pool.forget(&id);
                return Err(NosnyaError::Msg(NOT_ACCEPTED.into()));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        self.store.ingest_own_event(&json)?;
        Ok(())
    }

    fn read_bookmarks(&self, limit: usize) -> Bookmarks {
        let Some(me) = self.my_pubkey() else { return Bookmarks { items: vec![], more: false, has_private: false, loading: false } };
        let loading = self.bookmarks.running.lock().unwrap().contains(&me);
        let list = stored_list(&self.store, &me);
        let has_private = list.as_ref().is_some_and(|l| !l.content.is_empty());
        let mut all = entries(&list.map(|l| l.tags).unwrap_or_default());
        all.retain(|e| self.waiting_edit(&[e.key()]) != Some(false));
        let more = all.len() > limit;
        all.truncate(limit);
        let mutes = self.mutes();
        let mut posts = vec![];
        let mut items: Vec<Bookmark> = all
            .iter()
            .map(|e| {
                let note = e.stored(&self.store);
                let mut item = Bookmark { key: e.key(), state: BookmarkState::Other, row: None, address: None, label: String::new() };
                let author = note.as_ref().map(|n| n.pubkey.as_str()).or(e.author());
                if let Target::Other(label) = &e.target {
                    item.label = label.clone();
                } else if author.is_some_and(|p| self.bookmark_deleted(e, note.as_ref(), p)) {
                    item.state = BookmarkState::Deleted;
                } else if author.is_some_and(|p| mutes.pubkeys.contains(p)) || note.as_ref().is_some_and(|n| self.hides(&mutes, n)) {
                    item.state = BookmarkState::Hidden;
                } else if let Some(n) = note {
                    match &e.target {
                        Target::Event { .. } if matches!(n.kind, 1 | 6 | 16 | 42 | polls::KIND_POLL) => {
                            item.state = BookmarkState::Post;
                            posts.push(n);
                        }
                        Target::Address { kind, pubkey, identifier } if *kind >= 30_000 => {
                            item.address = self.addressable(*kind, pubkey.clone(), identifier.clone(), vec![]);
                            item.state = if item.address.is_some() { BookmarkState::Address } else { BookmarkState::Hidden };
                        }
                        _ => item.label = format!("kind {}", n.kind),
                    }
                } else {
                    let looked = self.bookmarks.looked.lock().unwrap().contains_key(&item.key);
                    item.state = if loading && !looked { BookmarkState::Searching } else { BookmarkState::Missing };
                }
                item
            })
            .collect();
        let rows = self.feed_rows_any(posts);
        self.fetch_mentioned_in(&rows);
        let mut rows: HashMap<String, FeedRow> = rows.into_iter().map(|r| (format!("e:{}", r.id), r)).collect();
        for item in items.iter_mut().filter(|i| i.state == BookmarkState::Post) {
            item.row = rows.remove(&item.key);
            if item.row.is_none() {
                // left out by another setting
                item.state = BookmarkState::Hidden;
            }
        }
        Bookmarks { items, more, has_private, loading }
    }

    /// NIP-09: its author deleted the event, or the address up to this version.
    fn bookmark_deleted(&self, e: &Entry, note: Option<&FeedNote>, author: &str) -> bool {
        match &e.target {
            Target::Event { id, .. } => self.is_deleted(id, author),
            Target::Address { kind, pubkey, identifier } => {
                let f = serde_json::json!({"kinds": [5], "authors": [pubkey], "#a": [format!("{kind}:{pubkey}:{identifier}")]});
                let at = self.store.feed(&f, 1, None).ok().and_then(|v| v.into_iter().last()).map(|d| d.created_at);
                at.is_some_and(|at| note.is_none_or(|n| n.created_at <= at)) || note.is_some_and(|n| self.is_deleted(&n.id, author))
            }
            Target::Other(_) => false,
        }
    }

    /// Events about to be deleted for lack of room: what our accounts bookmarked counts as
    /// just seen, and so goes after everything else.
    pub(super) fn keep_bookmarks(&self, accounts: &HashSet<[u8; 32]>) {
        let lists = accounts.iter().filter_map(|p| stored_list(&self.store, &hex::encode(p)));
        let ids = lists.flat_map(|l| entries(&l.tags)).filter_map(|e| match &e.target {
            Target::Event { id, .. } => Some(id.clone()),
            _ => e.stored(&self.store).map(|n| n.id),
        });
        self.shown.posts(ids.collect());
    }
}

#[cfg(test)]
mod tests;
