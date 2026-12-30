//! Asks the relays already in use for the account's own past events and those
//! addressed to it: one request at a time on each relay, newest first.
use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use super::super::history::Spans;
use super::super::Signer;
use super::records::{event_of, key, reduce, Book, Key, Stream};
use super::{StatsPeriod, StatsState};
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
const SAVE_EVERY: u32 = 20;
const IDS: usize = 100;
/// Looked up at most each time.
const MOST_IDS: usize = 3000;

/// How long to wait, between requests and after a refusal.
#[derive(Clone)]
pub(super) struct Pace {
    pub between: Duration,
    pub after_failure: Vec<Duration>,
    pub connecting: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            between: Duration::from_millis(250),
            after_failure: [3, 10, 30].map(Duration::from_secs).to_vec(),
            connecting: Duration::from_secs(8),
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

    fn connected(&self) -> Vec<String> {
        self.pool.statuses().into_iter().filter(|s| s.state == ConnState::Connected).map(|s| s.url).collect()
    }

    /// The connected relays for one direction of our relay list, or all of them
    /// when none is on it.
    fn relays(&self, connected: &[String], write: bool) -> Vec<String> {
        let list = self.store.relay_list(&self.me).unwrap_or_default();
        let ours: Vec<String> = connected.iter().filter(|u| list.iter().any(|(l, r, w)| l == *u && if write { *w } else { *r })).cloned().collect();
        if ours.is_empty() { connected.to_vec() } else { ours }
    }

    /// `now`: the newest second asked for.
    pub async fn collect(self, period: StatsPeriod, now: u64) {
        let started = tokio::time::Instant::now();
        while started.elapsed() < self.pace.connecting && self.pool.statuses().iter().any(|s| s.state == ConnState::Connecting) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let connected = self.connected();
        let (write, read) = (self.relays(&connected, true), self.relays(&connected, false));
        let work = connected.iter().map(|url| {
            let (url, me) = (url.clone(), &self);
            let mut streams = vec![];
            if write.contains(&url) { streams.extend([Stream::Own, Stream::ZapsSent]); }
            if read.contains(&url) { streams.push(Stream::ToMe); }
            async move {
                for stream in streams {
                    let done = me.stream(&url, stream, period.since(now), now).await?;
                    // not every relay can look for the sender of a Zap
                    if !done && stream != Stream::ZapsSent {
                        me.state.progress.lock().unwrap().failed.insert(url.clone());
                        break;
                    }
                }
                Ok(())
            }
        });
        let ended: Result<Vec<()>, Over> = futures_util::future::join_all(work).await.into_iter().collect();
        if ended.is_err() || self.authors(&write).await.is_err() {
            return;
        }
        self.save().await;
        let mut p = self.state.progress.lock().unwrap();
        if self.state.run.load(Ordering::Acquire) == self.run {
            p.loading = false;
            p.no_relay = connected.is_empty();
        }
        drop(p);
        self.state.version.fetch_add(1, Ordering::AcqRel);
    }

    async fn save(&self) {
        let me = self.clone();
        let _ = tokio::task::spawn_blocking(move || me.book(Book::save)).await;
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
        let mut pages = 0;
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
            self.take(url, stream, page, covered, to.min(now.saturating_sub(SETTLE))).await?;
            done.add(covered, to);
            pages += 1;
            if pages % SAVE_EVERY == 0 {
                self.save().await;
            }
        }
    }

    /// Checks and reduces a page, then notes that [from, to) is known.
    async fn take(&self, url: &str, stream: Stream, page: Vec<String>, from: u64, to: u64) -> Result<(), Over> {
        let (me, url) = (self.clone(), url.to_string());
        let work = move || {
            let author_of = |id: &str| me.store.note(id).map(|n| n.pubkey);
            let events: Vec<_> = page.iter().filter_map(|m| reduce(&event_of(m)?, &me.me, &author_of)).collect();
            me.store.release_pages();
            let read = events.len() as u32;
            me.book(|b| {
                b.add(events);
                b.cover(&url, stream, from, to);
            })?;
            me.state.progress.lock().unwrap().read += read;
            me.state.version.fetch_add(1, Ordering::AcqRel);
            Ok(())
        };
        tokio::task::spawn_blocking(work).await.unwrap_or(Err(Over))
    }

    /// Whose posts we answered, where our own event does not say.
    async fn authors(&self, relays: &[String]) -> Result<(), Over> {
        let mut missing: Vec<Key> = self.book(|b| b.unknown_authors())?;
        missing.truncate(MOST_IDS);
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
                self.book(|b| {
                    for e in events {
                        if let Some(id) = key(&e.id.to_hex()).filter(|id| ids.contains(id)) {
                            b.set_author(id, key(&e.pubkey.to_hex()));
                            found.insert(id);
                        }
                    }
                })?;
                tokio::time::sleep(self.pace.between).await;
            }
            missing.retain(|id| !found.contains(id));
        }
        // nobody has them: do not ask every time
        self.book(|b| if answered { missing.into_iter().for_each(|id| b.set_author(id, None)) })
    }
}
