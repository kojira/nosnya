//! Asks the relays already in use for the account's own past events and those
//! addressed to it: one request at a time on each relay, newest first.
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use futures_util::stream::{FuturesUnordered, StreamExt};

use super::super::history::Spans;
use super::super::Signer;
use super::book::Book;
use super::count::unknown_authors;
use super::records::{event_of, key, reduce, Key, Stream};
use super::{Progress, StatsPeriod, StatsState};
use crate::relay::{created_at_of, ConnState, RelayPool};
use crate::store::Store;

const LIMIT: usize = 500;
/// For one second that does not fit in a page.
const SECOND_LIMIT: usize = 5000;
/// No relay cuts its answers shorter than this.
const LEAST_CAP: usize = 10;
/// Events can reach a relay a little after they were written: this last stretch
/// is asked for again the next time.
const SETTLE: u64 = 600;
const PATIENCE: Duration = Duration::from_secs(15);
const IDS: usize = 100;
/// Looked up at most each time.
const MOST_IDS: usize = 3000;

/// How long to wait, between requests and after a refusal.
#[derive(Clone)]
pub(super) struct Pace {
    pub between: Duration,
    pub after_failure: Vec<Duration>,
    pub connecting: Duration,
    /// between looks at which relays are connected
    pub look: Duration,
    /// before a relay that failed is asked again on a new connection, and before
    /// relays that gave up are woken; twice as long each time
    pub again: Duration,
}

/// The longest `Pace::again` becomes.
const LONGEST_AGAIN: Duration = Duration::from_secs(600);

impl Default for Pace {
    fn default() -> Self {
        Self {
            between: Duration::from_millis(250),
            after_failure: [3, 10, 30].map(Duration::from_secs).to_vec(),
            connecting: Duration::from_secs(8),
            look: Duration::from_secs(1),
            again: Duration::from_secs(15),
        }
    }
}

#[derive(Clone)]
pub(super) struct Collector {
    pub pool: Arc<RelayPool>,
    pub store: Arc<Store>,
    pub keys: Arc<std::sync::Mutex<Option<Signer>>>,
    pub state: Arc<StatsState>,
    pub run: u64,
    pub me: String,
    pub pace: Pace,
}

/// The run is over: the screen closed or the account changed.
struct Over;

/// A relay that did not give everything.
pub(super) struct Tried {
    /// None once it was seen disconnected
    pub connection: Option<u64>,
    pub at: tokio::time::Instant,
    pub wait: Duration,
}

impl Tried {
    /// Only a new connection is worth another try, and not at once when the
    /// connection keeps breaking.
    pub fn due(&self, connection: u64, now: tokio::time::Instant) -> bool {
        self.connection != Some(connection) && now.duration_since(self.at) >= self.wait
    }

    pub fn next_wait(before: Option<&Tried>, first: Duration) -> Duration {
        before.map_or(first, |t| (t.wait * 2).min(LONGEST_AGAIN))
    }
}

enum Answer {
    Page(Vec<String>),
    Failed,
}

impl Collector {
    fn book<T>(&self, f: impl FnOnce(&mut Book) -> T) -> Result<T, Over> {
        let mut book = self.state.book.lock().unwrap();
        let same = self.state.run.load(Ordering::Acquire) == self.run && self.keys.lock().unwrap().as_ref().is_some_and(|k| k.pubkey().to_hex() == self.me);
        match book.as_mut() {
            Some(b) if same && b.account == self.me => Ok(f(b)),
            _ => Err(Over),
        }
    }

    /// The connected relays for one direction of our relay list, or all of them
    /// when none is on it.
    fn relays(&self, connected: &[String], write: bool) -> Vec<String> {
        let list = self.store.relay_list(&self.me).unwrap_or_default();
        let ours: Vec<String> = connected.iter().filter(|u| list.iter().any(|(l, r, w)| l == *u && if write { *w } else { *r })).cloned().collect();
        if ours.is_empty() { connected.to_vec() } else { ours }
    }

    /// Streams to ask this relay for.
    fn streams(&self, url: &String, connected: &[String]) -> Vec<Stream> {
        let mut streams = vec![];
        if self.relays(connected, true).contains(url) { streams.extend([Stream::Own, Stream::ZapsSent]); }
        if self.relays(connected, false).contains(url) { streams.push(Stream::ToMe); }
        streams
    }

    fn connection(&self, url: &str) -> Option<u64> {
        self.pool.statuses().into_iter().find(|s| s.url == url && s.state == ConnState::Connected).map(|s| s.connection)
    }

