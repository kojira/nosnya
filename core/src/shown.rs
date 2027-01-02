//! Which stored events were on screen lately, so that pruning (`crate::prune`)
//! deletes what has not been looked at for the longest time.
//!
//! Time is counted in note keys: nostrdb numbers events as they are stored, so
//! "shown when the newest event was number n" and "stored as number n" compare
//! directly, whatever the clocks of the device and of the authors say. No time of
//! viewing is written down. The record stays on the device and is never logged.
//!
//! Showing only notes the ids in memory. The rest (`settle`, `save`) is for a
//! background thread.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::content::Segment;
use crate::store::{FeedNote, Store};

/// In the data directory, next to the store.
pub const FILE: &str = "shown-posts";
/// File: this, then (note key, shown at) as two little-endian u64 each.
const MAGIC: &[u8; 8] = b"nsshown1";
/// Records kept, the latest: 16 bytes each, so the file stays below 500 KB.
const MOST: usize = 30_000;
/// Reports waiting for `settle`: many times what the screens show in between.
const MOST_WAITING: usize = 5_000;
/// A repost shows a post, which quotes one, which says what it answers.
const DEPTH: usize = 3;

#[derive(Default)]
struct Waiting {
    posts: HashSet<String>,
    people: HashSet<String>,
}

#[derive(Default)]
struct Records {
    /// note key -> the newest note key when it was last shown
    at: HashMap<u64, u64>,
    /// shown since pruning last chose what to delete
    fresh: HashSet<u64>,
    changed: bool,
    /// like `at`, but never written down: which posts these are is private
    private: HashMap<u64, u64>,
}

pub struct Shown {
    path: PathBuf,
    waiting: Mutex<Waiting>,
    records: Mutex<Records>,
}

impl Shown {
    /// Without a usable file nothing counts as shown: the order of arrival decides.
    pub fn open(data_dir: &Path, store: &Store) -> Self {
        let path = data_dir.join(FILE);
        let at = std::fs::read(&path).ok().and_then(|b| decode(&b, store.last_note_key()?)).unwrap_or_default();
        Self { path, waiting: Mutex::default(), records: Mutex::new(Records { at, ..Default::default() }) }
    }

    /// These events are on screen. Cheap: for the main thread.
    pub fn posts(&self, ids: Vec<String>) {
        let mut w = self.waiting.lock().unwrap();
        let room = MOST_WAITING.saturating_sub(w.posts.len());
        w.posts.extend(ids.into_iter().take(room));
    }

    /// These events count as just shown until the next call. Only in memory.
    pub fn keep_private(&self, store: &Store, ids: &[String]) {
        let now = store.last_note_key().unwrap_or_default();
        let keys = ids.iter().filter_map(|id| store.note_key(id)).map(|k| (k, now)).collect();
        self.records.lock().unwrap().private = keys;
    }

    /// The name and picture of this person are on screen.
    pub fn person(&self, pubkey: &str) {
        let mut w = self.waiting.lock().unwrap();
        if w.people.len() < MOST_WAITING {
            w.people.insert(pubkey.to_string());
        }
    }

    /// Looks up what was reported, with what the rows show of other events: the
    /// post answered, reposted or quoted, and the profiles behind the names.
    pub fn settle(&self, store: &Store) {
        let Waiting { posts, mut people } = std::mem::take(&mut *self.waiting.lock().unwrap());
        if posts.is_empty() && people.is_empty() {
            return;
        }
        let Some(now) = store.last_note_key() else { return };
        let mut keys = HashSet::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut next: Vec<FeedNote> = posts.iter().filter_map(|id| store.note(id)).collect();
        for depth in 0..=DEPTH {
            for n in std::mem::take(&mut next) {
                if !seen.insert(n.id.clone()) {
                    continue;
                }
                keys.extend(store.note_key(&n.id));
                let inside = embedded(&n, &mut people);
                if depth < DEPTH {
                    next.extend(inside.into_iter().filter_map(|e| e.read(store)));
                }
            }
        }
        keys.extend(people.iter().filter_map(|p| store.profile_note_key(p)));
        let mut r = self.records.lock().unwrap();
        for k in keys {
            r.at.insert(k, now);
            r.fresh.insert(k);
            r.changed = true;
        }
        if r.at.len() > MOST {
            // well below, so that this is rare
            let mut all: Vec<(u64, u64)> = r.at.iter().map(|(k, at)| (*at, *k)).collect();
            all.sort_unstable();
            for (_, k) in &all[..all.len() - MOST / 10 * 9] {
                r.at.remove(k);
                r.fresh.remove(k);
            }
        }
    }

    /// The newest note key when this note was last shown.
    pub(crate) fn used(&self, key: u64) -> Option<u64> {
        let r = self.records.lock().unwrap();
        r.at.get(&key).max(r.private.get(&key)).copied()
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.records.lock().unwrap().at.is_empty()
    }

    /// Notes to delete are chosen now, by what is on record.
    pub(crate) fn start_step(&self) {
        self.records.lock().unwrap().fresh.clear();
    }

    /// Those of `keys` that were not shown since they were chosen.
    pub(crate) fn not_shown_since(&self, keys: &[u64]) -> Vec<u64> {
        let r = self.records.lock().unwrap();
        keys.iter().copied().filter(|k| !r.fresh.contains(k)).collect()
    }

    /// These events are deleted.
    pub(crate) fn forget(&self, keys: &[u64]) {
        let mut r = self.records.lock().unwrap();
        for k in keys {
            r.changed |= r.at.remove(k).is_some();
        }
    }

