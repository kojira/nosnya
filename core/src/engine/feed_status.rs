//! The NIP-38 status of whoever wrote a post, on its row in the timelines
//! and in an opened conversation (setting, off at first). Read from the store once per person and kept; the
//! relays are asked only about the people on screen, like for their profiles.
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::music_status::KIND_STATUS;
use super::*;
use crate::content::{status_segments, Segment};
use crate::store::FeedNote;

/// Stored statuses read at once; every version of a status is stored.
const READ_MAX: u32 = 4000;
/// Longer than any line of the timeline.
pub(super) const TEXT_MAX: usize = 200;

#[derive(Default)]
pub(crate) struct FeedStatuses {
    pub(super) on: Arc<AtomicBool>,
    /// bumped when a row may show something else
    generation: AtomicU64,
    /// when the next status shown ends (unix seconds, 0 = none does)
    ends: AtomicU64,
    people: Mutex<HashMap<String, Person>>,
    pub(super) asked: Arc<Mutex<profile_refresh::ProfileRefresh>>,
}

/// The newest status of each sort, also when it is empty or has expired.
#[derive(Default)]
struct Person {
    music: Option<Kept>,
    general: Option<Kept>,
}

/// What a row shows of somebody.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Line {
    text: String,
    /// the event, when it is a song
    song: Option<String>,
    segments: Vec<Segment>,
}

impl Line {
    /// `FeedRow.status`, `FeedRow.status_song` and `FeedRow.status_segments`
    pub(super) fn parts(line: Option<&Line>) -> (Option<String>, Option<String>, Vec<Segment>) {
        line.cloned().map_or((None, None, vec![]), |l| (Some(l.text), l.song, l.segments))
    }
}

/// A song shown next to the name of whoever wrote a post, with what its sheet needs.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct StatusSong {
    pub song: String,
    /// like `Profile.music_page`, `music_cover` and `music_cover_missing`
    pub page: Option<String>,
    pub cover: Option<String>,
    pub cover_missing: Option<crate::cover::CoverMissing>,
    /// like `Profile.music_segments`
    pub segments: Vec<Segment>,
}

const SONG_MARK: &str = "♪ ";

struct Kept {
    id: String,
    created_at: u64,
    text: String,
    /// see `status_segments`
    segments: Vec<Segment>,
    expires: Option<u64>,
}

impl Kept {
    fn live(&self, now: u64) -> bool {
        !self.text.is_empty() && self.expires.is_none_or(|at| at > now)
    }
}

impl Person {
    /// True when `n` is newer than what was known.
    fn hear(&mut self, n: &FeedNote) -> bool {
        let tag = |name: &str| n.tags.iter().find(|t| t.first().is_some_and(|k| k == name)).and_then(|t| t.get(1));
        let place = match tag("d").map(String::as_str) {
            Some("music") => &mut self.music,
            Some("general") => &mut self.general,
            _ => return false,
        };
        // of two in the same second the lower id counts (NIP-01)
        if place.as_ref().is_some_and(|k| (n.created_at, &k.id) <= (k.created_at, &n.id)) {
            return false;
        }
        let words = n.content.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut text: String = words.chars().take(TEXT_MAX).collect();
        if text.len() < words.len() {
            text.push('…');
        }
        let segments = status_segments(&words, &n.tags, TEXT_MAX);
        *place = Some(Kept { id: n.id.clone(), created_at: n.created_at, text, segments, expires: tag("expiration").and_then(|x| x.parse().ok()) });
        true
    }

    /// The song while it lasts, else the general status; never one with a muted word.
    fn line(&self, muted_words: &[String], now: u64) -> Option<Line> {
        let shown = |k: &&Kept| k.live(now) && !crate::mute_rules::has_muted_word(muted_words, &k.text);
        let music = self.music.as_ref().filter(shown).map(|k| {
            let mark = (!k.segments.is_empty()).then(|| Segment::Text { text: SONG_MARK.into() });
            Line { text: format!("{SONG_MARK}{}", k.text), song: Some(k.id.clone()), segments: mark.into_iter().chain(k.segments.iter().cloned()).collect() }
        });
        music.or_else(|| self.general.as_ref().filter(shown).map(|k| Line { text: k.text.clone(), song: None, segments: k.segments.clone() }))
    }
}

