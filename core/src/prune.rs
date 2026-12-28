//! Keeps the event store below its size limit. LMDB refuses every write once the
//! file is full, so old events are deleted before that, and a store that is full
//! already is brought back.
//!
//! Order: old versions of replaceable events, then posts, and only when that is
//! not enough other people's profiles and lists. In each, what was not used for the
//! longest time goes first: used means on screen (`crate::shown`), or stored when it
//! never was. `created_at` says nothing about that: old posts read again count as
//! new, and profiles are often years old. Reactions, zaps, reposts and votes go with
//! the post they belong to. Events of our own accounts, channels, labels, reports
//! and deletions of posts that are still stored are never deleted.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use nostrdb::{NdbStrVariant, Note, Transaction};

use crate::shown::Shown;
use crate::store::Store;

/// Deleting starts above this share of the limit and stops at `TARGET_PERCENT`.
const START_PERCENT: usize = 80;
const TARGET_PERCENT: usize = 60;
/// Notes read in one transaction: a long one keeps free pages from being reused.
const SCAN: usize = 2000;
/// Notes offered to the writer at once at most; it takes what fits one transaction.
const BATCH: usize = 500;
/// The pause between transactions, in which new events are written.
const PAUSE: Duration = Duration::from_millis(5);

/// When an event is deleted, first to last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    OldVersion,
    Post,
    /// other people's profiles and lists, deletions without a stored target
    Last,
    Never,
}

struct Entry {
    key: u64,
    id: u64,
    /// the newest note key when it was last on screen, else its own
    used: u64,
    rank: Rank,
    /// index into `Scan::links` of what it belongs to (reactions), or is about (deletions)
    links: std::ops::Range<u32>,
    deletion: bool,
    addressable: bool,
}

/// The start of an event id: enough to tell stored events apart here.
fn short(id: &[u8; 32]) -> u64 {
    u64::from_le_bytes(id[..8].try_into().unwrap())
}

fn is_replaceable(kind: u32) -> bool {
    matches!(kind, 0 | 3 | 10_000..=19_999 | 30_000..=39_999)
}

/// Ids named by the tags `names` of a note.
fn named<'a>(n: &Note<'a>, names: &[&str]) -> Vec<u64> {
    n.tags()
        .iter()
        .filter(|t| t.count() >= 2 && t.get(0).and_then(|s| s.str()).is_some_and(|s| names.contains(&s)))
        .filter_map(|t| match t.get(1)?.variant() {
            NdbStrVariant::Id(id) => Some(short(id)),
            NdbStrVariant::Str(_) => None,
        })
        .collect()
}

