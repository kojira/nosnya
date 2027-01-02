//! The pictures and videos of a timeline or a profile, without the posts around them.
//! What the device has is shown first, without waiting for a relay (`stored`). Then the
//! relays are asked from the newest down (`load`): few posts have media, so a page goes on
//! until it has enough or reaches a limit. What they have answered for (`history.rs`) has
//! no holes; `State::sure` says how far down that is, and only there the list can end.
//! What belongs above the last post on screen waits until it is asked for.
use super::*;
use crate::content::Segment;
use crate::store::FeedNote;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// how often one page asks the relays for older posts
const MAX_ASKS: u32 = 8;
/// how many stored posts one page reads
const MAX_READ: usize = 4000;
/// stored posts read at once
const STEP: u32 = 200;
/// and when that many are of one second
const MOST_OF_A_SECOND: u32 = 5000;
/// the newest posts looked through for new ones
const HEAD: usize = 200;
/// posts from slightly fast clocks are shown too
const AHEAD: u64 = 60;
/// reposts remembered whose original did not come
const MAX_WAITING: usize = 500;
/// posts checked with other relays at once
const RECHECK: u32 = 30;
const ORIGINALS: Duration = Duration::from_secs(5);

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct MediaFile {
    pub url: String,
    pub video: bool,
}

/// One post with pictures or videos. For a repost it is the original.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct MediaPost {
    pub id: String,
    pub pubkey: String,
    pub author: String,
    /// in the order of the post, never empty
    pub files: Vec<MediaFile>,
    /// NIP-36 `content-warning` reason ("" when the tag has none)
    pub content_warning: Option<String>,
}

/// How `MediaFeed::load` ended.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq)]
pub enum MediaLoad {
    /// a page was added
    More,
    /// it read and asked as much as one page may; there may be more
    Paused,
    /// that was all
    End,
    /// no relay answered
    NoAnswer,
    /// not connected: there may be more, also in between
    Offline,
}

#[derive(Clone)]
struct Row {
    /// the post or repost in the feed
    source: String,
    source_author: String,
    /// when that was posted
    at: u64,
    post: MediaPost,
}

#[derive(Default)]
struct State {
    /// newest first
    rows: Vec<Row>,
    /// they belong above what is being looked at
    newer: Vec<Row>,
    /// the stored posts from here on were read; the next ones are before it (exclusive)
    cursor: u64,
    /// from here on the relays answered too; between `cursor` and this there may be holes
    sure: u64,
    /// the relays answered for everything from `sure` up to here
    top: u64,
    /// when the last post on screen was posted
    looking_at: Option<u64>,
    /// reposts whose original is not here
    waiting: Vec<FeedNote>,
    /// too much was missed to add it on top: starts again when asked for newer ones
    behind: bool,
    relays: u64,
    /// whose posts these are: changes with who is followed
    filter: String,
    version: String,
    mutes: u64,
    deletions: u64,
    names: u64,
    /// changes when the list starts again or has to be checked again
    run: u64,
}

/// Stored posts, newest first, whole seconds only.
struct Stretch {
    notes: Vec<FeedNote>,
    /// all of them from here on (inclusive) were read
    reached: u64,
}

/// Does nothing by itself: the app calls it while the list is on screen, off the main thread.
#[derive(uniffi::Object)]
pub struct MediaFeed {
    engine: Arc<Engine>,
    name: String,
    state: Mutex<State>,
    /// one page at a time
    loading: Mutex<()>,
    closed: AtomicBool,
    changes: AtomicU64,
}

/// The pictures and videos the post list shows in a post itself (not in what it quotes).
fn files_of(segments: &[Segment]) -> Vec<MediaFile> {
    segments
        .iter()
        .filter_map(|s| match s {
            Segment::Image { url } => Some(MediaFile { url: url.clone(), video: false }),
            Segment::Video { url } => Some(MediaFile { url: url.clone(), video: true }),
            _ => None,
        })
        .collect()
}

fn is_repost(n: &FeedNote) -> bool {
    matches!(n.kind, 6 | 16)
}

fn present() -> u64 {
    Timestamp::now().as_secs() + 1
}

#[uniffi::export]
impl Engine {
    /// The media of a feed: "home", "global" or "user:<pubkey>".
    pub fn media_feed(self: Arc<Self>, name: String) -> Arc<MediaFeed> {
        let feed = MediaFeed { engine: self, name, state: Default::default(), loading: Default::default(), closed: AtomicBool::new(false), changes: AtomicU64::new(0) };
        feed.start_again(&mut feed.state.lock().unwrap());
        Arc::new(feed)
    }
}

