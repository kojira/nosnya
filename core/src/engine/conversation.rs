//! The whole conversation around an opened post: every post it answers, up to
//! the first one, and every reply below it, branch by branch.
use super::badges::{is_hex64, settle};
use super::history::covered;
use super::*;
use crate::relay::PageAnswer;
use crate::store::FeedNote;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::watch;
use tokio::time::Instant as Clock;

const MAX_ABOVE: usize = 100;
const MAX_REPLIES: usize = 500;
const MAX_DEPTH: u32 = 100;
/// one more than is shown, to notice that there are more
const ASK_REPLIES: usize = MAX_REPLIES + 1;
/// how often the next page of replies is asked for (many relays send at most 500, some 100)
const PAGES: usize = 12;
/// no further page once this many came
const MAX_FETCHED: usize = 2000;
/// ids named in one filter
const PER_FILTER: usize = 150;
const ASK: Duration = Duration::from_secs(8);
/// for the slower half of the relays
const SLOW: Duration = Duration::from_secs(2);
/// how long relays that are still connecting are waited for
const CONNECT: Duration = Duration::from_secs(10);

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq)]
pub enum ConversationPostState {
    Here,
    /// still being looked for
    Loading,
    /// no relay has it, or its author deleted it
    Missing,
    /// hidden by muting, but between posts that are shown: only a line, without name or text
    Muted,
}

#[derive(uniffi::Record, Clone, PartialEq)]
pub struct ConversationPost {
    pub id: String,
    pub state: ConversationPostState,
    /// set when `state` is Here. `target_content` is never filled in.
    pub row: Option<FeedRow>,
    /// replies: 1 answers the opened post, 2 answers a reply to it… Posts above: 0
    pub depth: u32,
    /// the post it directly answers
    pub parent: Option<String>,
    /// who wrote `parent`; None when that post is not shown
    pub parent_author: Option<String>,
}

#[derive(uniffi::Record, Clone, PartialEq)]
pub struct Conversation {
    /// the posts above the opened one, the first post first
    pub above: Vec<ConversationPost>,
    /// all replies: each one followed by its own replies, oldest first among siblings
    pub replies: Vec<ConversationPost>,
    /// of who wrote the opened post, like `FeedRow.status`, `FeedRow.status_song` and `FeedRow.status_segments`
    pub status: Option<String>,
    pub status_song: Option<String>,
    pub status_segments: Vec<crate::content::Segment>,
    /// there is more than the limits allow
    pub more_above: bool,
    pub more_replies: bool,
}

/// How the posts hang together. Tags can say anything: no post is taken twice.
struct Tree {
    id: String,
    notes: HashMap<String, FeedNote>,
    /// from the direct parent upwards; only the last one may be unknown
    above: Vec<String>,
    /// the declared first post, while a post between is unknown
    root: Option<String>,
    children: HashMap<String, Vec<String>>,
    /// the opened post (0) and the replies
    depth: HashMap<String, u32>,
    more_above: bool,
    more_replies: bool,
}

/// The first post of the thread `n` says it is in (not for chat: that is the channel).
fn declared_root(n: &FeedNote) -> Option<String> {
    if n.kind == 42 {
        return None;
    }
    post_parent(n)?;
    thread_root(&n.tags).filter(|r| is_hex64(r) && *r != n.id)
}

impl Tree {
    fn new(id: String) -> Self {
        let depth = HashMap::from([(id.clone(), 0)]);
        Self { id, notes: HashMap::new(), above: vec![], root: None, children: HashMap::new(), depth, more_above: false, more_replies: false }
    }

    fn channel(&self) -> Option<String> {
        self.notes.get(&self.id).filter(|n| n.kind == 42).and_then(|n| thread_root(&n.tags))
    }

    fn reply_kinds(&self) -> &'static [u32] {
        if self.notes.get(&self.id).is_some_and(|n| n.kind == 42) { &[42] } else { &[1, polls::KIND_POLL] }
    }

    /// Unknown posts to look for, the one the chain stops at first.
    fn wanted(&self) -> Vec<String> {
        if !self.notes.contains_key(&self.id) {
            return vec![self.id.clone()];
        }
        let Some(top) = self.above.last().filter(|t| !self.notes.contains_key(*t)) else { return vec![] };
        std::iter::once(top).chain(self.root.as_ref().filter(|r| !self.notes.contains_key(*r))).cloned().collect()
    }

    /// Continues the chain above `n`, its present end.
    fn climb(&mut self, n: &FeedNote) {
        self.root = None;
        let Some(p) = post_parent(n).filter(|p| is_hex64(p)) else { return };
        if self.depth.contains_key(&p) || self.above.contains(&p) {
            return;
        }
        if self.above.len() >= MAX_ABOVE {
            self.more_above = true;
            return;
        }
        self.root = declared_root(n).filter(|r| *r != p && !self.depth.contains_key(r) && !self.above.contains(r));
        self.above.push(p);
    }

    /// Whether `n` can be what the post below it answers.
    fn fits_above(&self, n: &FeedNote) -> bool {
        if n.kind == 40 {
            return false;
        }
        let below = self.above.len().checked_sub(2).map_or(&self.id, |i| &self.above[i]);
        match self.notes.get(below) {
            Some(b) if b.kind == 42 => n.kind == 42 && thread_root(&n.tags) == thread_root(&b.tags),
            _ => true,
        }
    }

    /// Takes a post when it has a place here. True when something changed.
    fn take(&mut self, n: FeedNote) -> bool {
        if n.id == self.id {
            if self.notes.contains_key(&n.id) {
                return false;
            }
            self.climb(&n);
            self.notes.insert(n.id.clone(), n);
            return true;
        }
        if self.above.last() == Some(&n.id) {
            // it may be known already as the declared first post
            if self.notes.contains_key(&n.id) {
                return false;
            }
            if !self.fits_above(&n) {
                self.above.pop();
                self.root = None;
                return true;
            }
            let end = self.above.len();
            self.climb(&n);
            self.notes.insert(n.id.clone(), n);
            // the first post was here before the ones between
            if let Some(known) = self.above.get(end).and_then(|t| self.notes.remove(t)) {
                self.take(known);
            }
            return true;
        }
        if self.root.as_ref() == Some(&n.id) {
            return n.kind != 40 && self.notes.insert(n.id.clone(), n).is_none();
        }
        if self.depth.contains_key(&n.id) || self.above.contains(&n.id) || !self.notes.contains_key(&self.id) || !self.reply_kinds().contains(&n.kind) {
            return false;
        }
        let Some((parent, depth)) = post_parent(&n).and_then(|p| self.depth.get(&p).map(|d| (p, d + 1))) else { return false };
        if n.kind == 42 && thread_root(&n.tags) != self.channel() {
            return false;
        }
        if self.depth.len() > MAX_REPLIES || depth > MAX_DEPTH {
            let first = !self.more_replies;
            self.more_replies = true;
            return first;
        }
        self.depth.insert(n.id.clone(), depth);
        self.children.entry(parent).or_default().push(n.id.clone());
        self.notes.insert(n.id.clone(), n);
        true
    }

    /// All replies, each followed by its own.
    fn replies(&self) -> Vec<&FeedNote> {
        let of = |id: &String| {
            let mut v: Vec<&FeedNote> = self.children.get(id).into_iter().flatten().filter_map(|c| self.notes.get(c)).collect();
            v.sort_by(|a, b| (b.created_at, &b.id).cmp(&(a.created_at, &a.id)));
            v
        };
        let mut out = vec![];
        let mut stack = of(&self.id);
        while let Some(n) = stack.pop() {
            out.push(n);
            stack.extend(of(&n.id));
        }
        out
    }

    /// Takes everything stored above, and below `from`.
    fn read(&mut self, store: &Store, from: Vec<String>) -> bool {
        let mut changed = false;
        loop {
            let found: Vec<FeedNote> = self.wanted().iter().filter_map(|id| store.note(id)).collect();
            let took = found.into_iter().fold(false, |t, n| self.take(n) | t);
            if !took {
                break;
            }
            changed = true;
        }
        let mut level = from;
        while !level.is_empty() && !self.more_replies {
            let mut next = vec![];
            for ids in level.chunks(PER_FILTER) {
                let f = serde_json::json!({"kinds": self.reply_kinds(), "#e": ids});
                for n in store.feed(&f, 2000, None).unwrap_or_default() {
                    let id = n.id.clone();
                    if self.take(n) {
                        changed = true;
                        next.push(id);
                    }
                }
            }
            level = next;
        }
        changed
    }
}

