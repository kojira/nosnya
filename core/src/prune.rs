//! Keeps the event store below its size limit. LMDB refuses every write once the
//! file is full, so old events are deleted before that, and a store that is full
//! already is brought back.
//!
//! Order: posts and old versions of replaceable events, and only when that is not
//! enough other people's profiles and lists. In both, what was not used for the
//! longest time goes first: used means on screen (`crate::shown`), or stored when it
//! never was. `created_at` says nothing about that: old posts read again count as
//! new, and profiles are often years old. Reactions, zaps, reposts and votes go with
//! the post they belong to. Events of our own accounts, channels, labels, reports
//! and deletions of posts that are still stored are never deleted.
//!
//! The store is not read as a whole: note keys are the order of arrival, so notes
//! are read a few at a time from the oldest on, and what was used later waits until
//! that point is reached. The indexes tell what belongs to a note. What was read is
//! taken out of memory again right away (`Ndb::release_pages`).

use std::collections::{BTreeSet, HashSet};
use std::time::{Duration, Instant};

use nostrdb::{Filter, NdbStrVariant, Note, Transaction};

use crate::shown::Shown;
use crate::store::Store;

/// Deleting starts above this share of the limit and stops at `TARGET_PERCENT`:
/// little at a time, so that it is done soon.
const START_PERCENT: usize = 80;
const TARGET_PERCENT: usize = 78;
/// Above this there may soon be no room for new events.
const CROWDED_PERCENT: usize = 90;
/// Notes looked at in one transaction: a long one keeps free pages from being reused.
const SCAN: usize = 2000;
/// About as many notes as the writer deletes in one transaction.
const BATCH: usize = 100;
/// What deleting a note is taken to free until it was measured: rather too much.
const NOTE_BYTES: usize = 8 << 10;
/// Notes looked at until what was read is taken out of memory.
const RELEASE: usize = 32;
/// Events belonging to one post, or versions of one event, read at once.
const MOST_RELATED: i32 = 500;
/// The pause between transactions, in which new events are written.
const PAUSE: Duration = Duration::from_millis(5);
/// Kinds that belong to the post they name.
const REACTIONS: [u64; 5] = [6, 7, 16, 1018, 9735];

/// When an event is deleted. With the newest note key when it was last on screen,
/// else its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Turn {
    Post(u64),
    /// other people's profiles and lists, deletions without a stored target
    Last(u64),
    Never,
    /// together with the post it belongs to
    WithTarget,
}

/// How far the notes were gone through, from the oldest on.
#[derive(Default)]
struct Walk {
    /// the last note key looked at
    at: u64,
    /// (used, note key) of notes that were passed but used later than they were stored
    later: BTreeSet<(u64, u64)>,
}

/// Remembers where to go on, so that the oldest notes are not read each time.
#[derive(Default)]
pub struct Pruner {
    posts: Walk,
    last: Walk,
    own: HashSet<[u8; 32]>,
}

fn is_replaceable(kind: u32) -> bool {
    matches!(kind, 0 | 3 | 10_000..=19_999 | 30_000..=39_999)
}

/// The posts a reaction belongs to, or a deletion is about.
fn targets(n: &Note<'_>) -> Vec<[u8; 32]> {
    let mut ids: Vec<[u8; 32]> = match n.kind() {
        5 | 6 | 7 | 16 | 1018 | 9735 => n
            .tags()
            .iter()
            .filter(|t| t.count() >= 2 && t.get(0).and_then(|s| s.str()) == Some("e"))
            .filter_map(|t| match t.get(1)?.variant() {
                NdbStrVariant::Id(id) => Some(*id),
                NdbStrVariant::Str(_) => None,
            })
            .collect(),
        _ => vec![],
    };
    // a reaction names the post it is for last, the others only that one
    if n.kind() == 7 && ids.len() > 1 {
        ids.drain(..ids.len() - 1);
    }
    ids
}