#[uniffi::export]
impl MediaFeed {
    /// What to show, newest first.
    pub fn posts(&self) -> Vec<MediaPost> {
        self.state.lock().unwrap().rows.iter().map(|r| r.post.clone()).collect()
    }

    /// Another number whenever `posts` or `newer` may have changed.
    pub fn changes(&self) -> u64 {
        self.changes.load(Ordering::Acquire)
    }

    /// How many newer ones wait for `show_newer` (at least that many).
    pub fn newer(&self) -> u32 {
        let s = self.state.lock().unwrap();
        (s.newer.len() as u32).max(s.behind as u32)
    }

    /// Add `want` older ones from the device alone. Never waits for a relay.
    pub fn stored(&self, want: u32) {
        let (mut read, mut got) = (0, 0);
        while got < want as usize && read < MAX_READ && !self.closed.load(Ordering::Acquire) {
            let (run, cursor) = {
                let s = self.state.lock().unwrap();
                (s.run, s.cursor)
            };
            if cursor == 0 {
                return;
            }
            let Some(stretch) = self.stretch(cursor, 0) else { return };
            read += stretch.notes.len();
            let found = self.rows_of(stretch.notes);
            let mut s = self.state.lock().unwrap();
            if s.run != run {
                return;
            }
            s.cursor = s.cursor.min(stretch.reached);
            got += self.add(&mut s, found);
        }
    }

    /// Ask the relays, from the newest down, until `want` more posts are known to have
    /// nothing missing between them or a limit is reached. Blocks; `posts` grows meanwhile.
    pub fn load(&self, want: u32) -> MediaLoad {
        let _one = self.loading.lock().unwrap();
        let e = &self.engine;
        if e.feed_filter(&self.name).is_none() {
            return MediaLoad::End;
        }
        let present = present();
        let ahead = {
            let mut s = self.state.lock().unwrap();
            self.check_source(&mut s);
            self.check_answers(&mut s);
            s.rows.iter().filter(|r| r.at < s.sure).count()
        };
        self.stored(want.saturating_sub(ahead as u32));
        let (mut asks, mut read, mut got) = (0, 0, 0);
        loop {
            if self.closed.load(Ordering::Acquire) {
                return MediaLoad::Paused;
            }
            let (run, sure) = {
                let s = self.state.lock().unwrap();
                (s.run, s.sure)
            };
            if sure == 0 {
                return MediaLoad::End;
            }
            if got >= want as usize {
                return MediaLoad::More;
            }
            if read >= MAX_READ {
                return MediaLoad::Paused;
            }
            let before = sure.min(present);
            let floor = e.history_covered(self.name.clone(), before);
            if floor >= before {
                if asks >= MAX_ASKS {
                    return MediaLoad::Paused;
                }
                asks += 1;
                if e.load_history(self.name.clone(), before) {
                    continue;
                }
                return if e.connected_relays() > 0 { MediaLoad::NoAnswer } else { MediaLoad::Offline };
            }
            let Some(stretch) = self.stretch(sure, floor) else { return MediaLoad::NoAnswer };
            read += stretch.notes.len();
            self.fetch_originals(&stretch.notes);
            let found = self.rows_of(stretch.notes);
            let mut s = self.state.lock().unwrap();
            if s.run != run {
                continue;
            }
            got += found.0.len();
            s.sure = stretch.reached;
            s.cursor = s.cursor.min(s.sure);
            s.top = s.top.max(before);
            self.add(&mut s, found);
        }
    }

    /// Whether the list is still known to be complete down to its end. After `catch_up` it
    /// may not be any more: `load` has to go on then.
    pub fn ended(&self) -> bool {
        self.state.lock().unwrap().sure == 0
    }

    /// The last post on screen: what belongs above it waits, so that nothing on screen
    /// moves. None (the screen is not full): everything goes to its place. True when
    /// `posts` or `newer` changed.
    pub fn looking_at(&self, last: Option<String>) -> bool {
        let mut s = self.state.lock().unwrap();
        s.looking_at = last.and_then(|id| s.rows.iter().find(|r| r.post.id == id).map(|r| r.at));
        let Some(at) = s.looking_at else { return false };
        // scrolled up past their place: it is below the screen now
        let (place, newer): (Vec<Row>, Vec<Row>) = std::mem::take(&mut s.newer).into_iter().partition(|r| r.at < at);
        s.newer = newer;
        let moved = !place.is_empty();
        put_in(&mut s.rows, place);
        if moved {
            self.changed();
        }
        moved
    }

    /// Something changed in the core: take out what was deleted or muted, look for newer
    /// ones and late names. True when `posts` or `newer` changed.
    pub fn refresh(&self) -> bool {
        self.look(false)
    }