/// Keys of the notes that may be deleted, in order.
fn plan(store: &Store, shown: &Shown, own: &HashSet<[u8; 32]>) -> Option<Vec<u64>> {
    shown.settle(store);
    let shown = shown.plan();
    let mut entries: Vec<Entry> = vec![];
    let mut links: Vec<u64> = vec![];
    // newest version of each replaceable event: (created_at, index into entries)
    let mut versions: HashMap<u64, (u64, usize)> = HashMap::new();
    let mut key = 0;
    loop {
        let txn = Transaction::new(store.ndb()).ok()?;
        let mut read = 0;
        while let Some(n) = store.ndb().next_note(&txn, key).filter(|_| read < SCAN) {
            read += 1;
            key = n.key()?.as_u64();
            let (kind, created_at) = (n.kind(), n.created_at());
            let from = links.len() as u32;
            let rank = if own.contains(n.pubkey()) || matches!(kind, 40 | 41 | 1984 | 1985) {
                Rank::Never
            } else if is_replaceable(kind) {
                let at = version_of(&n);
                match versions.get(&at).copied() {
                    Some((t, _)) if t > created_at => Rank::OldVersion,
                    // of the same second: which one counts is for the readers to say
                    Some((t, _)) if t == created_at => Rank::Last,
                    old => {
                        if let Some((_, i)) = old {
                            entries[i].rank = Rank::OldVersion;
                        }
                        versions.insert(at, (created_at, entries.len()));
                        Rank::Last
                    }
                }
            } else if kind == 5 {
                links.extend(named(&n, &["e"]));
                Rank::Last
            } else {
                // a reaction names the post it is for last, the others only that one
                match kind {
                    7 => links.extend(named(&n, &["e"]).pop()),
                    6 | 16 | 1018 | 9735 => links.extend(named(&n, &["e"])),
                    _ => {}
                }
                Rank::Post
            };
            let used = shown.get(&key).copied().unwrap_or(key);
            entries.push(Entry { key, id: short(n.id()), used, rank, links: from..links.len() as u32, deletion: kind == 5, addressable: kind >= 30_000 });
        }
        if read < SCAN {
            break;
        }
    }
    // an old version of a drawing or song can be on screen itself (its history, a
    // link to just that one): like a post then
    for e in entries.iter_mut().filter(|e| e.rank == Rank::OldVersion && e.addressable && shown.contains_key(&e.key)) {
        e.rank = Rank::Post;
    }
    drop(shown);
    // only the posts something belongs to or is about
    let wanted: HashSet<u64> = links.iter().copied().collect();
    let posts: HashMap<u64, (Rank, u64)> = entries.iter().filter(|e| wanted.contains(&e.id)).map(|e| (e.id, (e.rank, e.used))).collect();
    drop(wanted);
    for e in entries.iter_mut().filter(|e| !e.links.is_empty() && e.rank != Rank::Never) {
        let to = links[e.links.start as usize..e.links.end as usize].iter().filter_map(|id| posts.get(id)).max();
        match to {
            Some(_) if e.deletion => e.rank = Rank::Never,
            // on what (nearly) always stays: a post like others, as new as that
            Some((Rank::Never | Rank::Last, at)) => e.used = e.used.max(*at),
            Some((rank, at)) => (e.rank, e.used) = (*rank, *at),
            None => {}
        }
    }
    let mut order: Vec<(Rank, u64, u64)> = entries.iter().filter(|e| e.rank != Rank::Never).map(|e| (e.rank, e.used, e.key)).collect();
    drop(entries);
    order.sort_unstable();
    Some(order.into_iter().map(|o| o.2).collect())
}

/// What the versions of a replaceable event have in common.
fn version_of(n: &Note<'_>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    n.kind().hash(&mut h);
    n.pubkey().hash(&mut h);
    if n.kind() >= 30_000 {
        let d = n.tags().iter().find(|t| t.count() >= 2 && t.get(0).and_then(|s| s.str()) == Some("d"));
        match d.and_then(|t| t.get(1)).map(|s| s.variant()) {
            Some(NdbStrVariant::Str(s)) => s.as_bytes().hash(&mut h),
            Some(NdbStrVariant::Id(id)) => hex::encode(id).as_bytes().hash(&mut h),
            None => b"".as_slice().hash(&mut h),
        }
    }
    h.finish()
}

/// Whether so much is stored that events have to be deleted.
pub fn is_due(store: &Store) -> bool {
    store.used_bytes() > store.limit() / 100 * START_PERCENT
}

/// Delete events until the store is well below its limit. `own`: public keys of
/// our accounts, asked again before each step; None stops. Returns how many
/// events were deleted. Blocks for long: not for a thread that has other work.
pub fn run(store: &Store, shown: &Shown, own: impl Fn() -> Option<HashSet<[u8; 32]>>) -> usize {
    let target = store.limit() / 100 * TARGET_PERCENT;
    let mut total = 0;
    'plan: loop {
        let Some(mine) = own() else { return total };
        let Some(keys) = plan(store, shown, &mine) else { return total };
        let mut rest = &keys[..];
        let mut one_by_one = false;
        while !rest.is_empty() {
            let used = store.used_bytes();
            if used <= target {
                break;
            }
            // half of what is expected to be enough, not to go far below the target
            let each = used / keys.len() + 1;
            let size = if one_by_one { 1 } else { ((used - target) / each / 2).clamp(1, BATCH) };
            match own() {
                None => return total,
                // logged in to another account meanwhile
                Some(o) if o != mine => continue 'plan,
                _ => {}
            }
            // came on screen since the plan was made: stays
            shown.settle(store);
            let offered = &rest[..size.min(rest.len())];
            let batch = shown.not_shown_since(offered);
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
                }
                // too much for the pages there are: one at a time, and
                // what does not fit even so is left for the next run
                None if offered.len() > 1 => one_by_one = true,
                None => rest = &rest[1..],
            }
            std::thread::sleep(PAUSE);
        }
        return total;
    }
}