/// What tells apart the events of one author and kind that do not replace each other.
fn identifier(n: &Note<'_>) -> String {
    let d = n.tags().iter().find(|t| t.count() >= 2 && t.get(0).and_then(|s| s.str()) == Some("d"));
    match d.and_then(|t| t.get(1)).map(|s| s.variant()) {
        Some(NdbStrVariant::Str(s)) => s.to_string(),
        Some(NdbStrVariant::Id(id)) => hex::encode(id),
        None => String::new(),
    }
}

/// For a few elements: the usual size is a megabyte, made anew for each note.
fn small_filter() -> nostrdb::FilterBuilder {
    Filter::new_with_capacity(1)
}

/// One look at the store.
struct Look<'a> {
    store: &'a Store,
    txn: &'a Transaction,
    shown: &'a Shown,
    own: &'a HashSet<[u8; 32]>,
}

impl<'a> Look<'a> {
    fn query(&self, filter: Filter) -> Vec<Note<'a>> {
        self.store.ndb().query(self.txn, &[filter], MOST_RELATED).map(|r| r.into_iter().map(|r| r.note).collect()).unwrap_or_default()
    }

    /// Other versions of a replaceable event: newer ones, or older ones.
    fn versions(&self, n: &Note<'_>, newer: bool) -> Vec<Note<'a>> {
        let (kind, at) = (n.kind(), n.created_at());
        let f = small_filter().authors([n.pubkey()]).kinds([kind as u64]);
        // one newer version is enough to know, unless they have identifiers
        let f = if newer { f.since(at.saturating_add(1)) } else { f.until(at) };
        let mut f = f.limit(if newer && kind < 30_000 { 1 } else { MOST_RELATED as u64 });
        let name = (kind >= 30_000).then(|| identifier(n));
        let mut found = self.query(f.build());
        found.retain(|v| if newer { v.created_at() > at } else { v.created_at() < at });
        found.retain(|v| name.as_ref().is_none_or(|name| identifier(v) == *name));
        found
    }

    /// When a note goes, whatever it belongs to.
    fn alone(&self, n: &Note<'_>, key: u64) -> Turn {
        let kind = n.kind();
        let shown = self.shown.used(key);
        let used = shown.unwrap_or(key);
        if self.own.contains(n.pubkey()) || matches!(kind, 40 | 41 | 1984 | 1985) {
            Turn::Never
        } else if kind == 5 {
            Turn::Last(used)
        } else if is_replaceable(kind) {
            if self.versions(n, true).is_empty() {
                Turn::Last(used)
            } else if kind >= 30_000 {
                // an old version of a drawing or song can be on screen itself (its
                // history, a link to just that one): like a post
                Turn::Post(used)
            } else {
                Turn::Post(key)
            }
        } else {
            Turn::Post(used)
        }
    }

    fn turn(&self, n: &Note<'_>, key: u64) -> Turn {
        let turn = self.alone(n, key);
        if turn == Turn::Never {
            return turn;
        }
        let mut stays = None;
        let mut goes = false;
        for id in targets(n) {
            let Ok(to) = self.store.ndb().get_note_by_id(self.txn, &id) else { continue };
            if n.kind() == 5 {
                return Turn::Never;
            }
            let Some(to_key) = to.key().map(|k| k.as_u64()) else { continue };
            match self.alone(&to, to_key) {
                Turn::Post(_) | Turn::WithTarget => goes = true,
                Turn::Last(_) | Turn::Never => stays = stays.max(Some(self.shown.used(to_key).unwrap_or(to_key))),
            }
        }
        match (stays, goes, turn) {
            // on what (nearly) always stays: a post like others, as new as that
            (Some(at), _, Turn::Post(used)) => Turn::Post(used.max(at)),
            (None, true, _) => Turn::WithTarget,
            _ => turn,
        }
    }

    /// Adds a post to `out` after everything that belongs to nothing else. False
    /// when that was too much at once: the post has to wait.
    fn take(&self, id: [u8; 32], key: u64, newest: u64, out: &mut Vec<u64>) -> bool {
        let mut taken = HashSet::from([id]);
        let mut posts = vec![(id, key)];
        let mut i = 0;
        let mut all = true;
        while let Some((id, _)) = posts.get(i).copied() {
            i += 1;
            let found = self.query(small_filter().event(&id).kinds(REACTIONS).limit(MOST_RELATED as u64).build());
            all &= found.len() < MOST_RELATED as usize;
            for r in found {
                let Some(key) = r.key().map(|k| k.as_u64()).filter(|k| *k < newest) else { continue };
                let to = targets(&r);
                let elsewhere = |t: &[u8; 32]| !taken.contains(t) && self.store.ndb().get_notekey_by_id(self.txn, t).is_ok();
                if self.own.contains(r.pubkey()) || !to.contains(&id) || to.iter().any(elsewhere) {
                    continue;
                }
                if taken.insert(*r.id()) {
                    posts.push((*r.id(), key));
                }
            }
        }
        // the post itself last: stopped in between, the rest is still found by it
        let from = usize::from(!all);
        out.extend(posts[from..].iter().rev().map(|p| p.1));
        // (nothing but events that cannot go: do not wait for them)
        if !all && posts.len() == 1 {
            out.push(key);
            return true;
        }
        all
    }
}