    /// The app was away, or other relays are in use: ask for what came meanwhile. Blocks.
    /// True when `posts` or `newer` changed.
    pub fn catch_up(&self) -> bool {
        let e = &self.engine;
        let top = {
            let mut s = self.state.lock().unwrap();
            if self.check_source(&mut s) {
                drop(s);
                self.load(RECHECK);
                return true;
            }
            self.check_answers(&mut s);
            s.top
        };
        // (nothing was loaded yet)
        if top == 0 || e.feed_filter(&self.name).is_none() {
            return false;
        }
        let present = present();
        for _ in 0..MAX_ASKS {
            let floor = e.history_covered(self.name.clone(), present);
            if floor <= top {
                let changed = self.look(true);
                let mut s = self.state.lock().unwrap();
                s.top = s.top.max(present);
                return changed;
            }
            if self.closed.load(Ordering::Acquire) || !e.load_history(self.name.clone(), floor) {
                return self.look(false);
            }
        }
        self.state.lock().unwrap().behind = true;
        self.changed();
        true
    }

    /// Put the newer ones in their place. False: the list starts again, and `load` has to
    /// be called.
    pub fn show_newer(&self) -> bool {
        let mut s = self.state.lock().unwrap();
        if s.behind {
            self.start_again(&mut s);
            return false;
        }
        let newer = std::mem::take(&mut s.newer);
        put_in(&mut s.rows, newer);
        self.changed();
        true
    }

    /// The list left the screen: a page being loaded ends soon.
    pub fn leave(&self) {
        self.closed.store(true, Ordering::Release);
    }

    /// It is on screen again.
    pub fn reopen(&self) {
        self.closed.store(false, Ordering::Release);
    }
}

/// Newest first, each post once: at its newest place.
fn put_in(rows: &mut Vec<Row>, more: Vec<Row>) {
    rows.extend(more);
    rows.sort_by_key(|r| std::cmp::Reverse(r.at));
    let mut shown = HashSet::new();
    rows.retain(|r| shown.insert(r.post.id.clone()));
}

impl MediaFeed {
    fn changed(&self) {
        self.changes.fetch_add(1, Ordering::AcqRel);
    }

    fn start_again(&self, s: &mut State) {
        let g = |a: &std::sync::atomic::AtomicU64| a.load(Ordering::Acquire);
        let e = &self.engine;
        *s = State {
            cursor: present() + AHEAD,
            sure: present() + AHEAD,
            relays: e.relays_version(),
            filter: self.filter(),
            mutes: g(&e.mute_gen),
            deletions: g(&e.del_gen),
            names: g(&e.meta_gen),
            run: s.run + 1,
            ..Default::default()
        };
        self.changed();
    }

    fn filter(&self) -> String {
        self.engine.feed_filter(&self.name).map(|f| f.to_string()).unwrap_or_default()
    }

    /// Other relays are in use: they may have more anywhere, so all is checked again.
    /// Someone else is followed: another list.
    fn check_source(&self, s: &mut State) -> bool {
        if s.filter != self.filter() {
            self.start_again(s);
            return true;
        }
        let relays = self.engine.relays_version();
        let other = s.relays != relays;
        if other {
            (s.relays, s.sure, s.top) = (relays, present() + AHEAD, 0);
            s.run += 1;
        }
        other
    }

    /// Some answers do not count any more (too old, posts were deleted, a relay is back that
    /// was not asked): from the first hole down all is checked again.
    fn check_answers(&self, s: &mut State) {
        if s.top == 0 {
            return;
        }
        let floor = self.engine.history_covered(self.name.clone(), s.top);
        if floor > s.sure {
            s.sure = floor;
            s.run += 1;
        }
    }

    /// Put in what was read. One that is there already stays where it is.
    fn add(&self, s: &mut State, (found, waiting): (Vec<Row>, Vec<FeedNote>)) -> usize {
        let known: HashSet<&String> = s.rows.iter().chain(&s.newer).map(|r| &r.post.id).collect();
        let found: Vec<Row> = found.into_iter().filter(|r| !known.contains(&r.post.id)).collect();
        for n in waiting {
            if s.waiting.len() < MAX_WAITING && !s.waiting.iter().any(|w| w.id == n.id) {
                s.waiting.push(n);
            }
        }
        if found.is_empty() {
            return 0;
        }
        let (above, place): (Vec<Row>, Vec<Row>) = found.into_iter().partition(|r| s.looking_at.is_some_and(|at| r.at >= at));
        let had = s.rows.len() + s.newer.len();
        put_in(&mut s.rows, place);
        put_in(&mut s.newer, above);
        self.changed();
        self.engine.dirty.store(true, Ordering::Release);
        s.rows.len() + s.newer.len() - had
    }