/// When the first of the statuses that are still shown ends.
fn next_end(people: &HashMap<String, Person>, now: u64) -> u64 {
    people.values().flat_map(|p| [&p.music, &p.general]).flatten().filter(|k| k.live(now)).filter_map(|k| k.expires).min().unwrap_or(0)
}

#[uniffi::export]
impl Engine {
    /// Show the status of who wrote a post in the home and global timelines and in
    /// opened conversations (setting).
    pub fn set_feed_statuses(&self, on: bool) {
        let s = &self.feed_statuses;
        if s.on.swap(on, Ordering::AcqRel) == on {
            return;
        }
        if !on {
            s.people.lock().unwrap().clear();
            s.ends.store(0, Ordering::Release);
        }
        s.generation.fetch_add(1, Ordering::AcqRel);
        self.dirty.store(true, Ordering::Release);
    }

    /// The people on screen (hex pubkeys): ask the relays for their statuses, all in
    /// one request and nobody twice in ten minutes, answered or not. Like
    /// `refresh_profiles`; nothing is asked while the setting is off.
    pub fn refresh_statuses(&self, pubkeys: Vec<String>, wait_for_all: bool) -> bool {
        if !self.feed_statuses.on.load(Ordering::Acquire) {
            return false;
        }
        self.ask_about_people(&self.feed_statuses.asked, pubkeys, wait_for_all, false, filter)
    }

    /// The song a row showed: `event` is its `status_song` and `line` its `status`. Also when
    /// the song has ended or another one started since. Read from the store only.
    pub fn song_of_status(&self, event: String, line: String) -> StatusSong {
        let Some(n) = self.store.note(&event).filter(|n| n.kind == u32::from(KIND_STATUS)) else {
            let song = line.strip_prefix(SONG_MARK).unwrap_or(&line).to_string();
            return StatusSong { song, page: None, cover: None, cover_missing: None, segments: vec![] };
        };
        let links = self.links_of_song(&n);
        let song = n.content.trim().to_string();
        StatusSong { segments: status_segments(&song, &n.tags, usize::MAX), song, page: links.page, cover: links.picture, cover_missing: links.missing }
    }
}

pub(super) fn filter(people: &[String]) -> serde_json::Value {
    serde_json::json!({"kinds": [KIND_STATUS], "authors": people, "#d": ["general", "music"]})
}

impl Engine {
    /// Part of `feed_version`.
    pub(super) fn feed_statuses_version(&self, name: &str) -> u64 {
        if matches!(name, "home" | "global") { self.statuses_version() } else { 0 }
    }

    /// Changes when a status shown may have changed.
    pub(super) fn statuses_version(&self) -> u64 {
        let s = &self.feed_statuses;
        if s.on.load(Ordering::Acquire) { s.generation.load(Ordering::Acquire) } else { 0 }
    }

    /// Fills in the status of whoever wrote the post of each row (of a repost: the original).
    pub(super) fn add_statuses(&self, name: &str, rows: &mut [FeedRow], now: u64) {
        if !matches!(name, "home" | "global") {
            return;
        }
        let author = |r: &FeedRow| match &r.reposted {
            Some(o) => Some(o.pubkey.clone()),
            None => matches!(r.kind, 1 | polls::KIND_POLL).then(|| r.pubkey.clone()),
        };
        let lines = self.status_lines(rows.iter().filter_map(author).collect(), now);
        for r in rows {
            (r.status, r.status_song, r.status_segments) = Line::parts(author(r).and_then(|p| lines.get(&p)));
        }
    }

    /// What is shown of each of these people; nothing while the setting is off.
    pub(super) fn status_lines(&self, authors: HashSet<String>, now: u64) -> HashMap<String, Line> {
        let s = &self.feed_statuses;
        if authors.is_empty() {
            return HashMap::new();
        }
        let mutes = self.mutes();
        // kept while reading: a status stored meanwhile is heard of afterwards
        let mut people = s.people.lock().unwrap();
        if !s.on.load(Ordering::Acquire) {
            return HashMap::new();
        }
        if people.len() > CACHE_MAX {
            people.clear();
        }
        let unread: HashSet<String> = authors.iter().filter(|p| !people.contains_key(*p)).cloned().collect();
        if !unread.is_empty() {
            self.read_statuses(unread, &mut people);
            s.ends.store(next_end(&people, now), Ordering::Release);
        }
        authors.into_iter().filter(|p| !mutes.pubkeys.contains(p)).filter_map(|p| people.get(&p)?.line(&mutes.words, now).map(|l| (p, l))).collect()
    }