    /// Asks one relay for `streams`; returns those it is finished with.
    async fn relay(&self, url: String, connection: u64, streams: Vec<Stream>, since: u64, now: u64) -> Result<(String, u64, Vec<Stream>, bool), Over> {
        let mut finished = vec![];
        for stream in streams {
            // not every relay can look for the sender of a Zap
            if !self.stream(&url, stream, since, now).await? && (stream != Stream::ZapsSent || self.connection(&url) != Some(connection)) {
                return Ok((url, connection, finished, false));
            }
            finished.push(stream);
        }
        Ok((url, connection, finished, true))
    }

    fn progress(&self, change: impl FnOnce(&mut Progress)) {
        let mut p = self.state.progress.lock().unwrap();
        if self.state.run.load(Ordering::Acquire) == self.run {
            change(&mut p);
        }
        drop(p);
        self.state.version.fetch_add(1, Ordering::AcqRel);
    }

    /// Runs until the screen closes: relays that connect later, or again after
    /// they failed, are asked then. `now`: the newest second asked for.
    pub async fn collect(self, period: StatsPeriod, now: u64) {
        let started = tokio::time::Instant::now();
        while started.elapsed() < self.pace.connecting && self.pool.statuses().iter().any(|s| s.state == ConnState::Connecting) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let mut finished: HashSet<(String, Stream)> = HashSet::new();
        let mut tried: HashMap<String, Tried> = HashMap::new();
        let mut asking: HashSet<String> = HashSet::new();
        let mut work = FuturesUnordered::new();
        let mut settled = false;
        let (mut woken, mut wake_after) = (started, self.pace.again);
        loop {
            let statuses = self.pool.statuses();
            let connected: Vec<(String, u64)> = statuses.iter().filter(|s| s.state == ConnState::Connected).map(|s| (s.url.clone(), s.connection)).collect();
            let urls: Vec<String> = connected.iter().map(|c| c.0.clone()).collect();
            for (url, t) in &mut tried {
                if !urls.contains(url) { t.connection = None; }
            }
            let time = tokio::time::Instant::now();
            for (url, connection) in connected {
                if asking.contains(&url) || tried.get(&url).is_some_and(|t| !t.due(connection, time)) { continue; }
                let streams: Vec<Stream> = self.streams(&url, &urls).into_iter().filter(|s| !finished.contains(&(url.clone(), *s))).collect();
                if streams.is_empty() { continue; }
                self.progress(|p| {
                    p.loading = true;
                    p.no_relay = false;
                    p.failed.remove(&url);
                    if streams.contains(&Stream::Own) { p.asking.insert(url.clone()); }
                });
                asking.insert(url.clone());
                settled = false;
                let now = now + started.elapsed().as_secs();
                work.push(self.relay(url, connection, streams, period.since(now), now));
            }
            // a relay that gave up is otherwise left alone for ten minutes
            if statuses.iter().any(|s| s.state == ConnState::GaveUp) && woken.elapsed() >= wake_after {
                self.pool.retry_given_up();
                woken = time;
                wake_after = (wake_after * 2).min(LONGEST_AGAIN);
            }
            if work.is_empty() && !settled {
                if self.authors(&self.relays(&urls, true)).await.is_err() { return; }
                self.progress(|p| {
                    p.loading = false;
                    p.no_relay = urls.is_empty();
                });
                settled = true;
            }
            tokio::select! {
                Some(answer) = work.next() => {
                    let Ok((url, connection, streams, all)) = answer else { return };
                    asking.remove(&url);
                    self.progress(|p| { p.asking.remove(&url); });
                    finished.extend(streams.into_iter().map(|s| (url.clone(), s)));
                    if all {
                        tried.remove(&url);
                    } else {
                        self.progress(|p| { p.failed.insert(url.clone()); });
                        let wait = Tried::next_wait(tried.get(&url), self.pace.again);
                        tried.insert(url, Tried { connection: Some(connection), at: tokio::time::Instant::now(), wait });
                    }
                }
                _ = tokio::time::sleep(self.pace.look) => {}
            }
        }
    }

    /// One request, tried again after a while when the relay refuses.
    async fn ask(&self, url: &str, filter: &str, limit: usize) -> Answer {
        for wait in self.pace.after_failure.iter().map(Some).chain([None]) {
            // a relay may send a few more than it was asked for
            if let Some(page) = self.pool.raw_page(url, filter, limit * 2, PATIENCE).await {
                tokio::time::sleep(self.pace.between).await;
                return Answer::Page(page);
            }
            if let Some(wait) = wait {
                tokio::time::sleep(*wait).await;
            }
        }
        Answer::Failed
    }

