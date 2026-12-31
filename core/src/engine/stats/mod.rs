//! Statistics about the user's own account, counted on this device. The events
//! behind them never go into nostrdb, where they would push out posts people
//! read; only short records are kept (`records`, `book`), and nothing is sent anywhere.
use super::*;
use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

mod book;
mod collect;
mod count;
mod records;
#[cfg(test)]
mod tests;

use collect::{Collector, Pace};
use book::Book;
use records::Sort;

extern "C" {
    /// POSIX; the libc crate has it only for some systems.
    fn tzset();
}

/// Channels shown.
const CHANNELS: usize = 5;
const POST_TEXT: usize = 140;
/// Counting reads the whole file: while more keeps coming in, only this often, or
/// when there is a quarter more to count.
const RECOUNT: Duration = Duration::from_secs(10);
/// The last hour is not shown as missing: it is asked for each time the screen opens.
const RECENT: u64 = 3600;
/// On a slow device less often: this many times as long as counting took.
const RECOUNT_COST: u32 = 100;

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatsPeriod {
    /// the last 30 days, a bar per day
    Month,
    /// the last 52 weeks, a bar per week
    Year,
    /// a bar per month
    All,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct StatsPerson {
    pub pubkey: String,
    pub name: String,
    pub picture: Option<String>,
    /// replies, reactions, reposts, quotes and Zaps from us to them
    pub from_me: u32,
    pub from_them: u32,
}

/// Posts from this date on, up to the next bar. A date as the device's calendar
/// shows it, not a moment: do not convert it between time zones.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct StatsBar {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub count: u32,
    /// some posts may not be counted: not collected yet, or dropped for space
    pub missing: bool,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct StatsPost {
    /// what the app opens: an event id, or `draw:<pubkey>:<d>`
    pub id: String,
    pub kind: u32,
    /// start of the text or the title; empty when there is none, or not here yet
    pub text: String,
    pub created_at: u64,
    /// people, for these four; an anonymous Zap counts as one
    pub reactions: u32,
    pub replies: u32,
    /// quotes included
    pub reposts: u32,
    pub zaps: u32,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct StatsChannel {
    pub id: String,
    pub name: String,
    pub picture: Option<String>,
    pub count: u32,
}

/// Empty lists: nothing to show there.
#[derive(uniffi::Record, Clone, PartialEq)]
pub struct OwnStats {
    /// most from us first, then most from them
    pub people: Vec<StatsPerson>,
    /// oldest first
    pub bars: Vec<StatsBar>,
    /// posts by weekday and hour on this device: 7 × 24, Sunday 0:00 first
    pub hours: Vec<u32>,
    /// in the posts in words: notes, replies, quotes, channel messages and polls.
    /// As a person counts them, without spaces, links and references.
    pub characters: u64,
    /// how many posts those are, pictures without words included; `bars` also has
    /// articles, songs and drawings
    pub text_posts: u32,
    /// average, rounded; None without such posts
    pub characters_per_post: Option<u32>,
    pub posts: Vec<StatsPost>,
    pub reactions_used: Vec<ReactionCount>,
    pub reactions_received: Vec<ReactionCount>,
    pub channels: Vec<StatsChannel>,
    /// still asking relays
    pub loading: bool,
    /// events received since the screen opened
    pub received: u32,
    /// relays that did not answer
    pub failed_relays: u32,
    /// no relay was connected
    pub no_relay: bool,
    /// posts before this are not counted
    pub counted_from: Option<u64>,
    /// that is because their records were dropped for space
    pub cut: bool,
}

#[derive(Default)]
struct Progress {
    loading: bool,
    read: u32,
    failed: HashSet<String>,
    no_relay: bool,
    /// relays being asked for own posts
    asking: HashSet<String>,
    /// posts up to here should be known in the end
    until: u64,
}

/// The last count, and what it was made from.
struct Counted {
    me: String,
    period: StatsPeriod,
    /// today, and how far the device's clock is from UTC
    clock: (i64, i64),
    mutes: Arc<Mutes>,
    version: u64,
    gaps: Vec<(u64, u64)>,
    events: usize,
    at: Instant,
    took: Duration,
    counts: count::Counts,
    from: Option<u64>,
    cut: bool,
}

#[derive(Default)]
pub(super) struct StatsState {
    book: Mutex<Option<Book>>,
    progress: Mutex<Progress>,
    counted: Mutex<Option<Counted>>,
    /// something was left out of the last count: time for another one
    recount_at: Mutex<Option<Instant>>,
    /// moves when collecting starts or stops; what an older run brings is dropped
    run: AtomicU64,
    version: AtomicU64,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

/// Rounded, a half up.
fn average(sum: u64, of: u32) -> Option<u32> {
    let of = u64::from(of);
    (of > 0).then(|| ((sum + of / 2) / of) as u32)
}

/// With the database: these are records about posts.
pub(super) fn delete_files(data_dir: &Path) {
    let _ = std::fs::remove_dir_all(book::dir(data_dir));
}

pub(super) fn file_bytes(data_dir: &Path) -> u64 {
    crate::disk_cache::dir_bytes(&book::dir(data_dir))
}

#[uniffi::export]
impl Engine {
    /// The statistics screen is open, or shows another period: collect what is
    /// missing. Again after a failure to retry.
    pub fn start_own_stats(&self, period: StatsPeriod) {
        self.collect_stats(period, Timestamp::now().as_secs(), Pace::default());
    }

    /// The screen closed. What was collected is kept for the next time.
    pub fn stop_own_stats(&self) {
        let run = self.end_stats_run();
        let state = self.stats.clone();
        self.rt.spawn_blocking(move || {
            let mut book = state.book.lock().unwrap();
            // opened again in the meantime: still in use
            if state.run.load(Ordering::Acquire) == run {
                *book = None;
                *state.counted.lock().unwrap() = None;
            }
        });
    }

    /// Changes when `own_stats` would. Look once a second at most: `changed` of
    /// the observer is not called for it.
    pub fn own_stats_version(&self) -> String {
        let due = self.stats.recount_at.lock().unwrap().is_some_and(|at| at <= Instant::now());
        format!("{}:{}:{due}", self.stats.version.load(Ordering::Acquire), self.names_version())
    }

    /// Counts what is here so far. Not on the main thread. None before the
    /// records are read, and without a login.
    pub fn own_stats(&self, period: StatsPeriod) -> Option<OwnStats> {
        self.count_stats(period, Timestamp::now().as_secs())
    }
}

impl Engine {
    fn end_stats_run(&self) -> u64 {
        if let Some(t) = self.stats.task.lock().unwrap().take() {
            t.abort();
        }
        self.stats.run.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn collect_stats(&self, period: StatsPeriod, now: u64, pace: Pace) {
        let run = self.end_stats_run();
        let Some(me) = self.my_pubkey() else { return };
        *self.stats.progress.lock().unwrap() = Progress { loading: true, until: now.saturating_sub(RECENT), ..Default::default() };
        self.stats.version.fetch_add(1, Ordering::AcqRel);
        let c = Collector { pool: self.pool.clone(), store: self.store.clone(), keys: self.keys.clone(), state: self.stats.clone(), run, me, pace };
        let data_dir = self.data_dir.clone();
        let task = self.rt.spawn(async move {
            let (state, me) = (c.state.clone(), c.me.clone());
            let open = move || {
                let mut book = state.book.lock().unwrap();
                if state.run.load(Ordering::Acquire) != run || book.as_ref().is_some_and(|b| b.account == me) {
                    return;
                }
                *book = None;
                *book = Some(Book::open(Path::new(&data_dir), &me));
                state.version.fetch_add(1, Ordering::AcqRel);
            };
            if tokio::task::spawn_blocking(open).await.is_ok() {
                c.collect(period, now).await;
            }
        });
        *self.stats.task.lock().unwrap() = Some(task);
    }

    fn count_stats(&self, period: StatsPeriod, now: u64) -> Option<OwnStats> {
        let me = self.my_pubkey()?;
        // the device may have moved to another time zone
        unsafe { tzset() };
        let (c, counted_from, cut) = self.counted(&me, period, now)?;
        let people: Vec<(String, u32, u32)> = c.people.into_iter().map(|(k, a, b)| (hex::encode(k), a, b)).collect();
        self.fetch_profiles(people.iter().map(|p| p.0.as_str()));
        let reactions = |v: Vec<(String, Option<String>, u32)>| v.into_iter().map(|(content, url, count)| ReactionCount { content, url, count, mine: false }).collect();
        let progress = self.stats.progress.lock().unwrap();
        let (loading, received, failed_relays, no_relay) = (progress.loading, progress.read, progress.failed.len() as u32, progress.no_relay);
        drop(progress);
        Some(OwnStats {
            people: people
                .into_iter()
                .map(|(pubkey, from_me, from_them)| StatsPerson { name: self.name_of(&pubkey), picture: self.picture_of(&pubkey), pubkey, from_me, from_them })
                .collect(),
            bars: c.bars,
            hours: c.hours,
            characters: c.characters,
            text_posts: c.text_posts,
            characters_per_post: average(c.characters, c.text_posts),
            posts: c.popular.into_iter().map(|p| self.stats_post(p, &me)).collect(),
            reactions_used: reactions(c.used),
            reactions_received: reactions(c.received),
            channels: self.stats_channels(c.channels),
            loading,
            received,
            failed_relays,
            no_relay,
            counted_from,
            cut,
        })
    }

    /// The last count as long as it will do, or a new one. With the time from
    /// which posts are counted, and whether older ones were dropped.
    fn counted(&self, me: &str, period: StatsPeriod, now: u64) -> Option<(count::Counts, Option<u64>, bool)> {
        let (loading, asking, until) = {
            let p = self.stats.progress.lock().unwrap();
            (p.loading, p.asking.clone(), p.until)
        };
        let mutes = self.mutes();
        let local = count::device_time;
        let (today, hour) = local(now);
        let clock = (today, today * 24 + i64::from(hour) - now as i64 / 3600);
        let book = self.stats.book.lock().unwrap();
        let b = book.as_ref().filter(|b| b.account == me)?;
        let since = period.since(now);
        let gaps = count::gaps(b, &asking, since, until);
        let mut counted = self.stats.counted.lock().unwrap();
        if let Some(c) = counted.as_ref().filter(|c| c.me == me && c.period == period && c.clock == clock && c.mutes.pubkeys == mutes.pubkeys) {
            let new = c.version != b.version || c.gaps != gaps;
            let next = c.at + RECOUNT.max(c.took * RECOUNT_COST);
            let wait = loading && next > Instant::now() && b.events() * 4 < c.events * 5;
            if !new || wait {
                *self.stats.recount_at.lock().unwrap() = new.then_some(next);
                return Some((c.counts.clone(), c.from, c.cut));
            }
        }
        let started = Instant::now();
        let counts = count::count(b, period, now, &local, &|k| mutes.pubkeys.contains(&hex::encode(k)), &gaps)?;
        // the oldest gap, when it reaches into the period
        let from = gaps.last().filter(|g| g.0 <= since && count::in_period(period, g.1 - 1, now, &local)).map(|g| g.1);
        let cut = from.is_some_and(|f| f == b.cut);
        *self.stats.recount_at.lock().unwrap() = None;
        *counted = Some(Counted {
            me: me.to_string(), period, clock, mutes, version: b.version, gaps, events: b.events(),
            at: Instant::now(), took: started.elapsed(), counts: counts.clone(), from, cut,
        });
        Some((counts, from, cut))
    }

    fn stats_post(&self, p: count::PopularPost, me: &str) -> StatsPost {
        let id = hex::encode(p.id);
        // these few are shown, so they are fetched and stored like any post on screen
        let note = self.store.note(&id).or_else(|| {
            self.quoted_note(id.clone(), vec![]);
            None
        });
        let kind = match p.sort {
            Sort::Poll => polls::KIND_POLL,
            Sort::Message => 42,
            Sort::Article => 30023,
            Sort::Song => 30078,
            Sort::Drawing => KIND_DRAWING.into(),
            _ => 1,
        };
        StatsPost {
            text: note.map(|n| self.stats_text(&n, p.sort)).unwrap_or_default(),
            id: match (p.sort, p.identifier) {
                (Sort::Drawing, Some(d)) => format!("draw:{me}:{d}"),
                _ => id,
            },
            kind,
            created_at: p.at,
            reactions: p.response.reactions,
            replies: p.response.replies,
            reposts: p.response.reposts,
            zaps: p.response.zaps,
        }
    }

    /// The words of a post in one line, without links and pictures.
    fn stats_text(&self, n: &crate::store::FeedNote, sort: Sort) -> String {
        use crate::content::Segment;
        if n.tags.iter().any(|t| t.first().is_some_and(|k| k == "content-warning")) {
            return String::new();
        }
        if sort.is_work() {
            return addr_title(n);
        }
        let words: String = crate::content::parse(&n.content, &n.tags)
            .into_iter()
            .map(|s| match s {
                Segment::Text { text } => text,
                Segment::Emoji { shortcode, .. } => format!(":{shortcode}:"),
                Segment::Hashtag { tag } => format!("#{tag}"),
                Segment::Mention { pubkey, .. } => format!("@{}", self.name_of(&pubkey)),
                _ => " ".into(),
            })
            .collect();
        words.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(POST_TEXT).collect()
    }

    fn stats_channels(&self, all: Vec<(records::Key, u32)>) -> Vec<StatsChannel> {
        let shown: Vec<(String, u32)> = all.into_iter().map(|(k, n)| (hex::encode(k), n)).filter(|(id, _)| !self.is_blocked(id)).take(CHANNELS).collect();
        let unknown: Vec<&String> = {
            let mut asked = self.asked_notes.lock().unwrap();
            shown.iter().map(|c| &c.0).filter(|id| self.channel_meta(id).is_none() && asked.insert(format!("meta:{id}"))).collect()
        };
        if !unknown.is_empty() {
            self.pool.request_once("meta", &[serde_json::json!({"ids": unknown}).to_string(), serde_json::json!({"kinds": [41], "#e": unknown}).to_string()]);
        }
        shown
            .into_iter()
            .map(|(id, count)| {
                let meta = self.channel_meta(&id);
                StatsChannel {
                    name: meta.as_ref().map(|m| m.name.clone()).unwrap_or_default(),
                    picture: meta.map(|m| m.picture).filter(|p| !p.is_empty()),
                    id,
                    count,
                }
            })
            .collect()
    }
}