enum Post {
    Shown(Box<FeedRow>),
    Muted,
    /// deleted, or hidden by a setting (links from strangers)
    Left,
}

/// Posts drawn before, and what they were made from.
type Drawn = (Option<([u64; 5], bool, Option<String>)>, HashMap<String, Post>);

struct Session {
    id: String,
    /// no two openings share it: a screen that comes back compares with what it had before
    opening: u64,
    /// screens showing it
    screens: Mutex<u32>,
    tree: Mutex<Tree>,
    /// posts nobody had
    missing: Mutex<HashSet<String>>,
    /// relays may have more replies than were fetched
    unfetched: AtomicBool,
    drawn: Mutex<Drawn>,
    /// who wrote the posts shown, while their statuses are shown too
    writers: Mutex<HashSet<String>>,
    changed: watch::Sender<u64>,
    closed: watch::Sender<bool>,
    opened: Clock,
    opened_at: u64,
}

impl Session {
    fn new(id: String) -> Self {
        static OPENINGS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        Self {
            opening: OPENINGS.fetch_add(1, Ordering::Relaxed),
            screens: Mutex::new(1),
            tree: Mutex::new(Tree::new(id.clone())),
            id,
            missing: Default::default(),
            unfetched: Default::default(),
            drawn: Default::default(),
            writers: Default::default(),
            changed: watch::channel(0).0,
            closed: watch::channel(false).0,
            opened: Clock::now(),
            opened_at: Timestamp::now().as_secs(),
        }
    }

    fn touch(&self) {
        self.changed.send_modify(|v| *v += 1);
    }

    fn sub(&self, part: &str) -> String {
        format!("{part}-{}", &self.id[..16])
    }
}

#[derive(Default)]
pub(super) struct Conversations(Mutex<HashMap<String, Arc<Session>>>);

/// Looks for what is not here yet, as long as the conversation is open.
#[derive(Clone)]
struct Look {
    s: Arc<Session>,
    store: Arc<Store>,
    pool: Arc<RelayPool>,
    dirty: Arc<std::sync::atomic::AtomicBool>,
    statuses_on: Arc<AtomicBool>,
    statuses_asked: Arc<Mutex<profile_refresh::ProfileRefresh>>,
}

impl Look {
    fn closed(&self) -> bool {
        *self.s.closed.borrow()
    }

    async fn until_closed(&self) {
        let _ = self.s.closed.subscribe().wait_for(|c| *c).await;
    }

    fn redraw(&self) {
        self.s.touch();
        self.dirty.store(true, Ordering::Release);
    }

    fn read(&self, from: Vec<String>) {
        if self.s.tree.lock().unwrap().read(&self.store, from) {
            self.redraw();
        }
    }

    /// The connected relays, and whether others may still join them.
    fn relays(&self) -> (BTreeSet<String>, bool) {
        let all = self.pool.statuses();
        let waiting = all.is_empty() || all.iter().any(|r| r.state == ConnState::Connecting);
        (all.into_iter().filter(|r| r.state == ConnState::Connected).map(|r| r.url).collect(), waiting && self.s.opened.elapsed() < CONNECT)
    }

    /// Subscribes unless closed meanwhile.
    fn subscribe(&self, part: &str, filters: &[String]) {
        let screens = self.s.screens.lock().unwrap();
        if *screens > 0 {
            self.pool.subscribe(&self.s.sub(part), filters);
        }
    }

    /// Waits for a change, or a moment (relays come and go).
    async fn pause(&self, seen: &mut watch::Receiver<u64>) {
        tokio::select! {
            _ = tokio::time::timeout(Duration::from_secs(1), seen.changed()) => {}
            _ = self.until_closed() => {}
        }
    }

