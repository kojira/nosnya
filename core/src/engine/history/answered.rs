//! What the relays have answered for, kept over restarts: for each list and relay
//! the stretches of time. Only that; the posts are in nostrdb.
//!
//! A stretch kept by mistake hides posts, one dropped by mistake is asked for again:
//! in doubt everything goes. Each relay is kept on its own, so one that was away is
//! still asked later, and choosing other relays does not throw away the rest.
//!
//! Order on disk: a stretch is written after its posts can be read from nostrdb, and
//! the file is deleted before posts are (`start_deleting`). The file also names the
//! newest post there was: a store that does not have it is another one, or older.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::Spans;
use crate::store::Store;

/// In the data directory, next to the store.
pub(in crate::engine) const FILE: &str = "answered-times";
/// The first line, with the version of the format. Then a checksum, then JSON.
const MAGIC: &str = "nsanswered1";
/// Asked again after this: posts can reach a relay days after the time they bear
/// (written offline, copied from another relay). At most one more request per page
/// and list in three days, while what is stored is on screen already.
const RECHECK: u64 = 3 * 86_400;
/// The newest part is asked for again: clocks differ and posts take a while to
/// spread. The same as for subscriptions that go on.
const OVERLAP: u64 = crate::engine::SINCE_OVERLAP;
/// Answers this close together count as one, so that neighbouring pages join.
const SAME_TIME: u64 = 6 * 3600;
const MOST_LISTS: usize = 200;
const MOST_RELAYS: usize = 16;
const MOST_SPANS: usize = 32;

/// [from, to) and when it was asked for.
type Answer = (u64, u64, u64);

#[derive(Clone, Default, Serialize, Deserialize)]
struct List {
    /// counts up with each use of any list
    used: u64,
    /// hash of the relay URL -> newest first
    relays: BTreeMap<String, Vec<Answer>>,
}

#[derive(Serialize, Deserialize)]
struct Contents {
    /// key and id of the newest note
    newest: (u64, String),
    lists: HashMap<String, List>,
}

#[derive(Default)]
struct State {
    lists: HashMap<String, List>,
    used: u64,
    changed: bool,
    save_planned: bool,
    /// posts are being deleted: nothing is noted
    deleting: bool,
    /// moves when everything is dropped: answers to older questions do not count
    generation: u64,
}

pub(in crate::engine) struct Answered {
    path: PathBuf,
    state: Mutex<State>,
    /// held while the file is written or deleted (taken before `state`)
    file: Mutex<()>,
}

fn hash(text: &str) -> String {
    hex::encode(&Sha256::digest(text.as_bytes())[..16])
}

fn note(answers: &mut Vec<Answer>, from: u64, to: u64, asked: u64) {
    if from >= to {
        return;
    }
    let mut all = vec![(from, to, asked - asked % SAME_TIME)];
    for a in answers.drain(..) {
        // what is left of older answers on both sides
        if a.0 < from {
            all.push((a.0, a.1.min(from), a.2));
        }
        if a.1 > to {
            all.push((a.0.max(to), a.1, a.2));
        }
    }
    all.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
    for a in all {
        match answers.last_mut() {
            Some(newer) if newer.0 == a.1 && newer.2 == a.2 => newer.0 = a.0,
            _ => answers.push(a),
        }
    }
    answers.truncate(MOST_SPANS);
}

impl Answered {
    pub(in crate::engine) fn open(data_dir: &Path, store: &Store) -> Self {
        let path = data_dir.join(FILE);
        let lists = std::fs::read(&path).ok().and_then(|b| decode(&b)).filter(|c| store.note_id_at(c.newest.0).as_ref() == Some(&c.newest.1)).map(|c| c.lists);
        if lists.is_none() {
            delete_file(data_dir);
        }
        let lists = lists.unwrap_or_default();
        let used = lists.values().map(|l| l.used).max().unwrap_or(0);
        Self { path, state: Mutex::new(State { lists, used, ..Default::default() }), file: Mutex::default() }
    }

    /// To be handed to `add` with what is answered from now on.
    pub(in crate::engine) fn generation(&self) -> u64 {
        self.state.lock().unwrap().generation
    }