    /// The newest stored posts before `before`, not below `floor`. None: they cannot be read.
    fn stretch(&self, before: u64, floor: u64) -> Option<Stretch> {
        let base = self.engine.feed_filter(&self.name)?;
        let mut ask = STEP;
        loop {
            let mut notes = self.engine.store.feed(&base, ask, Some(before)).ok()?;
            let all = notes.len() < ask as usize;
            let oldest = notes.first().map_or(0, |n| n.created_at);
            notes.retain(|n| n.created_at < before && n.created_at >= floor);
            notes.reverse();
            if all || oldest < floor {
                return Some(Stretch { notes, reached: floor });
            }
            // the oldest second may be cut: it is left for the next time
            if notes.iter().any(|n| n.created_at > oldest) {
                notes.retain(|n| n.created_at > oldest);
                return Some(Stretch { notes, reached: oldest + 1 });
            }
            if ask >= MOST_OF_A_SECOND {
                return Some(Stretch { notes, reached: oldest.min(before.saturating_sub(1)) });
            }
            ask = MOST_OF_A_SECOND;
        }
    }

    /// Reposts say nothing about their media: the originals are fetched with the page, so
    /// that they do not come in later between the ones being looked at.
    fn fetch_originals(&self, notes: &[FeedNote]) {
        let e = &self.engine;
        let mut ids: Vec<String> = notes.iter().filter(|n| is_repost(n)).filter_map(|n| last_e(&n.tags)).filter(|id| id.len() == 64 && !e.store.has_note(id)).collect();
        ids.sort();
        ids.dedup();
        if ids.is_empty() {
            return;
        }
        let filters: Vec<String> = ids
            .chunks(150)
            .flat_map(|c| [serde_json::json!({"ids": c}).to_string(), serde_json::json!({"kinds": [5], "#e": c}).to_string()])
            .collect();
        let answers = e.rt.block_on(e.pool.query_pages_until(&filters, ORIGINALS, || self.closed.load(Ordering::Acquire)));
        e.wait_stored(&answers);
    }

    /// The posts of these with media, by the rules of the post list (muted, deleted…), and
    /// the reposts whose original is not here.
    fn rows_of(&self, notes: Vec<FeedNote>) -> (Vec<Row>, Vec<FeedNote>) {
        let e = &self.engine;
        let has_media = |n: &FeedNote| !files_of(&crate::content::parse(&n.content, &n.tags)).is_empty();
        let (mut with, mut waiting) = (vec![], vec![]);
        // (only those with media go on: making a row asks for names and more)
        for n in notes {
            if !is_repost(&n) {
                if has_media(&n) {
                    with.push(n);
                }
                continue;
            }
            match last_e(&n.tags).map(|id| e.store.note(&id)) {
                Some(Some(original)) if has_media(&original) => with.push(n),
                Some(None) => waiting.push(n),
                _ => {}
            }
        }
        let rows = e
            .feed_rows_any(with)
            .into_iter()
            .filter_map(|r| {
                let post = match r.reposted {
                    Some(o) => MediaPost { files: files_of(&o.segments), id: o.id, pubkey: o.pubkey, author: o.author, content_warning: o.content_warning.or(r.content_warning) },
                    None => MediaPost { files: files_of(&r.segments), id: r.id.clone(), pubkey: r.pubkey.clone(), author: r.author, content_warning: r.content_warning },
                };
                (!post.files.is_empty()).then_some(Row { source: r.id, source_author: r.pubkey, at: r.created_at, post })
            })
            .collect();
        (rows, waiting)
    }

    /// `all`: everything since the last answers of the relays, not only the newest posts.
    fn look(&self, all: bool) -> bool {
        let e = &self.engine;
        let g = |a: &std::sync::atomic::AtomicU64| a.load(Ordering::Acquire);
        let (mutes, deletions, names) = (g(&e.mute_gen), g(&e.del_gen), g(&e.meta_gen));
        let mut version = e.feed_version(self.name.clone());
        let mut s = self.state.lock().unwrap();
        // (nothing was read yet)
        if s.cursor > present() {
            return false;
        }
        if !s.waiting.is_empty() {
            version += &format!("/{}", g(&e.note_gen));
        }
        if version == s.version && !all {
            return false;
        }
        s.version = version;
        let (rows_before, newer_before) = (s.rows.iter().map(|r| r.post.clone()).collect::<Vec<_>>(), s.newer.len());
        if s.mutes != mutes {
            s.mutes = mutes;
            self.read_again(&mut s);
        }
        if s.deletions != deletions {
            s.deletions = deletions;
            let here = |r: &Row| !e.is_deleted(&r.source, &r.source_author) && (r.source == r.post.id || !e.is_deleted(&r.post.id, &r.post.pubkey));
            s.rows.retain(here);
            s.newer.retain(here);
        }
        self.find_newer(&mut s, all);
        if s.names != names {
            s.names = names;
            let mut known: HashMap<String, String> = HashMap::new();
            for r in &mut s.rows {
                r.post.author = known.entry(r.post.pubkey.clone()).or_insert_with_key(|p| e.name_of(p)).clone();
            }
        }
        let changed = s.newer.len() != newer_before || s.rows.len() != rows_before.len() || s.rows.iter().zip(&rows_before).any(|(r, b)| r.post != *b);
        if changed {
            self.changed();
        }
        changed
    }