    /// The opened post and those above it, one after the other.
    async fn up(&self) {
        let mut seen = self.s.changed.subscribe();
        let mut asked: HashMap<String, BTreeSet<String>> = HashMap::new();
        while !self.closed() {
            seen.borrow_and_update();
            let wanted = self.s.tree.lock().unwrap().wanted();
            let (relays, joining) = self.relays();
            let due: Vec<String> = wanted.iter().filter(|w| asked.get(*w).is_none_or(|a| !relays.is_subset(a))).cloned().collect();
            if due.is_empty() || relays.is_empty() {
                // nobody to ask, or everyone was asked
                if let Some(w) = wanted.first().filter(|_| !joining) {
                    if self.s.missing.lock().unwrap().insert(w.clone()) {
                        self.redraw();
                    }
                }
                self.pause(&mut seen).await;
                continue;
            }
            let f = serde_json::json!({"ids": due}).to_string();
            let arrived = async {
                while !self.store.has_note(&wanted[0]) {
                    tokio::time::sleep(Duration::from_millis(30)).await;
                }
            };
            let stop = async {
                tokio::select! { _ = arrived => {}, _ = self.until_closed() => {} }
            };
            self.pool.query_until(&[f], ASK, Some(SLOW), stop).await;
            if !self.store.has_note(&wanted[0]) {
                settle().await;
            }
            for d in due {
                asked.entry(d).or_default().extend(relays.iter().cloned());
            }
            self.read(vec![]);
        }
    }

    /// Asks for everything that names one of `ids`, page by page: relays send the
    /// newest first, and only so many at once. False when there may be more.
    async fn replies_to(&self, ids: &[String], kinds: &[u32]) -> bool {
        let mut all = true;
        // filter, how far back it was answered, how many came
        let mut open: Vec<(serde_json::Value, u64, usize)> =
            ids.chunks(PER_FILTER).map(|c| (serde_json::json!({"kinds": kinds, "#e": c, "limit": ASK_REPLIES}), u64::MAX, 0)).collect();
        for _ in 0..PAGES {
            let f: Vec<String> = open.iter().map(|(f, ..)| f.to_string()).collect();
            let mut answers: Vec<Vec<PageAnswer>> = f.iter().map(|_| vec![]).collect();
            for (i, a) in self.pool.query_pages_until(&f, ASK, || self.closed()).await.into_iter().enumerate() {
                answers[i % f.len()].push(a);
            }
            let mut left: Vec<String> = answers.iter().flatten().flat_map(|a| &a.events).map(|e| e.0.clone()).collect();
            for _ in 0..30 {
                left.retain(|i| !self.store.has_note(i));
                if left.is_empty() || self.closed() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            open = open
                .into_iter()
                .zip(answers)
                .filter_map(|((mut f, before, got), a)| {
                    let from = covered(&a, before);
                    // a page came before, but not the one after it
                    all &= from.is_some() || before == u64::MAX;
                    let from = from.filter(|from| *from > 0)?;
                    let got = got + a.iter().map(|a| a.events.len()).max().unwrap_or(0);
                    if got >= MAX_FETCHED {
                        all = false;
                        return None;
                    }
                    f["until"] = (from - 1).into();
                    Some((f, from, got))
                })
                .collect();
            if open.is_empty() || self.closed() {
                return all;
            }
        }
        false
    }

    /// Too many replies: which ones came first is chance. Keeps the ones nearest to
    /// the opened post, the oldest of them first.
    fn keep_oldest(&self) {
        let mut t = self.s.tree.lock().unwrap();
        if !t.more_replies {
            return;
        }
        let mut again = Tree::new(t.id.clone());
        again.read(&self.store, vec![t.id.clone()]);
        if again.depth != t.depth {
            *t = again;
            drop(t);
            self.redraw();
        }
    }

    /// The statuses of who wrote the posts shown: everyone in one request, later only
    /// those who came since; like in the timelines nobody twice in ten minutes.
    async fn statuses(&self) {
        let mut done: HashSet<String> = HashSet::new();
        // how many were due a moment ago: posts arrive one after the other
        let (mut before, mut waited) = (0, 0);
        loop {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                _ = self.until_closed() => return,
            }
            let new: Vec<String> = self.s.writers.lock().unwrap().difference(&done).cloned().collect();
            let (relays, joining) = self.relays();
            if new.is_empty() || relays.is_empty() || joining || !self.statuses_on.load(Ordering::Acquire) {
                continue;
            }
            if new.len() != before && waited < 3 {
                (before, waited) = (new.len(), waited + 1);
                continue;
            }
            (before, waited) = (0, 0);
            let parts: Vec<Vec<String>> = {
                let (mut asked, now) = (self.statuses_asked.lock().unwrap(), Timestamp::now().as_secs());
                new.chunks(profile_refresh::MAX_PEOPLE).map(|c| asked.take(c.to_vec(), now)).filter(|p| !p.is_empty()).collect()
            };
            done.extend(new);
            if parts.is_empty() {
                continue;
            }
            let f: Vec<String> = parts.iter().map(|p| feed_status::filter(p).to_string()).collect();
            let (_, _, answered) = self.pool.query_until(&f, ASK, Some(SLOW), self.until_closed()).await;
            if answered == 0 && self.closed() {
                self.statuses_asked.lock().unwrap().forget(&parts.concat());
            }
        }
    }

    /// Replies, level by level: many do not name the first post.
    async fn down(&self) {
        let mut seen = self.s.changed.subscribe();
        let mut asked: HashMap<String, BTreeSet<String>> = HashMap::new();
        let (mut base, mut live) = (vec![], vec![]);
        while !self.closed() {
            seen.borrow_and_update();
            let (known, kinds, root, mut ids) = {
                let t = self.s.tree.lock().unwrap();
                let main = t.notes.get(&t.id);
                (main.is_some(), t.reply_kinds(), main.and_then(declared_root), t.depth.keys().cloned().collect::<Vec<_>>())
            };
            ids.sort();
            let with_deletions = [kinds, &[5]].concat();
            let id = &self.s.id;
            let mut f = vec![
                serde_json::json!({"ids": [id]}).to_string(),
                serde_json::json!({"kinds": [1, 7, 42, 1068], "#e": [id], "limit": 300}).to_string(),
                serde_json::json!({"kinds": [9735], "#e": [id], "limit": 300}).to_string(),
            ];
            f.extend(root.map(|r| serde_json::json!({"kinds": kinds, "#e": [r], "limit": ASK_REPLIES}).to_string()));
            if f != base {
                self.subscribe("cv", &f);
                base = f;
            }
            let (relays, joining) = self.relays();
            let due: Vec<String> = ids
                .iter()
                .filter(|i| match asked.get(*i) {
                    None => true,
                    // relays that came later, once they are all there
                    Some(a) => !joining && !relays.is_subset(a),
                })
                .cloned()
                .collect();
            if !known || relays.is_empty() || due.is_empty() {
                if known && due.is_empty() && ids != live {
                    let f: Vec<String> = ids.chunks(PER_FILTER).map(|c| serde_json::json!({"kinds": with_deletions, "#e": c, "since": self.s.opened_at}).to_string()).collect();
                    self.subscribe("cvl", &f);
                    live = ids;
                }
                self.pause(&mut seen).await;
                continue;
            }
            if !self.replies_to(&due, &with_deletions).await && !self.closed() && !self.s.unfetched.swap(true, Ordering::AcqRel) {
                self.redraw();
            }
            for d in &due {
                asked.entry(d.clone()).or_default().extend(relays.iter().cloned());
            }
            self.read(due);
            self.keep_oldest();
        }
    }
}