    /// The stretches of `list` every one of `relays` has answered for.
    pub(super) fn spans(&self, list: &str, relays: &[String], now: u64) -> Spans {
        let mut state = self.state.lock().unwrap();
        state.used += 1;
        let used = state.used;
        let Some(l) = state.lists.get_mut(list) else { return Spans::default() };
        l.used = used;
        let mut all: Option<Spans> = None;
        for r in relays {
            let mut one = Spans::default();
            // (asked later than now: the clock was wrong then, or is now)
            for a in l.relays.get(&hash(r)).into_iter().flatten().filter(|a| a.2 <= now && now - a.2 < RECHECK && a.1 <= now) {
                one.add(a.0, a.1);
            }
            all = Some(match all {
                Some(before) => before.both(&one),
                None => one,
            });
        }
        all.unwrap_or_default()
    }

    /// `relay` has answered for [from, to) at `asked`, and its posts are stored.
    /// True: `save` has to be called in a while.
    pub(in crate::engine) fn add(&self, generation: u64, list: &str, relay: &str, (from, to): (u64, u64), asked: u64) -> bool {
        let to = to.min(asked.saturating_sub(OVERLAP));
        let mut guard = self.state.lock().unwrap();
        let state = &mut *guard;
        if state.deleting || state.generation != generation || from >= to {
            return false;
        }
        state.used += 1;
        if state.lists.len() >= MOST_LISTS && !state.lists.contains_key(list) {
            if let Some(oldest) = state.lists.iter().min_by_key(|(_, l)| l.used).map(|(k, _)| k.clone()) {
                state.lists.remove(&oldest);
            }
        }
        let l = state.lists.entry(list.to_string()).or_default();
        l.used = state.used;
        let relay = hash(relay);
        if l.relays.len() >= MOST_RELAYS && !l.relays.contains_key(&relay) {
            // the one asked longest ago
            if let Some(oldest) = l.relays.iter().min_by_key(|(_, a)| a.iter().map(|a| a.2).max()).map(|(k, _)| k.clone()) {
                l.relays.remove(&oldest);
            }
        }
        note(l.relays.entry(relay).or_default(), from, to, asked);
        state.changed = true;
        !std::mem::replace(&mut state.save_planned, true)
    }

    /// Writes the file when something was added. Blocks.
    pub(in crate::engine) fn save(&self, store: &Store) {
        let _file = self.file.lock().unwrap();
        let lists = {
            let mut state = self.state.lock().unwrap();
            state.save_planned = false;
            if !state.changed || state.deleting {
                return;
            }
            state.changed = false;
            state.lists.clone()
        };
        let newest = store.last_note_key().and_then(|k| Some((k, store.note_id_at(k)?)));
        let Some(body) = newest.and_then(|newest| serde_json::to_string(&Contents { newest, lists }).ok()) else { return };
        let tmp = self.path.with_extension("tmp");
        let write = || -> std::io::Result<()> {
            use std::io::Write;
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(format!("{MAGIC}\n{}\n{body}", hash(&body)).as_bytes())?;
            f.sync_all()?;
            std::fs::rename(&tmp, &self.path)
        };
        if write().is_err() {
            self.state.lock().unwrap().changed = true;
        }
    }

    /// Posts are about to be deleted: drops everything, first on disk, and notes
    /// nothing until `deleted`. False: the file is still there, do not delete.
    pub(in crate::engine) fn start_deleting(&self) -> bool {
        self.drop_all(true)
    }

    pub(in crate::engine) fn deleted(&self) {
        let mut state = self.state.lock().unwrap();
        state.deleting = false;
        // what was asked meanwhile may have been deleted again
        state.generation += 1;
    }

    /// Something relays sent may be missing on the device.
    pub(in crate::engine) fn forget(&self) {
        self.drop_all(false);
    }

    fn drop_all(&self, deleting: bool) -> bool {
        let _file = self.file.lock().unwrap();
        {
            let mut state = self.state.lock().unwrap();
            state.lists.clear();
            state.changed = false;
            state.generation += 1;
            state.deleting |= deleting;
        }
        let Some(dir) = self.path.parent() else { return false };
        delete_file(dir);
        // also when the power goes now
        let _ = std::fs::File::open(dir).and_then(|d| d.sync_all());
        !self.path.exists()
    }
}

pub(in crate::engine) fn delete_file(data_dir: &Path) {
    let path = data_dir.join(FILE);
    let _ = std::fs::remove_file(path.with_extension("tmp"));
    let _ = std::fs::remove_file(path);
}