    /// Something was muted or is not any more: the stored posts once more, as far as they were read.
    fn read_again(&self, s: &mut State) {
        let newest = s.rows.first().map(|r| r.at);
        let (mut before, mut rows, mut waiting) = (present() + AHEAD, vec![], vec![]);
        while before > s.cursor {
            let Some(stretch) = self.stretch(before, s.cursor) else { return };
            before = stretch.reached;
            let (r, w) = self.rows_of(stretch.notes);
            put_in(&mut rows, r);
            waiting.extend(w);
        }
        // what was not shown yet stays so
        let waits: HashSet<String> = s.newer.iter().map(|r| r.post.id.clone()).collect();
        let (newer, shown) = rows.into_iter().partition(|r| waits.contains(&r.post.id) || newest.is_some_and(|n| r.at > n));
        waiting.truncate(MAX_WAITING);
        (s.rows, s.newer, s.waiting) = (shown, newer, waiting);
    }

    fn find_newer(&self, s: &mut State, all: bool) {
        let e = &self.engine;
        let mut found = vec![];
        let (come, waiting): (Vec<FeedNote>, Vec<FeedNote>) =
            std::mem::take(&mut s.waiting).into_iter().partition(|n| last_e(&n.tags).is_some_and(|id| e.store.has_note(&id)));
        s.waiting = waiting;
        found.extend(self.rows_of(come).0);
        let (mut before, mut read) = (present() + AHEAD, 0);
        while before > s.cursor && (read < HEAD || (all && before > s.top)) {
            let Some(stretch) = self.stretch(before, s.cursor) else { break };
            before = stretch.reached;
            read += stretch.notes.len();
            let (rows, waiting) = self.rows_of(stretch.notes);
            found.extend(rows);
            for w in waiting {
                if s.waiting.len() < MAX_WAITING && !s.waiting.iter().any(|n| n.id == w.id) {
                    // (asked for once, with others)
                    e.ask_original(&w);
                    s.waiting.push(w);
                }
            }
        }
        let mut known: HashSet<String> = s.rows.iter().chain(&s.newer).map(|r| r.post.id.clone()).collect();
        s.newer.extend(found.into_iter().filter(|r| known.insert(r.post.id.clone())));
    }
}