#[uniffi::export]
impl Engine {
    /// A post's screen opened: its conversation is read from the store at once and
    /// completed from the relays (with the post's reactions and Zaps) until
    /// `close_conversation`. Every opening needs its own closing.
    pub fn open_conversation(&self, id: String) {
        if !is_hex64(&id) {
            return;
        }
        let s = {
            let mut open = self.conversations.0.lock().unwrap();
            if let Some(s) = open.get(&id) {
                *s.screens.lock().unwrap() += 1;
                return;
            }
            let s = Arc::new(Session::new(id.clone()));
            open.insert(id.clone(), s.clone());
            s
        };
        s.tree.lock().unwrap().read(&self.store, vec![id]);
        s.touch();
        let look = Look { s, store: self.store.clone(), pool: self.pool.clone(), dirty: self.dirty.clone(), statuses_on: self.feed_statuses.on.clone(), statuses_asked: self.feed_statuses.asked.clone() };
        self.rt.spawn(async move {
            tokio::join!(look.up(), look.down(), look.statuses());
        });
    }

    pub fn close_conversation(&self, id: String) {
        let mut open = self.conversations.0.lock().unwrap();
        let Some(s) = open.get(&id).cloned() else { return };
        let mut screens = s.screens.lock().unwrap();
        *screens -= 1;
        if *screens == 0 {
            open.remove(&id);
            s.closed.send_replace(true);
            self.pool.unsubscribe(&s.sub("cv"));
            self.pool.unsubscribe(&s.sub("cvl"));
        }
    }

    /// Changes when `conversation` may give something else (cheap). Empty when not open.
    pub fn conversation_version(&self, id: String) -> String {
        let Some(s) = self.conversations.0.lock().unwrap().get(&id).cloned() else { return String::new() };
        let changed = *s.changed.borrow();
        format!("{}:{changed}:{:?}:{}:{}", s.opening, self.drawn_from(), self.rx_gen.load(Ordering::Acquire), self.statuses_version())
    }

    /// The posts above and below an open post. Muted ones above, and those with
    /// something to show below them, stay as `Muted`; other muted replies are left out.
    /// Rows are made here: call off the main thread for long conversations.
    pub fn conversation(&self, id: String) -> Conversation {
        let mut out = Conversation { above: vec![], replies: vec![], status: None, status_song: None, status_segments: vec![], more_above: false, more_replies: false };
        let Some(s) = self.conversations.0.lock().unwrap().get(&id).cloned() else { return out };
        let mut drawn = s.drawn.lock().unwrap();
        // read before the data: something arriving meanwhile draws again
        let from = Some(self.drawn_from());
        if drawn.0 != from {
            *drawn = (from, HashMap::new());
        }
        let (above, replies, depth, parents, main) = {
            let t = s.tree.lock().unwrap();
            (out.more_above, out.more_replies) = (t.more_above, t.more_replies || s.unfetched.load(Ordering::Acquire));
            let mut above: Vec<(String, Option<FeedNote>)> = t.above.iter().map(|i| (i.clone(), t.notes.get(i).cloned())).collect();
            // the declared first post, over the gap
            above.extend(t.root.as_ref().and_then(|r| t.notes.get(r)).map(|n| (n.id.clone(), Some(n.clone()))));
            above.reverse();
            let replies: Vec<FeedNote> = t.replies().into_iter().cloned().collect();
            let parents: HashMap<String, String> = t.notes.values().filter_map(|n| post_parent(n).map(|p| (n.id.clone(), p))).collect();
            // (a reaction or the like is not shown as a post)
            let main = t.notes.get(&t.id).filter(|n| matches!(n.kind, 1 | 42 | polls::KIND_POLL | 30023)).map(|n| n.pubkey.clone());
            (above, replies, t.depth.clone(), parents, main)
        };
        let new = |notes: Vec<&FeedNote>| -> Vec<FeedNote> { notes.into_iter().filter(|n| !drawn.1.contains_key(&n.id)).cloned().collect() };
        let (up, down) = (new(above.iter().filter_map(|(_, n)| n.as_ref()).collect()), new(replies.iter().collect()));
        let fresh: Vec<FeedNote> = up.into_iter().chain(down).collect();
        if !fresh.is_empty() {
            let rows = self.feed_rows_any(fresh.clone());
            self.fetch_mentioned_in(&rows);
            let mut rows: HashMap<String, FeedRow> = rows.into_iter().map(|r| (r.id.clone(), r)).collect();
            let mutes = self.mutes();
            for n in fresh {
                let post = match rows.remove(&n.id) {
                    Some(mut r) => {
                        r.target_content = None;
                        Post::Shown(Box::new(r))
                    }
                    None if !self.is_deleted(&n.id, &n.pubkey) && self.hides(&mutes, &n) => Post::Muted,
                    None => Post::Left,
                };
                drawn.1.insert(n.id, post);
            }
        }
        let shown: Vec<String> = above.iter().map(|(i, _)| i).chain(replies.iter().map(|n| &n.id)).filter(|i| matches!(drawn.1.get(*i), Some(Post::Shown(_)))).cloned().collect();
        // what has something to show below it (each reply comes before its own)
        let mut leads: HashSet<&String> = HashSet::new();
        for n in replies.iter().rev() {
            if leads.contains(&n.id) || matches!(drawn.1.get(&n.id), Some(Post::Shown(_))) {
                leads.extend(parents.get(&n.id));
            }
        }
        let mut counts = self.reaction_counts(&shown);
        let missing = s.missing.lock().unwrap().clone();
        let mut post = |id: String, state: ConversationPostState| {
            let row = match drawn.1.get(&id) {
                Some(Post::Shown(r)) => {
                    let mut r = (**r).clone();
                    r.reactions = counts.remove(&id).unwrap_or_default();
                    Some(r)
                }
                _ => None,
            };
            let parent = parents.get(&id).cloned();
            let parent_author = parent.as_ref().and_then(|p| if let Post::Shown(r) = drawn.1.get(p)? { Some(r.author.clone()) } else { None });
            ConversationPost { depth: depth.get(&id).copied().unwrap_or(0), id, state, row, parent, parent_author }
        };
        for (id, note) in above {
            let state = match &note {
                None if missing.contains(&id) => ConversationPostState::Missing,
                None => ConversationPostState::Loading,
                Some(n) if self.is_deleted(&n.id, &n.pubkey) => ConversationPostState::Missing,
                Some(n) if matches!(drawn.1.get(&n.id), Some(Post::Muted)) => ConversationPostState::Muted,
                Some(_) => ConversationPostState::Here,
            };
            let mut p = post(id, state);
            match state {
                // hidden by a setting (links from strangers): left out, like in lists
                ConversationPostState::Here if p.row.is_none() => continue,
                ConversationPostState::Here => {}
                _ => p.row = None,
            }
            out.above.push(p);
        }
        out.replies = replies
            .iter()
            .filter_map(|n| match drawn.1.get(&n.id)? {
                Post::Shown(_) => Some(post(n.id.clone(), ConversationPostState::Here)),
                Post::Muted if leads.contains(&n.id) => Some(post(n.id.clone(), ConversationPostState::Muted)),
                _ => None,
            })
            .collect();
        self.add_conversation_statuses(&s, &mut out, main);
        out
    }
}