/// None when it is damaged or of another version.
fn decode(bytes: &[u8]) -> Option<Contents> {
    let (magic, rest) = std::str::from_utf8(bytes).ok()?.split_once('\n')?;
    let (sum, body) = rest.split_once('\n')?;
    if magic != MAGIC || sum != hash(body) {
        return None;
    }
    serde_json::from_str(body).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn answered(name: &str) -> (Answered, Store, PathBuf) {
        let dir = crate::disk_cache::tests::temp_dir(name);
        let store = Store::open(dir.join("ndb").to_str().unwrap(), 8 << 20).unwrap();
        (Answered::open(&dir, &store), store, dir)
    }

    fn relays(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn every_relay_in_use_has_to_have_answered() {
        let (a, _store, dir) = answered("answered-relays");
        a.add(0, "l", "a", (100, 900), NOW);
        a.add(0, "l", "b", (500, 2000), NOW);
        assert_eq!(a.spans("l", &relays(&["a"]), NOW).0, [(100, 900)]);
        assert_eq!(a.spans("l", &relays(&["a", "b"]), NOW).0, [(500, 900)]);
        assert!(a.spans("l", &relays(&["a", "b", "c"]), NOW).0.is_empty());
        assert!(a.spans("l", &[], NOW).0.is_empty(), "no relay, no answer");
        assert!(a.spans("other", &relays(&["a"]), NOW).0.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_newest_part_old_answers_and_wrong_clocks_do_not_count() {
        let (a, _store, dir) = answered("answered-clock");
        let one = relays(&["a"]);
        a.add(0, "l", "a", (100, NOW + 1), NOW);
        assert_eq!(a.spans("l", &one, NOW).0, [(100, NOW - OVERLAP)]);
        assert!(a.spans("l", &one, NOW - 86_400).0.is_empty(), "the clock went back");
        assert!(a.spans("l", &one, NOW + RECHECK).0.is_empty(), "asked again");
        // only the part asked for again is fresh
        a.add(0, "l", "a", (500, 800), NOW + RECHECK);
        assert_eq!(a.spans("l", &one, NOW + RECHECK).0, [(500, 800)]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn there_are_limits() {
        let (a, _store, dir) = answered("answered-limits");
        for i in 0..MOST_LISTS as u64 + 5 {
            a.add(0, &format!("l{i}"), "a", (100, 200), NOW);
            // the first one stays in use
            a.spans("l0", &relays(&["a"]), NOW);
        }
        for i in 0..100 {
            a.add(0, "l0", "a", (1000 + i * 10, 1005 + i * 10), NOW);
            a.add(0, "l0", &format!("r{i}"), (1, 2), NOW);
        }
        let state = a.state.lock().unwrap();
        assert_eq!(state.lists.len(), MOST_LISTS);
        assert!(!state.lists.contains_key("l1"));
        let l = &state.lists["l0"];
        assert!(l.relays.len() <= MOST_RELAYS && l.relays.values().all(|a| a.len() <= MOST_SPANS));
        drop(state);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn nothing_is_noted_while_posts_are_deleted() {
        let (a, _store, dir) = answered("answered-deleting");
        let before = a.generation();
        assert!(a.add(before, "l", "a", (100, 200), NOW));
        assert!(a.start_deleting());
        let meanwhile = a.generation();
        assert!(!a.add(meanwhile, "l", "a", (100, 200), NOW));
        a.deleted();
        assert!(!a.add(before, "l", "a", (100, 200), NOW), "asked before");
        assert!(!a.add(meanwhile, "l", "a", (100, 200), NOW), "asked while posts were deleted");
        assert!(a.spans("l", &relays(&["a"]), NOW).0.is_empty());
        a.add(a.generation(), "l", "a", (100, 200), NOW);
        assert_eq!(a.spans("l", &relays(&["a"]), NOW).0, [(100, 200)]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn damaged_files_are_not_used() {
        let body = serde_json::to_string(&Contents { newest: (1, "a".into()), lists: HashMap::new() }).unwrap();
        let good = format!("{MAGIC}\n{}\n{body}", hash(&body));
        assert!(decode(good.as_bytes()).is_some());
        assert!(decode(&good.as_bytes()[..good.len() - 1]).is_none(), "cut off");
        assert!(decode(good.replace(MAGIC, "nsanswered0").as_bytes()).is_none(), "another version");
        assert!(decode(good.replace("\"a\"", "\"b\"").as_bytes()).is_none(), "changed");
        assert!(decode(b"").is_none() && decode(&[0xff; 40]).is_none());
    }
}