    /// Writes the record when it changed. What was shown after the last call is
    /// lost when the app is ended, which only makes those posts look older.
    pub fn save(&self) {
        let mut r = self.records.lock().unwrap();
        if !r.changed {
            return;
        }
        let mut out = Vec::with_capacity(MAGIC.len() + r.at.len() * 16);
        out.extend_from_slice(MAGIC);
        for (k, at) in &r.at {
            out.extend_from_slice(&k.to_le_bytes());
            out.extend_from_slice(&at.to_le_bytes());
        }
        // the lock is kept: two savers must not share the temporary file
        let tmp = self.path.with_extension("tmp");
        if std::fs::write(&tmp, out).and_then(|_| std::fs::rename(&tmp, &self.path)).is_ok() {
            r.changed = false;
        }
    }
}

/// Note keys start again in an emptied store: the record must go with it.
pub(crate) fn delete_file(data_dir: &Path) {
    let path = data_dir.join(FILE);
    let _ = std::fs::remove_file(path.with_extension("tmp"));
    let _ = std::fs::remove_file(path);
}

/// None when it is damaged, or about another store (keys that do not exist yet).
fn decode(bytes: &[u8], last_key: u64) -> Option<HashMap<u64, u64>> {
    let (records, rest) = bytes.strip_prefix(MAGIC)?.as_chunks::<16>();
    if !rest.is_empty() || records.len() > MOST {
        return None;
    }
    let number = |b: &[u8]| u64::from_le_bytes(b.try_into().unwrap());
    records
        .iter()
        .map(|r| (number(&r[..8]), number(&r[8..])))
        .map(|(k, at)| (k <= at && at <= last_key).then_some((k, at)))
        .collect()
}

enum Embedded {
    Id(String),
    Address { kind: u32, pubkey: String, identifier: String },
}

impl Embedded {
    fn read(self, store: &Store) -> Option<FeedNote> {
        match self {
            Self::Id(id) => store.note(&id),
            Self::Address { kind, pubkey, identifier } => {
                store.feed(&serde_json::json!({"kinds": [kind], "authors": [pubkey], "#d": [identifier]}), 1, None).ok()?.pop()
            }
        }
    }
}

/// What the row of `n` shows of other events; the people it names go to `people`.
fn embedded(n: &FeedNote, people: &mut HashSet<String>) -> Vec<Embedded> {
    people.insert(n.pubkey.clone());
    let named = |name: &str| n.tags.iter().filter(|t| t.first().is_some_and(|t| t == name)).filter_map(|t| t.get(1).cloned()).collect::<Vec<_>>();
    match n.kind {
        6 | 7 | 16 => named("e").pop().map(Embedded::Id).into_iter().collect(),
        9735 => {
            // the sender signed the request in the receipt; the receipt is the wallet's
            let request = named("description").pop().and_then(|d| serde_json::from_str::<serde_json::Value>(&d).ok());
            people.extend(request.and_then(|r| Some(r.get("pubkey")?.as_str()?.to_string())));
            named("e").pop().map(Embedded::Id).into_iter().collect()
        }
        // drawings and songs: their content is no text
        30_000..=39_999 => vec![],
        _ => {
            let mut out: Vec<Embedded> = crate::engine::parent_of(&n.tags).map(Embedded::Id).into_iter().collect();
            for s in crate::content::parse(&n.content, &n.tags) {
                match s {
                    Segment::Quote { id, .. } | Segment::Song { id } => out.push(Embedded::Id(id)),
                    Segment::Addr { kind, pubkey, identifier, .. } => out.push(Embedded::Address { kind, pubkey, identifier }),
                    Segment::Mention { pubkey, .. } => {
                        people.insert(pubkey);
                    }
                    _ => {}
                }
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(records: &[(u64, u64)]) -> Vec<u8> {
        let mut b = MAGIC.to_vec();
        for (k, at) in records {
            b.extend(k.to_le_bytes());
            b.extend(at.to_le_bytes());
        }
        b
    }

    #[test]
    fn damaged_records_are_not_used() {
        let good = file(&[(1, 5), (3, 3)]);
        assert_eq!(decode(&good, 5), Some(HashMap::from([(1, 5), (3, 3)])));
        assert_eq!(decode(b"", 5), None);
        assert_eq!(decode(b"something else", 5), None);
        assert_eq!(decode(&good[..good.len() - 1], 5), None, "cut off");
        assert_eq!(decode(&good, 4), None, "of another store");
        assert_eq!(decode(&file(&[(6, 5)]), 9), None, "shown before it was stored");
        assert_eq!(decode(&file(&vec![(1, 1); MOST + 1]), 5), None, "too long");
    }

    #[test]
    fn the_record_stays_small() {
        let dir = std::env::temp_dir().join(format!("nosnya-shown-small-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(dir.join("ndb").to_str().unwrap(), 8 << 20).unwrap();
        let shown = Shown::open(&dir, &store);
        shown.posts((0..MOST_WAITING * 2).map(|i| i.to_string()).collect());
        assert_eq!(shown.waiting.lock().unwrap().posts.len(), MOST_WAITING);
        shown.records.lock().unwrap().at = (0..=MOST as u64).map(|k| (k, k)).collect();
        shown.settle(&store);
        let at = &shown.records.lock().unwrap().at;
        assert!(at.len() < MOST && at.contains_key(&(MOST as u64)) && !at.contains_key(&0), "the oldest go");
        let _ = std::fs::remove_dir_all(dir);
    }
}