impl Walk {
    /// The next notes to delete. None when there are none left.
    fn next(&mut self, look: &Look<'_>, last: bool) -> Option<Vec<u64>> {
        let ndb = look.store.ndb();
        let newest = look.store.last_note_key_in(look.txn)?;
        let mut out = vec![];
        let mut read = 0;
        while read < SCAN && out.len() < BATCH {
            read += 1;
            if read % RELEASE == 0 {
                ndb.release_pages();
            }
            // what was used up to here goes before what comes next
            let due = self.later.first().copied().filter(|l| l.0 <= self.at);
            let n = match due {
                Some(l) => {
                    self.later.remove(&l);
                    ndb.get_note_by_key(look.txn, nostrdb::NoteKey::new(l.1)).ok()
                }
                // the newest note is never deleted, its key must not be used again
                None => match ndb.next_note(look.txn, self.at).filter(|n| n.key().is_some_and(|k| k.as_u64() < newest)) {
                    Some(n) => {
                        self.at = n.key()?.as_u64();
                        Some(n)
                    }
                    None if self.later.first().is_some_and(|l| l.0 <= newest) => {
                        self.at = self.at.max(self.later.first()?.0);
                        continue;
                    }
                    None if out.is_empty() => return None,
                    None => break,
                },
            };
            let Some(n) = n else { continue };
            let key = n.key()?.as_u64();
            if !last && is_replaceable(n.kind()) && !look.own.contains(n.pubkey()) {
                // versions that were the latest when they were passed
                for old in look.versions(&n, false) {
                    if let Some(k) = old.key().map(|k| k.as_u64()).filter(|k| *k < self.at) {
                        self.consider(look, &old, k, newest, last, &mut out);
                    }
                }
            }
            self.consider(look, &n, key, newest, last, &mut out);
        }
        let mut seen = HashSet::new();
        out.retain(|k| seen.insert(*k));
        Some(out)
    }

    fn consider(&mut self, look: &Look<'_>, n: &Note<'_>, key: u64, newest: u64, last: bool, out: &mut Vec<u64>) {
        let used = match look.turn(n, key) {
            Turn::Post(used) if !last => used,
            Turn::Last(used) if last => used,
            _ => return,
        };
        if used > self.at || !look.take(*n.id(), key, newest, out) {
            self.later.insert((used, key));
        }
    }
}

/// Whether so much is stored that events have to be deleted.
pub fn is_due(store: &Store) -> bool {
    store.used_bytes() > store.limit() / 100 * START_PERCENT
}

/// Whether enough was deleted.
pub fn is_done(store: &Store) -> bool {
    store.used_bytes() <= store.limit() / 100 * TARGET_PERCENT
}