impl Engine {
    /// Ask our relays for what a repost that just arrived is about.
    fn ask_original(&self, repost: &FeedNote) {
        let Some(id) = last_e(&repost.tags).filter(|id| id.len() == 64) else { return };
        if self.asked_notes.lock().unwrap().insert(id.clone()) {
            self.pool.request_once("tgt", &[serde_json::json!({"ids": [id]}).to_string(), serde_json::json!({"kinds": [5], "#e": [id]}).to_string()]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::badges::tests::{engine, hex_of, t};
    use super::super::profile_refresh::tests::{relay, until, Shared};
    use super::*;

    const PAST: u64 = 1_700_000_000;

    fn say(k: &Keys, kind: u16, text: &str, at: u64, tags: &[Vec<String>]) -> Event {
        let tags: Vec<Tag> = tags.iter().map(|t| Tag::parse(t.iter().map(String::as_str)).unwrap()).collect();
        EventBuilder::new(Kind::from(kind), text).tags(tags).custom_created_at(Timestamp::from(at)).finalize(k).unwrap()
    }

    fn photo(k: &Keys, name: &str, at: u64) -> Event {
        say(k, 1, &format!("https://m.example/{name}.jpg"), at, &[])
    }

    fn repost(k: &Keys, of: &Event, at: u64) -> Event {
        say(k, 6, "", at, &[t(&["e", &of.id.to_hex()]), t(&["p", &of.pubkey.to_hex()])])
    }

    fn put(e: &Engine, events: &[&Event]) {
        for ev in events {
            e.store.ingest_own_event(&ev.as_json()).unwrap();
        }
    }

    fn user(k: &Keys) -> String {
        format!("user:{}", hex_of(k))
    }

    /// the first file of each post, without its address
    fn names(f: &MediaFeed) -> Vec<String> {
        f.posts().iter().map(|p| p.files[0].url.trim_start_matches("https://m.example/").split('.').next().unwrap().to_owned()).collect()
    }

    fn url(file: &str, video: bool) -> MediaFile {
        MediaFile { url: format!("https://m.example/{file}"), video }
    }

    /// An engine connected to a relay that has `events`.
    fn online(tag: &str, events: Vec<Event>) -> (tokio::runtime::Runtime, Arc<Engine>, Shared<Event>, Shared<serde_json::Value>) {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let events: Shared<Event> = Arc::new(Mutex::new(events));
        let (url, log) = relay(&rt, events.clone());
        let e = engine(tag);
        e.set_fallback_relays(vec![url]);
        e.clone().start();
        until("connected", || e.connected_relays() == 1);
        (rt, e, events, log)
    }

    fn pages_asked(log: &Shared<serde_json::Value>) -> usize {
        log.lock().unwrap().iter().filter(|v| v[0] == "REQ" && v[2]["until"].is_u64()).count()
    }

    #[test]
    fn only_pictures_and_videos_of_the_post_itself() {
        let e = engine("media-what");
        let (who, other) = (Keys::generate(), Keys::generate());
        let quoted = photo(&other, "quoted", PAST);
        let quote = format!("look nostr:{}", Nip19Event::new(quoted.id).to_bech32().unwrap());
        let several = say(&who, 1, "a https://m.example/a.mp4 b https://m.example/b.png", PAST + 9, &[t(&["content-warning", "spider"])]);
        put(&e, &[
            &quoted,
            &say(&who, 1, &quote, PAST + 1, &[]),
            &say(&who, 1, "words", PAST + 2, &[]),
            &say(&who, 1, "https://www.youtube.com/watch?v=x https://m.example/page", PAST + 3, &[]),
            &say(&who, 1, ":cat:", PAST + 4, &[t(&["emoji", "cat", "https://m.example/cat.png"])]),
            &say(&who, 20, "https://m.example/kind20.jpg", PAST + 5, &[]),
            &say(&who, 1068, "which? https://m.example/poll.webp", PAST + 6, &[]),
            &several,
        ]);
        let f = e.clone().media_feed(user(&who));
        f.stored(10);
        let posts = f.posts();
        assert_eq!(names(&f), ["a", "poll"]);
        assert_eq!(posts[0].files, [url("a.mp4", true), url("b.png", false)]);
        assert_eq!((posts[0].id.clone(), posts[0].content_warning.as_deref()), (several.id.to_hex(), Some("spider")));
        // nobody logged in: no home
        assert_eq!(e.clone().media_feed("home".into()).load(10), MediaLoad::End);
    }

    #[test]
    fn a_reposted_post_comes_once_and_as_the_original() {
        let e = engine("media-repost");
        let (who, other) = (Keys::generate(), Keys::generate());
        let (a, b, gone) = (photo(&other, "a", PAST), photo(&who, "b", PAST + 1), photo(&other, "gone", PAST + 2));
        put(&e, &[&a, &b, &gone, &repost(&who, &a, PAST + 10), &repost(&who, &a, PAST + 11), &repost(&who, &b, PAST + 12), &repost(&who, &gone, PAST + 13)]);
        put(&e, &[&say(&other, 5, "", PAST + 20, &[t(&["e", &gone.id.to_hex()])])]);
        let f = e.clone().media_feed(user(&who));
        f.stored(10);
        assert_eq!(names(&f), ["b", "a"]);
        assert_eq!((f.posts()[1].id.clone(), f.posts()[1].pubkey.clone()), (a.id.to_hex(), hex_of(&other)));
        // in all posts, where each is there itself too
        let f = e.clone().media_feed("global".into());
        f.stored(10);
        assert_eq!(names(&f), ["b", "a"]);
    }

    #[test]
    fn muted_and_deleted_ones_go_and_unmuted_ones_return() {
        let e = engine("media-mute");
        let (a, b) = (Keys::generate(), Keys::generate());
        let (by_a, by_b) = (photo(&a, "a", PAST), photo(&b, "b", PAST + 1));
        let by_word = say(&b, 1, "spoiler https://m.example/c.jpg", PAST + 2, &[]);
        put(&e, &[&by_a, &by_b, &by_word, &repost(&b, &by_a, PAST + 3)]);
        let f = e.clone().media_feed("global".into());
        f.stored(10);
        assert_eq!(names(&f), ["a", "c", "b"]);
        f.refresh();
        let changes = f.changes();
        assert!(!f.refresh(), "nothing changed");
        assert_eq!(f.changes(), changes);
        e.set_muted_local(hex_of(&a), true).unwrap();
        e.set_muted_word_local("spoiler".into(), true).unwrap();
        assert!(f.refresh());
        assert_eq!(names(&f), ["b"]);
        e.set_muted_local(hex_of(&a), false).unwrap();
        e.set_muted_word_local("spoiler".into(), false).unwrap();
        assert!(f.refresh());
        f.show_newer();
        assert_eq!(names(&f), ["a", "c", "b"]);
        e.clone().start();
        put(&e, &[&say(&b, 5, "", PAST + 9, &[t(&["e", &by_b.id.to_hex()])])]);
        until("deleted", || {
            f.refresh();
            names(&f) == ["a", "c"]
        });
    }

    #[test]
    fn pages_go_on_without_holes_through_posts_without_media() {
        let who = Keys::generate();
        // every 40th post has a picture, three posts a second
        let all: Vec<Event> = (0..1500)
            .map(|i| {
                let at = PAST - i / 3;
                if i % 40 == 7 { photo(&who, &format!("p{i}"), at) } else { say(&who, 1, &format!("n{i}"), at, &[]) }
            })
            .collect();
        let (_rt, e, _, log) = online("media-pages", all.clone());
        // one in the middle is on the device already: it must not hide that others are missing
        put(&e, &[&all[807]]);
        let f = e.clone().media_feed(user(&who));
        assert_eq!(pages_asked(&log), 0, "nothing is asked before the list is opened");
        let want: Vec<String> = (0..1500).filter(|i| i % 40 == 7).map(|i| format!("p{i}")).collect();
        assert_eq!(f.load(5), MediaLoad::More);
        let first = names(&f);
        assert!(first.len() >= 5 && first.len() < want.len());
        let mut last = MediaLoad::More;
        for _ in 0..20 {
            let had = names(&f);
            last = f.load(5);
            let now = names(&f);
            assert!(now.iter().filter(|n| had.contains(n)).eq(&had), "what is shown stays in its order");
            if last == MediaLoad::End {
                break;
            }
        }
        assert_eq!(last, MediaLoad::End);
        // (those of one second may come in any order)
        let sorted = |mut v: Vec<String>| {
            v.sort();
            v
        };
        assert_eq!(sorted(names(&f)), sorted(want));
        assert!(log.lock().unwrap().iter().all(|v| v.to_string().len() < 128 * 1024));
    }

    #[test]
    fn following_someone_else_changes_the_list() {
        let (me, a) = (Keys::generate(), Keys::generate());
        let list = say(&me, 3, "", PAST, &[t(&["p", &hex_of(&a)])]);
        let (_rt, e, events, _) = online("media-follow", vec![photo(&a, "a", PAST), photo(&me, "mine", PAST - 1)]);
        e.login(me.secret_key().to_secret_hex()).unwrap();
        let f = e.clone().media_feed("home".into());
        assert_eq!(f.load(5), MediaLoad::End);
        assert_eq!(names(&f), ["mine"]);
        assert!(!f.catch_up());
        events.lock().unwrap().push(list.clone());
        put(&e, &[&list]);
        until("followed", || e.store.follows(&hex_of(&me)).len() == 1);
        assert!(f.catch_up());
        assert_eq!(names(&f), ["a", "mine"]);
    }

    #[test]
    fn a_page_stops_at_its_limit_and_goes_on_when_asked() {
        let who = Keys::generate();
        let mut all: Vec<Event> = (0..2500).map(|i| say(&who, 1, &format!("n{i}"), PAST - i, &[])).collect();
        all.push(photo(&who, "old", PAST - 5000));
        let (_rt, e, _, log) = online("media-limit", all);
        let f = e.clone().media_feed(user(&who));
        assert_eq!(f.load(5), MediaLoad::Paused);
        assert_eq!(pages_asked(&log), MAX_ASKS as usize);
        assert!(names(&f).is_empty());
        assert_eq!(f.load(5), MediaLoad::End);
        assert_eq!(names(&f), ["old"]);
        // closed: asks nothing
        let f = e.clone().media_feed("global".into());
        f.leave();
        let asked = pages_asked(&log);
        assert_eq!(f.load(5), MediaLoad::Paused);
        assert_eq!(pages_asked(&log), asked);
    }

    #[test]
    fn newer_ones_wait_and_an_unknown_original_is_fetched() {
        let (who, other) = (Keys::generate(), Keys::generate());
        let original = photo(&other, "original", PAST - 100);
        let (_rt, e, events, _) = online("media-newer", vec![photo(&who, "a", PAST), original.clone(), repost(&who, &original, PAST + 1)]);
        let f = e.clone().media_feed(user(&who));
        assert_eq!(f.load(5), MediaLoad::End);
        assert_eq!(names(&f), ["original", "a"]);
        let now = Timestamp::now().as_secs();
        put(&e, &[&photo(&who, "b", now), &say(&who, 1, "words", now, &[]), &photo(&who, "late", PAST - 1)]);
        assert!(f.refresh());
        assert_eq!((names(&f), f.newer()), (vec!["original".to_owned(), "a".into()], 2));
        assert!(f.show_newer());
        assert_eq!((names(&f), f.newer()), (vec!["b".to_owned(), "original".into(), "a".into(), "late".into()], 0));
        // posted while the app was away: what the relays answered ends a while ago
        e.forget_history();
        f.state.lock().unwrap().top = now - 100;
        events.lock().unwrap().push(photo(&who, "away", now));
        assert!(f.catch_up());
        assert_eq!(f.newer(), 1);
        assert!(f.show_newer());
        assert_eq!(names(&f).len(), 5);
    }

    #[test]
    fn holes_left_offline_are_filled_later() {
        let who = Keys::generate();
        let all: Vec<Event> = (0..6).map(|i| photo(&who, &format!("p{i}"), PAST - i)).collect();
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let (url, _) = relay(&rt, Arc::new(Mutex::new(all.clone())));
        let e = engine("media-offline");
        put(&e, &[&all[1], &all[4]]);
        let f = e.clone().media_feed(user(&who));
        f.stored(5);
        assert_eq!(names(&f), ["p1", "p4"]);
        // the whole screen is looked at: what is missing waits
        f.looking_at(Some(f.posts()[1].id.clone()));
        e.set_fallback_relays(vec![url]);
        e.clone().start();
        until("connected", || e.connected_relays() == 1);
        assert_eq!(f.load(50), MediaLoad::End);
        assert_eq!((names(&f), f.newer()), (vec!["p1".to_owned(), "p4".into(), "p5".into()], 3));
        // scrolled up: their place is below the screen
        assert!(f.looking_at(Some(f.posts()[0].id.clone())));
        assert_eq!((names(&f), f.newer()), (vec!["p1".to_owned(), "p2".into(), "p3".into(), "p4".into(), "p5".into()], 1));
        assert!(f.show_newer());
        assert_eq!(names(&f), ["p0", "p1", "p2", "p3", "p4", "p5"]);
    }

    #[test]
    fn stored_ones_are_there_while_a_relay_says_nothing() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let asked = Arc::new(AtomicBool::new(false));
        let heard = asked.clone();
        // takes every question and never answers
        rt.spawn(async move {
            use futures_util::StreamExt;
            while let Ok((tcp, _)) = listener.accept().await {
                let heard = heard.clone();
                tokio::spawn(async move {
                    let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
                    while let Some(Ok(m)) = ws.next().await {
                        if m.to_string().contains("\"until\"") {
                            heard.store(true, Ordering::Release);
                        }
                    }
                });
            }
        });
        let e = engine("media-silent");
        let who = Keys::generate();
        put(&e, &[&photo(&who, "a", PAST), &photo(&who, "b", PAST - 1)]);
        e.set_fallback_relays(vec![url]);
        e.clone().start();
        until("connected", || e.connected_relays() == 1);
        let f = e.clone().media_feed(user(&who));
        f.stored(5);
        assert_eq!(names(&f), ["a", "b"]);
        assert!(!asked.load(Ordering::Acquire), "nothing was asked for them");
        let f = e.clone().media_feed(user(&who));
        let g = f.clone();
        let check = std::thread::spawn(move || g.load(5));
        until("asked", || asked.load(Ordering::Acquire));
        // the question is still open
        assert!(!check.is_finished());
        assert_eq!(names(&f), ["a", "b"]);
        // not the end: there may be more
        assert_eq!(check.join().unwrap(), MediaLoad::NoAnswer);
    }

    #[test]
    fn a_second_with_very_many_posts_does_not_hold_it_up() {
        let e = engine("media-second");
        let who = Keys::generate();
        let many: Vec<Event> = (0..225).map(|i| if i % 9 == 0 { photo(&who, &format!("p{i}"), PAST) } else { say(&who, 1, &format!("n{i}"), PAST, &[]) }).collect();
        put(&e, &many.iter().collect::<Vec<_>>());
        put(&e, &[&photo(&who, "old", PAST - 1)]);
        let f = e.clone().media_feed(user(&who));
        f.stored(1000);
        assert_eq!(names(&f).len(), 26);
    }
}