impl Engine {
    fn add_conversation_statuses(&self, s: &Session, c: &mut Conversation, main: Option<String>) {
        if !self.feed_statuses.on.load(Ordering::Acquire) {
            s.writers.lock().unwrap().clear();
            return;
        }
        let mutes = self.mutes();
        let rows = c.above.iter().chain(&c.replies).filter_map(|p| p.row.as_ref()).map(|r| r.pubkey.clone());
        let writers: HashSet<String> = rows.chain(main.clone()).filter(|p| !mutes.pubkeys.contains(p)).collect();
        *s.writers.lock().unwrap() = writers.clone();
        let lines = self.status_lines(writers, Timestamp::now().as_secs());
        for r in c.above.iter_mut().chain(&mut c.replies).filter_map(|p| p.row.as_mut()) {
            (r.status, r.status_song, r.status_segments) = feed_status::Line::parts(lines.get(&r.pubkey));
        }
        (c.status, c.status_song, c.status_segments) = feed_status::Line::parts(main.and_then(|p| lines.get(&p)));
    }

    /// What rows depend on besides the posts themselves.
    fn drawn_from(&self) -> ([u64; 5], bool, Option<String>) {
        let g = |a: &std::sync::atomic::AtomicU64| a.load(Ordering::Acquire);
        ([g(&self.meta_gen), g(&self.del_gen), g(&self.card_gen), g(&self.mute_gen), g(&self.cat_gen)], self.hide_stranger_links.load(Ordering::Acquire), self.my_pubkey())
    }