/// Whether deleting should not wait.
pub fn is_crowded(store: &Store) -> bool {
    store.used_bytes() > store.limit() / 100 * CROWDED_PERCENT
}

/// Delete events until the store is below its limit, see `Pruner::run`.
pub fn run(store: &Store, shown: &Shown, own: impl Fn() -> Option<HashSet<[u8; 32]>>) -> usize {
    Pruner::default().run(store, shown, own, None)
}

impl Pruner {
    /// Delete events until there are few enough, or until `end`, which is looked at
    /// after each step: one is always done. `own`: public keys of our accounts, asked
    /// again before each step; None stops. Returns how many events were deleted.
    /// Blocks: not for a thread that has other work.
    pub fn run(&mut self, store: &Store, shown: &Shown, own: impl Fn() -> Option<HashSet<[u8; 32]>>, end: Option<Instant>) -> usize {
        let mut total = 0;
        while !is_done(store) {
            let Some(mine) = own() else { break };
            if mine != self.own {
                // logged in to another account meanwhile
                *self = Self { own: mine, ..Self::default() };
            }
            shown.settle(store);
            shown.start_step();
            let Ok(txn) = Transaction::new(store.ndb()) else { break };
            let look = Look { store, txn: &txn, shown, own: &self.own };
            let mut last = false;
            let mut keys = self.posts.next(&look, last);
            if keys.is_none() {
                last = true;
                keys = self.last.next(&look, last);
            }
            drop(txn);
            store.ndb().release_pages();
            let Some(keys) = keys else { break };
            total += self.delete(store, shown, &own, last, &keys);
            if end.is_some_and(|t| Instant::now() >= t) {
                break;
            }
        }
        total
    }

    fn delete(&mut self, store: &Store, shown: &Shown, own: &impl Fn() -> Option<HashSet<[u8; 32]>>, last: bool, keys: &[u64]) -> usize {
        let walk = if last { &mut self.last } else { &mut self.posts };
        let mut total = 0;
        let mut rest = keys;
        let mut one_by_one = false;
        let mut each = NOTE_BYTES;
        let target = store.limit() / 100 * TARGET_PERCENT;
        while !rest.is_empty() {
            let used = store.used_bytes();
            if used <= target {
                break;
            }
            // half of what is expected to be enough, not to go far below the target
            let size = if one_by_one { 1 } else { ((used - target) / each / 2).clamp(1, rest.len()) };
            if own().is_none_or(|o| o != self.own) {
                // whose events these are has to be looked at again
                break;
            }
            shown.settle(store);
            let offered = &rest[..size];
            // came on screen since they were chosen: stay
            let batch = shown.not_shown_since(offered);
            walk.later.extend(offered.iter().filter(|k| !batch.contains(k)).map(|k| (shown.used(*k).unwrap_or(*k), *k)));
            if batch.is_empty() {
                rest = &rest[offered.len()..];
                continue;
            }
            match store.ndb().delete_notes(&batch) {
                Some((done, deleted)) => {
                    total += deleted;
                    let done = done.max(1);
                    shown.forget(&batch[..done]);
                    // up to the first one that is still to do
                    let next = batch.get(done).and_then(|k| offered.iter().position(|o| o == k));
                    rest = &rest[next.unwrap_or(offered.len())..];
                    one_by_one = false;
                    if let Some(freed) = used.saturating_sub(store.used_bytes()).checked_div(deleted) {
                        each = freed.clamp(256, NOTE_BYTES);
                    }
                }
                // too much for the pages there are: one at a time, and
                // what does not fit even so is left for the next start
                None if offered.len() > 1 => one_by_one = true,
                None => rest = &rest[1..],
            }
            std::thread::sleep(PAUSE);
        }
        // passed already, but not dealt with
        walk.later.extend(rest.iter().map(|k| (shown.used(*k).unwrap_or(*k), *k)));
        total
    }
}