    fn read_statuses(&self, unread: HashSet<String>, people: &mut HashMap<String, Person>) {
        let read = |authors: &[&String]| {
            let f = serde_json::json!({"kinds": [KIND_STATUS], "authors": authors, "#d": ["general", "music"]});
            self.store.feed(&f, READ_MAX, None).unwrap_or_default()
        };
        let all: Vec<&String> = unread.iter().collect();
        let mut notes = read(&all);
        // somebody's may have been left out
        if notes.len() >= READ_MAX as usize {
            notes = all.iter().flat_map(|p| read(&[*p])).collect();
        }
        for p in &unread {
            people.entry(p.clone()).or_default();
        }
        for n in &notes {
            people.entry(n.pubkey.clone()).or_default().hear(n);
        }
    }

    /// Statuses that were stored, and those that ended, since the last call.
    pub(super) fn poll_statuses(&self, sub: nostrdb::Subscription, now: u64) {
        let s = &self.feed_statuses;
        let notes = self.store.poll_notes(sub, 1024);
        let ends = s.ends.load(Ordering::Acquire);
        let ended = ends != 0 && ends <= now;
        if notes.is_empty() && !ended {
            return;
        }
        let mut people = s.people.lock().unwrap();
        let mut changed = ended;
        for n in &notes {
            changed |= people.get_mut(&n.pubkey).is_some_and(|p| p.hear(n));
        }
        if changed {
            s.ends.store(next_end(&people, now), Ordering::Release);
            s.generation.fetch_add(1, Ordering::AcqRel);
            self.dirty.store(true, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::music_status::now_secs;
    use super::profile_refresh::tests::{relay, until, Shared};
    use super::*;

    fn status(who: &Keys, d: &str, text: &str, at: u64, expires: Option<u64>) -> Event {
        let mut tags = vec![Tag::identifier(d)];
        tags.extend(expires.map(|x| Tag::parse(["expiration", &x.to_string()]).unwrap()));
        EventBuilder::new(Kind::from(KIND_STATUS), text).tags(tags).custom_created_at(Timestamp::from(at)).finalize(who).unwrap()
    }

    fn note_of(ev: &Event) -> FeedNote {
        FeedNote {
            id: ev.id.to_hex(),
            pubkey: ev.pubkey.to_hex(),
            created_at: ev.created_at.as_secs(),
            kind: ev.kind.as_u16().into(),
            content: ev.content.clone(),
            tags: ev.tags.iter().map(|t| t.as_slice().to_vec()).collect(),
        }
    }

    fn line(p: &Person, muted_words: &[String], now: u64) -> Option<String> {
        p.line(muted_words, now).map(|l| l.text)
    }

    #[test]
    fn the_song_while_it_lasts_then_the_general_status() {
        let k = Keys::generate();
        let mut p = Person::default();
        let mut hear = |d: &str, text: &str, at, expires| p.hear(&note_of(&status(&k, d, text, at, expires)));
        assert!(hear("general", " at\n work ", 10, None));
        assert!(hear("music", "Song - Band", 20, Some(200)));
        assert!(!hear("music", "Older", 19, Some(900)));
        assert!(!hear("other", "x", 30, None));
        assert_eq!(line(&p, &[], 199).as_deref(), Some("♪ Song - Band"));
        assert_eq!(line(&p, &[], 200).as_deref(), Some("at work"), "the song ended");
        assert_eq!(line(&p, &["band".into()], 100).as_deref(), Some("at work"), "a muted word");
        assert_eq!(line(&p, &["band".into(), "work".into()], 100), None);
        // stopped: an empty one replaces the song
        assert!(p.hear(&note_of(&status(&k, "music", "", 21, None))));
        assert_eq!(line(&p, &[], 100).as_deref(), Some("at work"));
        p.hear(&note_of(&status(&k, "general", &"あ".repeat(500), 11, None)));
        assert_eq!(line(&p, &[], 100).unwrap().chars().count(), TEXT_MAX + 1);
    }

    #[test]
    fn emoji_in_either_sort_and_words_muted_in_the_text() {
        let k = Keys::generate();
        let mut p = Person::default();
        let mut hear = |d: &str, text: &str| {
            let mut n = note_of(&status(&k, d, text, 10, None));
            n.tags.push(vec!["emoji".into(), "cat".into(), "https://e.example/cat.png".into()]);
            p.hear(&n)
        };
        assert!(hear("general", "at\n:cat:"));
        assert!(hear("music", &format!("{}:cat: - Band", ":cat:".repeat(50))));
        let text = |s: &str| Segment::Text { text: s.into() };
        let cat = Segment::Emoji { shortcode: "cat".into(), url: "https://e.example/cat.png".into() };
        let song = p.line(&[], 20).unwrap();
        assert!(song.text.starts_with("♪ :cat::cat:") && song.text.ends_with('…'), "the text is as before");
        assert_eq!(song.segments.len(), 53, "more emoji than the text has room for");
        assert_eq!((&song.segments[0], &song.segments[1], &song.segments[52]), (&text("♪ "), &cat, &text(" - Band")));
        p.music = None;
        assert_eq!(p.line(&[], 20).unwrap(), Line { text: "at :cat:".into(), song: None, segments: vec![text("at "), cat] });
        assert_eq!(p.line(&["cat".into()], 20), None, "the name of an emoji counts for muted words");
    }

    #[test]
    fn asked_once_for_everyone_on_screen_and_only_when_on() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let (a, b) = (Keys::generate(), Keys::generate());
        let hex = |k: &Keys| k.public_key().to_hex();
        let now = now_secs();
        let note = EventBuilder::new(Kind::TextNote, "hi").custom_created_at(Timestamp::from(now - 50)).finalize(&a).unwrap();
        let repost = EventBuilder::new(Kind::Repost, "")
            .tags([Tag::parse(["e", &note.id.to_hex()]).unwrap(), Tag::parse(["p", &hex(&a)]).unwrap()])
            .custom_created_at(Timestamp::from(now - 40))
            .finalize(&b)
            .unwrap();
        let events: Shared<Event> = Arc::new(Mutex::new(vec![
            status(&a, "general", "at work", now - 100, None),
            status(&a, "music", "Song - Band", now - 30, Some(now + 600)),
            status(&b, "general", "reposting", now - 100, None),
        ]));
        let (url, log) = relay(&rt, events.clone());
        let dir = std::env::temp_dir().join(format!("nosnya-feed-status-{}", hex(&a)));
        let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
        e.configure_cluster(false);
        e.set_fallback_relays(vec![url]);
        e.clone().start();
        until("connected", || e.connected_relays() == 1);
        for ev in [&note, &repost] {
            e.store.ingest_from(&format!("[\"EVENT\",\"x\",{}]", ev.as_json()), "").unwrap();
        }
        let lines = |name: &str| e.feed(name.into(), 10, None).into_iter().map(|r| r.status).collect::<Vec<_>>();
        let asked = || log.lock().unwrap().iter().filter(|v| v[0] == "REQ" && v[2]["kinds"] == serde_json::json!([KIND_STATUS])).cloned().collect::<Vec<_>>();
        until("both rows", || lines("global").len() == 2);

        // off: nothing is asked
        assert!(!e.refresh_statuses(vec![hex(&a), hex(&b)], false));
        std::thread::sleep(Duration::from_millis(300));
        assert!(asked().is_empty());

        e.set_feed_statuses(true);
        assert_eq!(lines("global"), [None, None]);
        let before = e.feed_version("global".into());
        assert!(e.refresh_statuses(vec![hex(&a), hex(&b), hex(&a)], false));
        // on the repost too it is the one of who wrote the post
        let song = Some("♪ Song - Band".to_string());
        until("the song on both rows", || lines("global") == [song.clone(), song.clone()]);
        assert_ne!(e.feed_version("global".into()), before, "the list is told to redraw");
        assert_eq!(lines(&format!("user:{}", hex(&a))), [None], "only in the timelines");
        assert!(e.refresh_statuses(vec![hex(&b), hex(&a)], false));
        std::thread::sleep(Duration::from_millis(300));
        let reqs = asked();
        assert_eq!(reqs.len(), 1, "one request, not again right away");
        assert_eq!(reqs[0][2]["authors"].as_array().unwrap().len(), 2);

        let shown = e.feed("global".into(), 10, None).remove(0);
        let opened = |r: &FeedRow| e.song_of_status(r.status_song.clone().unwrap(), r.status.clone().unwrap());
        assert_eq!(opened(&shown), StatusSong { song: "Song - Band".into(), page: None, cover: None, cover_missing: None, segments: vec![] });

        // it ends by itself
        let ending = status(&a, "music", "Last - Band", now, Some(now_secs() + 2));
        e.store.ingest_from(&format!("[\"EVENT\",\"x\",{}]", ending.as_json()), "").unwrap();
        until("the last song", || lines("global")[0].as_deref() == Some("♪ Last - Band"));
        let playing = e.feed_version("global".into());
        until("told that it ended", || e.feed_version("global".into()) != playing);
        assert_eq!(lines("global"), vec![Some("at work".to_string()); 2]);
        assert_eq!(opened(&shown).song, "Song - Band", "the one that was on screen");

        // muted: also where the post itself is still opened
        let status_of_a = || {
            let mut rows = e.feed_rows_inner(vec![note_of(&note)], false, true);
            e.add_statuses("global", &mut rows, now_secs());
            rows.remove(0).status
        };
        assert_eq!(status_of_a().as_deref(), Some("at work"));
        e.set_muted_local(hex(&a), true).unwrap();
        assert_eq!(status_of_a(), None, "a muted person");
        e.set_muted_local(hex(&a), false).unwrap();

        e.set_feed_statuses(false);
        assert_eq!(lines("global"), [None, None]);
        drop(e);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_song_of_a_row_with_its_links() {
        let k = Keys::generate();
        let hex = k.public_key().to_hex();
        let dir = std::env::temp_dir().join(format!("nosnya-status-song-{hex}"));
        let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
        e.set_feed_statuses(true);
        let now = now_secs();
        let store = |ev: &Event| {
            e.store.ingest_from(&format!("[\"EVENT\",\"x\",{}]", ev.as_json()), "").unwrap();
            until("stored", || e.store.has_note(&ev.id.to_hex()));
        };
        let line = || {
            let (text, song, _) = Line::parts(e.status_lines(HashSet::from([hex.clone()]), now).get(&hex));
            (text, song)
        };
        let long = format!("{} - Band", "あ".repeat(300));
        let tags = [
            Tag::identifier("music"),
            Tag::parse(["r", "http://example.com/plain"]).unwrap(),
            Tag::parse(["r", "https://music.example.com/song"]).unwrap(),
            Tag::parse(["image", "https://img.example.com/a.jpg"]).unwrap(),
            Tag::parse(["expiration", &(now + 60).to_string()]).unwrap(),
        ];
        store(&status(&k, "general", "♪ only words", now - 20, None));
        assert_eq!(line(), (Some("♪ only words".into()), None), "the mark alone makes no song");

        let song = EventBuilder::new(Kind::from(KIND_STATUS), &long).tags(tags).custom_created_at(Timestamp::from(now - 10)).finalize(&k).unwrap();
        store(&song);
        e.feed_statuses.people.lock().unwrap().clear();
        let (text, id) = line();
        assert_eq!(id, Some(song.id.to_hex()));
        let (text, id) = (text.unwrap(), id.unwrap());
        assert!(text.ends_with('…'));
        let whole = StatusSong {
            song: long,
            page: Some("https://music.example.com/song".into()),
            cover: Some("https://img.example.com/a.jpg".into()),
            cover_missing: None,
            segments: vec![],
        };
        assert_eq!(e.song_of_status(id.clone(), text.clone()), whole);

        // another one started meanwhile
        store(&status(&k, "music", "Next - Band", now - 5, Some(now + 60)));
        assert_eq!(e.song_of_status(id, text), whole);
        // no longer stored: what was on screen
        assert_eq!(e.song_of_status("0".repeat(64), "♪ Gone - Band".into()).song, "Gone - Band");
        drop(e);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