    /// New posts, put where they belong in the open conversations.
    pub(super) fn poll_conversations(&self, sub: nostrdb::Subscription) {
        let open: Vec<Arc<Session>> = self.conversations.0.lock().unwrap().values().cloned().collect();
        if open.is_empty() {
            self.store.poll_new(sub, 1024);
            return;
        }
        let notes = self.store.poll_notes(sub, 1024);
        if notes.is_empty() {
            return;
        }
        for s in open {
            let mut t = s.tree.lock().unwrap();
            let took: Vec<String> = notes.iter().filter(|n| t.take((*n).clone())).map(|n| n.id.clone()).collect();
            if !took.is_empty() {
                // what came before the post it hangs on
                let from = took.into_iter().filter(|i| t.depth.contains_key(i)).collect();
                t.read(&self.store, from);
                s.touch();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::badges::tests::{engine, event, hex_of, t};
    use super::super::profile_refresh::tests::{relay, relay_sending, until, Shared};
    use super::*;

    fn id(n: u32) -> String {
        format!("{n:064x}")
    }

    /// A made-up post: real ones cannot name themselves or each other in a ring.
    fn fake(n: u32, kind: u32, tags: &[Vec<String>]) -> FeedNote {
        FeedNote { id: id(n), pubkey: id(9999), created_at: n as u64, kind, content: n.to_string(), tags: tags.to_vec() }
    }

    fn re(n: u32) -> Vec<String> {
        t(&["e", &id(n), "", "reply"])
    }

    fn below(t: &Tree) -> Vec<(u64, u32)> {
        t.replies().iter().map(|n| (n.created_at, t.depth[&n.id])).collect()
    }

    #[test]
    fn replies_follow_the_post_they_answer_oldest_first() {
        let mut tr = Tree::new(id(1));
        assert!(tr.take(fake(1, 1, &[])));
        for (n, p) in [(5, 1), (2, 1), (7, 2), (3, 2), (6, 3), (4, 5)] {
            assert!(tr.take(fake(n, if n == 4 { 1068 } else { 1 }, &[re(p)])));
        }
        assert_eq!(below(&tr), [(2, 1), (3, 2), (6, 3), (7, 2), (5, 1), (4, 2)]);
        // again, or belonging elsewhere, or of another kind
        for n in [fake(3, 1, &[re(2)]), fake(8, 1, &[re(99)]), fake(8, 1, &[]), fake(8, 7, &[re(1)]), fake(8, 1111, &[re(1)])] {
            assert!(!tr.take(n));
        }
    }

    #[test]
    fn rings_end() {
        // 1 answers 2, 2 answers 3, 3 answers 1
        let mut tr = Tree::new(id(1));
        for (n, p) in [(1, 2), (2, 3), (3, 1)] {
            tr.take(fake(n, 1, &[re(p)]));
        }
        assert_eq!(tr.above, [id(2), id(3)]);
        assert!(tr.wanted().is_empty() && tr.replies().is_empty());
        // itself
        let mut tr = Tree::new(id(1));
        tr.take(fake(1, 1, &[re(1)]));
        assert!(tr.above.is_empty() && tr.wanted().is_empty() && !tr.take(fake(1, 1, &[re(1)])));
        assert!(!tr.take(fake(2, 1, &[re(2)])));
    }

    #[test]
    fn a_gap_keeps_the_first_post_until_it_closes() {
        let root = |n: u32| t(&["e", &id(n), "", "root"]);
        let mut tr = Tree::new(id(5));
        tr.take(fake(5, 1, &[root(1), re(4)]));
        assert_eq!(tr.wanted(), [id(4), id(1)]);
        tr.take(fake(1, 1, &[]));
        assert_eq!((tr.above.clone(), tr.wanted()), (vec![id(4)], vec![id(4)]));
        tr.take(fake(4, 1, &[root(1), re(3)]));
        assert_eq!((tr.wanted(), tr.root.clone()), (vec![id(3)], Some(id(1))));
        tr.take(fake(3, 1, &[root(1)]));
        assert_eq!(tr.above, [id(4), id(3), id(1)]);
        assert!(tr.wanted().is_empty() && tr.root.is_none());
    }

    #[test]
    fn limits_are_told() {
        let mut tr = Tree::new(id(1000));
        for n in (800..=1000).rev() {
            tr.take(fake(n, 1, &[re(n - 1)]));
        }
        assert_eq!((tr.above.len(), tr.more_above, tr.wanted().len()), (MAX_ABOVE, true, 0));
        let mut wide = Tree::new(id(1));
        wide.take(fake(1, 1, &[]));
        for n in 2..700 {
            wide.take(fake(n, 1, &[re(1)]));
        }
        assert_eq!((wide.replies().len(), wide.more_replies), (MAX_REPLIES, true));
        let mut deep = Tree::new(id(1));
        deep.take(fake(1, 1, &[]));
        for n in 2..300 {
            deep.take(fake(n, 1, &[re(n - 1)]));
        }
        assert_eq!((deep.replies().len(), deep.more_replies), (MAX_DEPTH as usize, true));
    }

    #[test]
    fn chat_stays_in_its_channel() {
        let ch = |n: u32| t(&["e", &id(n), "", "root"]);
        let mut tr = Tree::new(id(12));
        tr.take(fake(12, 42, &[ch(1), re(11)]));
        assert_eq!(tr.wanted(), [id(11)]);
        tr.take(fake(11, 42, &[ch(1)]));
        assert_eq!((tr.above.clone(), tr.wanted().len()), (vec![id(11)], 0));
        assert!(tr.take(fake(13, 42, &[ch(1), re(12)])));
        assert!(!tr.take(fake(14, 42, &[ch(2), re(12)])));
        assert!(!tr.take(fake(15, 1, &[re(12)])));
        // a parent from another channel, and a channel named as the parent
        for wrong in [fake(11, 42, &[ch(2)]), fake(11, 40, &[])] {
            let mut tr = Tree::new(id(12));
            tr.take(fake(12, 42, &[ch(1), re(11)]));
            tr.take(wrong);
            assert!(tr.above.is_empty() && tr.wanted().is_empty());
        }
        let mut note = Tree::new(id(2));
        note.take(fake(2, 1, &[ch(1)]));
        note.take(fake(1, 40, &[]));
        assert!(note.above.is_empty());
    }

    // ---- with a store and a relay ----

    fn say(k: &Keys, kind: u16, text: &str, at: u64, tags: &[Vec<String>]) -> Event {
        let tags: Vec<Tag> = tags.iter().map(|t| Tag::parse(t.iter().map(String::as_str)).unwrap()).collect();
        EventBuilder::new(Kind::from(kind), text).tags(tags).custom_created_at(Timestamp::from(at)).finalize(k).unwrap()
    }

    fn e(ev: &Event, mark: &str) -> Vec<String> {
        t(&["e", &ev.id.to_hex(), "", mark])
    }

    fn texts(v: &[ConversationPost]) -> Vec<String> {
        v.iter().map(|p| p.row.as_ref().map_or(format!("{:?}", p.state), |r| r.content.clone())).collect()
    }

    /// 30 posts, each answering the one before; only every other names the first.
    fn chain(k: &Keys) -> Vec<Event> {
        let mut v = vec![say(k, 1, "0", 100, &[])];
        for i in 1..30u64 {
            let p = &v[i as usize - 1];
            let tags = if i == 1 { vec![e(p, "root")] } else if i % 2 == 0 { vec![e(&v[0], "root"), e(p, "reply")] } else { vec![t(&["e", &p.id.to_hex()])] };
            v.push(say(k, 1, &i.to_string(), 100 + i, &tags));
        }
        v
    }

    #[test]
    fn a_whole_conversation_comes_from_the_relay_and_closing_ends_every_request() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let posts = chain(&Keys::generate());
        let events: Shared<Event> = Arc::new(Mutex::new(posts.clone()));
        let (url, log) = relay(&rt, events);
        let en = engine("conv-relay");
        en.set_fallback_relays(vec![url]);
        en.clone().start();
        let hex = posts[15].id.to_hex();
        en.open_conversation(hex.clone());
        en.open_conversation(hex.clone());
        let n = |r: std::ops::Range<u32>| r.map(|i| i.to_string()).collect::<Vec<_>>();
        until("all of it", || {
            let c = en.conversation(hex.clone());
            texts(&c.above) == n(0..15) && texts(&c.replies) == n(16..30)
        });
        let c = en.conversation(hex.clone());
        assert_eq!(c.replies.iter().map(|p| p.depth).collect::<Vec<_>>(), (1..15).collect::<Vec<_>>());
        assert_eq!(c.replies[1].parent, Some(posts[16].id.to_hex()));
        assert!(c.replies.iter().all(|p| p.parent_author.is_some() || p.depth == 1));
        en.close_conversation(hex.clone());
        assert!(!en.conversation_version(hex.clone()).is_empty(), "still open on the other screen");
        en.close_conversation(hex.clone());
        assert!(en.conversation_version(hex).is_empty());
        let open = || {
            let log = log.lock().unwrap();
            let ids = |what: &str| log.iter().filter(|v| v[0] == what).map(|v| v[1].to_string()).collect::<HashSet<_>>();
            ids("REQ").difference(&ids("CLOSE")).filter(|i| i.starts_with("\"cv") || i.starts_with("\"q")).count()
        };
        until("closed", || open() == 0);
    }

    #[test]
    fn of_too_many_replies_the_oldest_stay() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let k = Keys::generate();
        let top = say(&k, 1, "top", 100, &[]);
        // more than a relay sends at once
        let mut v = vec![top.clone()];
        v.extend((0..560).map(|i| say(&k, 1, &i.to_string(), 101 + i, &[e(&top, "root")])));
        let (url, _) = relay(&rt, Arc::new(Mutex::new(v)));
        let en = engine("conv-many");
        en.set_fallback_relays(vec![url]);
        en.clone().start();
        let hex = top.id.to_hex();
        en.open_conversation(hex.clone());
        until("the oldest", || {
            let c = en.conversation(hex.clone());
            c.more_replies && texts(&c.replies) == (0..500).map(|i| i.to_string()).collect::<Vec<_>>()
        });
    }

    /// Opens a post with `replies` replies, and `others` newer events that name it, on a
    /// relay that sends `cap` events at most. Returns what is shown once all was asked.
    fn from_capped_relay(name: &str, cap: usize, replies: u64, others: u64) -> (Vec<String>, bool) {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let k = Keys::generate();
        let top = say(&k, 1, "top", 100, &[]);
        let mut v = vec![top.clone()];
        v.extend((0..replies).map(|i| say(&k, 1, &i.to_string(), 101 + i, &[e(&top, "root")])));
        // deletions by someone else: they count for the relay and change nothing here
        let other = Keys::generate();
        v.extend((0..others).map(|i| say(&other, 5, "", 101 + replies + i, &[e(&top, "")])));
        let (url, log) = relay_sending(&rt, Arc::new(Mutex::new(v)), cap);
        let en = engine(name);
        en.set_fallback_relays(vec![url]);
        en.clone().start();
        let hex = top.id.to_hex();
        en.open_conversation(hex.clone());
        // new replies are listened for once every answer is in
        until("all asked", || log.lock().unwrap().iter().any(|m| m[0] == "REQ" && m[1].as_str().is_some_and(|s| s.starts_with("cvl-"))));
        let c = en.conversation(hex);
        (texts(&c.replies), c.more_replies)
    }

    #[test]
    fn a_relay_that_sends_few_at_once_hides_no_replies() {
        let first = |n: u64| (0..n).map(|i| i.to_string()).collect::<Vec<_>>();
        assert!(from_capped_relay("conv-cap-more", 500, 520, 0) == (first(500), true));
        assert!(from_capped_relay("conv-cap-one", 500, 501, 0) == (first(500), true));
        assert!(from_capped_relay("conv-cap-full", 500, 500, 0) == (first(500), false), "these are all");
        assert!(from_capped_relay("conv-cap-low", 100, 520, 0) == (first(500), true));
        assert!(from_capped_relay("conv-cap-low-all", 100, 380, 0) == (first(380), false));
        // given up before the end: the live request brought these, there may be others
        assert_eq!(from_capped_relay("conv-cap-end", 60, 10, 800), (first(10), true));
    }

    #[test]
    fn a_post_nobody_has_is_said_to_be_missing_and_may_come_later() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let v = chain(&Keys::generate());
        // 4 names both the first post and the lost 3
        let events: Shared<Event> = Arc::new(Mutex::new(vec![v[0].clone(), v[4].clone(), v[5].clone()]));
        let (url, _) = relay(&rt, events);
        let en = engine("conv-gap");
        en.set_fallback_relays(vec![url]);
        en.clone().start();
        let hex = v[5].id.to_hex();
        en.open_conversation(hex.clone());
        until("gap", || texts(&en.conversation(hex.clone()).above) == ["0", "Missing", "4"]);
        // out of order, and with replies before the post they answer
        for i in [2, 7, 8, 1, 3, 6] {
            en.store.ingest_own_event(&v[i].as_json()).unwrap();
        }
        until("filled", || {
            let c = en.conversation(hex.clone());
            texts(&c.above) == ["0", "1", "2", "3", "4"] && texts(&c.replies) == ["6", "7", "8"]
        });
    }