    /// Everything of one stream on one relay that is still missing. False when
    /// the relay did not answer.
    async fn stream(&self, url: &str, stream: Stream, since: u64, now: u64) -> Result<bool, Over> {
        let mut done: Spans = self.book(|b| b.spans.get(&(url.to_string(), stream)).cloned().unwrap_or_default())?;
        let mut largest = LEAST_CAP;
        loop {
            let from = since.max(self.book(|b| b.cut)?);
            let Some((from, to)) = done.newest_gap(from, now + 1) else { return Ok(true) };
            let until = to - 1;
            let filter = stream.filter(&self.me, stream.kinds(), from, until, LIMIT);
            let Answer::Page(mut page) = self.ask(url, &filter, LIMIT).await else { return Ok(false) };
            let times: Vec<u64> = page.iter().filter_map(|m| created_at_of(m)).filter(|t| (from..=until).contains(t)).collect();
            let covered = match times.iter().min() {
                // an answer without anything new is the only sure sign of the end
                None if page.iter().all(|m| created_at_of(m).is_some_and(|t| t + 1 == from)) => from,
                None => return Ok(false),
                Some(oldest) if *oldest < until => {
                    // the oldest second may be cut in the middle: it is asked for again
                    largest = largest.max(times.len());
                    oldest + 1
                }
                Some(_) => {
                    if times.len() >= largest {
                        // this second alone fills an answer
                        for kind in stream.kinds() {
                            let filter = stream.filter(&self.me, &[*kind], until, until, SECOND_LIMIT);
                            let Answer::Page(more) = self.ask(url, &filter, SECOND_LIMIT).await else { return Ok(false) };
                            page.extend(more);
                        }
                    }
                    until
                }
            };
            if !self.take(url, stream, page, covered, to.min(now.saturating_sub(SETTLE))).await? { return Ok(false) }
            done.add(covered, to);
        }
    }

    /// Checks and reduces a page, then notes that [from, to) is known. False: it
    /// could not be written.
    async fn take(&self, url: &str, stream: Stream, page: Vec<String>, from: u64, to: u64) -> Result<bool, Over> {
        let (me, url) = (self.clone(), url.to_string());
        let work = move || {
            let author_of = |id: &str| me.store.note(id).map(|n| n.pubkey);
            let events: Vec<_> = page.iter().filter_map(|m| reduce(&event_of(m)?, &me.me, &author_of)).collect();
            me.store.release_pages();
            let read = events.len() as u32;
            if !me.book(|b| b.add(&events, Some((&url, stream, from, to))))? {
                return Ok(false);
            }
            me.state.progress.lock().unwrap().read += read;
            me.state.version.fetch_add(1, Ordering::AcqRel);
            Ok(true)
        };
        tokio::task::spawn_blocking(work).await.unwrap_or(Err(Over))
    }

    /// Whose posts we answered, where our own event does not say.
    async fn authors(&self, relays: &[String]) -> Result<(), Over> {
        let me = self.clone();
        let look = move || me.book(|b| unknown_authors(b, MOST_IDS));
        let mut missing: Vec<Key> = tokio::task::spawn_blocking(look).await.unwrap_or(Err(Over))?;
        let mut answered = !relays.is_empty();
        for url in relays {
            let mut found: HashSet<Key> = HashSet::new();
            for ids in missing.chunks(IDS) {
                let names: Vec<String> = ids.iter().map(hex::encode).collect();
                let filter = serde_json::json!({"ids": names, "limit": names.len()}).to_string();
                let Some(page) = self.pool.raw_page(url, &filter, IDS * 2, PATIENCE).await else {
                    answered = false;
                    break;
                };
                let events = tokio::task::spawn_blocking(move || page.iter().filter_map(|m| event_of(m)).collect::<Vec<_>>()).await.unwrap_or_default();
                let new: Vec<(Key, Option<Key>)> = events.iter().filter_map(|e| Some((key(&e.id.to_hex())?, key(&e.pubkey.to_hex())))).filter(|e| ids.contains(&e.0)).collect();
                self.book(|b| b.set_authors(&new))?;
                found.extend(new.iter().map(|e| e.0));
                tokio::time::sleep(self.pace.between).await;
            }
            missing.retain(|id| !found.contains(id));
        }
        // nobody has them: do not ask every time
        let lost: Vec<(Key, Option<Key>)> = missing.into_iter().filter(|_| answered).map(|id| (id, None)).collect();
        self.book(|b| b.set_authors(&lost)).map(|_| ())
    }
}