    #[test]
    fn a_preview_does_not_tell_what_a_warned_post_hides() {
        let en = engine("quote-warned");
        let k = Keys::generate();
        let room = id(1);
        let place = t(&["e", &room, "", "root"]);
        let post = say(&k, 1, "the ending", 100, &[t(&["content-warning", "spoiler"])]);
        let bare = say(&k, 1, "the ending", 101, &[t(&["content-warning"])]);
        let chat = say(&k, 42, "the ending", 102, &[place.clone(), t(&["content-warning", "spoiler"])]);
        let answers = [say(&k, 1, "a", 103, &[e(&post, "root")]), say(&k, 1, "b", 104, &[e(&bare, "root")])];
        let chat_answer = say(&k, 42, "c", 105, &[place, e(&chat, "reply")]);
        for ev in [&post, &bare, &chat, &answers[0], &answers[1], &chat_answer] {
            en.store.ingest_own_event(&ev.as_json()).unwrap();
        }
        let shown = answers.map(|a| en.feed_rows(vec![en.store.note(&a.id.to_hex()).unwrap()]).remove(0).target_content.unwrap());
        assert_eq!(shown, ["⚠️ spoiler", "⚠️"]);
        let m = en.messages(room, 10, None).into_iter().find(|m| m.id == chat_answer.id.to_hex()).unwrap();
        assert!(m.reply_preview.unwrap().ends_with(": ⚠️ spoiler"));
    }

    #[test]
    fn a_reply_that_came_while_it_was_closed_changes_the_version() {
        let en = engine("conv-again");
        let k = Keys::generate();
        let top = say(&k, 1, "top", 100, &[]);
        let reply = say(&k, 1, "reply", 101, &[e(&top, "root")]);
        en.store.ingest_own_event(&top.as_json()).unwrap();
        let hex = top.id.to_hex();
        en.open_conversation(hex.clone());
        let before = en.conversation_version(hex.clone());
        en.close_conversation(hex.clone());
        en.store.ingest_own_event(&reply.as_json()).unwrap();
        en.open_conversation(hex.clone());
        assert_eq!(texts(&en.conversation(hex.clone()).replies), ["reply"]);
        assert_ne!(en.conversation_version(hex), before);
    }

    #[test]
    fn mutes_and_deletions_leave_the_rest_in_place() {
        let en = engine("conv-mute");
        let (a, b, c) = (Keys::generate(), Keys::generate(), Keys::generate());
        let top = say(&b, 1, "top", 100, &[]);
        let main = say(&a, 1, "main", 101, &[e(&top, "root")]);
        let r1 = say(&b, 1, "muted", 102, &[e(&top, "root"), e(&main, "reply")]);
        let r2 = say(&c, 1, "under it", 103, &[e(&top, "root"), e(&r1, "reply")]);
        let r3 = say(&c, 1, "deleted", 104, &[e(&main, "reply")]);
        let r4 = say(&a, 1, "under that", 105, &[e(&r3, "reply")]);
        for ev in [&top, &main, &r1, &r2, &r3, &r4] {
            en.store.ingest_own_event(&ev.as_json()).unwrap();
        }
        let hex = main.id.to_hex();
        en.open_conversation(hex.clone());
        let shown = || en.conversation(hex.clone());
        assert_eq!(texts(&shown().replies), ["muted", "under it", "deleted", "under that"]);
        let before = en.conversation_version(hex.clone());
        en.set_muted_local(hex_of(&b), true).unwrap();
        assert_ne!(en.conversation_version(hex.clone()), before);
        let now = shown();
        assert_eq!(texts(&now.replies), ["Muted", "under it", "deleted", "under that"]);
        assert_eq!((now.replies[1].depth, now.replies[1].parent_author.clone()), (2, None));
        assert_eq!((now.above[0].state, now.above[0].row.is_none()), (ConversationPostState::Muted, true));
        for (k, ev) in [(&c, &r3), (&b, &top)] {
            en.store.ingest_own_event(&event(k, 5, &[t(&["e", &ev.id.to_hex()])], 200).as_json()).unwrap();
        }
        until("deleted", || {
            let c = shown();
            texts(&c.replies) == ["Muted", "under it", "under that"] && texts(&c.above) == ["Missing"]
        });
    }

    #[test]
    fn statuses_are_asked_once_for_everyone_and_then_for_who_is_new() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let (a, b, c, d) = (Keys::generate(), Keys::generate(), Keys::generate(), Keys::generate());
        let now = Timestamp::now().as_secs();
        let top = say(&a, 1, "top", now - 90, &[]);
        let main = say(&b, 1, "main", now - 80, &[e(&top, "root")]);
        let answer = |k: &Keys, text: &str, at| say(k, 1, text, at, &[e(&top, "root"), e(&main, "reply")]);
        let status = |k: &Keys, d: &str, text: &str, more: &[Vec<String>]| say(k, 30315, text, now - 60, &[&[t(&["d", d])], more].concat());
        let events: Shared<Event> = Arc::new(Mutex::new(vec![
            top.clone(),
            main.clone(),
            answer(&c, "one", now - 70),
            answer(&c, "two", now - 69),
            status(&a, "general", "over", &[t(&["expiration", &(now - 10).to_string()])]),
            status(&b, "general", "at work", &[]),
            status(&b, "music", "Song - Band", &[t(&["expiration", &(now + 600).to_string()])]),
            status(&c, "general", "badword here", &[]),
            status(&d, "general", "new", &[]),
        ]));
        let (url, log) = relay(&rt, events.clone());
        let dir = std::env::temp_dir().join(format!("nosnya-conversation-status-{}", main.id.to_hex()));
        let en = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
        en.configure_cluster(false);
        en.set_fallback_relays(vec![url]);
        en.clone().start();
        until("connected", || en.connected_relays() == 1);
        let asked = || -> Vec<usize> {
            let of = |v: &serde_json::Value| (v[0] == "REQ" && v[2]["kinds"] == serde_json::json!([30315])).then(|| v[2]["authors"].as_array().unwrap().len());
            log.lock().unwrap().iter().filter_map(of).collect()
        };
        let id = main.id.to_hex();
        let all = || {
            let c = en.conversation(id.clone());
            let of = |v: &[ConversationPost]| v.iter().map(|p| p.row.as_ref().and_then(|r| r.status.clone())).collect::<Vec<_>>();
            (of(&c.above), c.status.clone(), of(&c.replies))
        };
        let some = |x: &str| Some(x.to_string());

        // off: neither asked nor shown
        en.open_conversation(id.clone());
        until("the posts", || all() == (vec![None], None, vec![None, None]));
        std::thread::sleep(Duration::from_millis(2500));
        assert!(asked().is_empty());

        en.set_feed_statuses(true);
        until("the statuses", || all() == (vec![None], some("♪ Song - Band"), vec![some("badword here"), some("badword here")]));
        assert_eq!(asked(), [3], "everyone in one request");
        let c = en.conversation(id.clone());
        assert_eq!(en.song_of_status(c.status_song.unwrap(), c.status.unwrap()).song, "Song - Band");
        assert!(c.replies.iter().all(|p| p.row.as_ref().unwrap().status_song.is_none()), "no songs");

        let before = en.conversation_version(id.clone());
        let late = answer(&d, "late", now - 1);
        events.lock().unwrap().push(late.clone());
        en.store.ingest_from(&format!("[\"EVENT\",\"x\",{}]", late.as_json()), "").unwrap();
        until("the status of who came later", || all().2.last() == Some(&some("new")));
        assert_ne!(en.conversation_version(id.clone()), before);
        assert_eq!(asked(), [3, 1], "only who is new");

        en.set_muted_local(hex_of(&b), true).unwrap();
        assert_eq!(all().1, None, "a muted person");
        en.set_muted_local(hex_of(&b), false).unwrap();

        // opened again soon: known, not asked
        en.close_conversation(id.clone());
        en.open_conversation(id.clone());
        assert_eq!(all().1, some("♪ Song - Band"));
        std::thread::sleep(Duration::from_millis(3000));
        assert_eq!(asked(), [3, 1]);

        en.set_feed_statuses(false);
        assert_eq!(all(), (vec![None], None, vec![None, None, None]));
        en.close_conversation(id.clone());
        drop(en);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
