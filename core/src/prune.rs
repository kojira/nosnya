//! Keeps the event store below its size limit. LMDB refuses every write once the
//! file is full, so old events are deleted before that, and a store that is full
//! already is brought back.
//!
//! Order: old versions of replaceable events, posts nothing we keep refers to,
//! posts that are referred to, what arrived lately, and only then other people's
//! profiles and lists. Oldest first in each. Reactions, zaps, reposts and votes
//! go with the post they belong to. Events of our own accounts, channels, labels,
//! reports and deletions of posts that are still stored are never deleted.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use nostrdb::{NdbStrVariant, Note, Transaction};

use crate::store::Store;

/// Deleting starts above this share of the limit and stops at `TARGET_PERCENT`.
const START_PERCENT: usize = 80;
const TARGET_PERCENT: usize = 60;
/// Created or stored lately: likely on screen.
const RECENT_SECS: u64 = 24 * 3600;
const RECENT_KEYS: u64 = 2000;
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
    Unreferenced,
    Referenced,
    Recent,
    /// other people's profiles and lists, deletions without a stored target
    Last,
    Never,
}

struct Entry {
    key: u64,
    id: u64,
    created_at: u64,
    rank: Rank,
    /// index into `Scan::links` of what it belongs to (reactions), or is about (deletions)
    links: std::ops::Range<u32>,
    deletion: bool,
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

/// Everything a kept note refers to, also `nostr:` links in its text.
fn references(n: &Note<'_>, out: &mut HashSet<u64>) {
    out.extend(named(n, &["e", "q", "E"]));
    let content = n.content();
    if content.contains("nostr:n") {
        for s in crate::content::parse(content, &[]) {
            if let crate::content::Segment::Quote { id, .. } | crate::content::Segment::Song { id } = s {
                if let Some(id) = hex::decode(id).ok().and_then(|v| <[u8; 32]>::try_from(v).ok()) {
                    out.insert(short(&id));
                }
            }
        }
    }
}

/// Keys of the notes that may be deleted, in order.
fn plan(store: &Store, own: &HashSet<[u8; 32]>, now: u64) -> Option<Vec<u64>> {
    let mut entries: Vec<Entry> = vec![];
    let mut links: Vec<u64> = vec![];
    let mut referenced: HashSet<u64> = HashSet::new();
    // newest version of each replaceable event: (created_at, index into entries)
    let mut versions: HashMap<u64, (u64, usize)> = HashMap::new();
    let last_key = store.last_note_key()?;
    let recent_keys = RECENT_KEYS.min(last_key / 20);
    let mut key = 0;
    loop {
        let txn = Transaction::new(store.ndb()).ok()?;
        let mut read = 0;
        while let Some(n) = store.ndb().next_note(&txn, key).filter(|_| read < SCAN) {
            read += 1;
            key = n.key()?.as_u64();
            let (kind, created_at) = (n.kind(), n.created_at());
            let from = links.len() as u32;
            let recent = created_at + RECENT_SECS > now || key + recent_keys > last_key;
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
                if recent { Rank::Recent } else { Rank::Unreferenced }
            };
            if matches!(rank, Rank::Never | Rank::Recent | Rank::Last) && kind != 5 && links.len() as u32 == from {
                references(&n, &mut referenced);
            }
            entries.push(Entry { key, id: short(n.id()), created_at, rank, links: from..links.len() as u32, deletion: kind == 5 });
        }
        if read < SCAN {
            break;
        }
    }
    for e in entries.iter_mut().filter(|e| e.rank == Rank::Unreferenced && e.links.is_empty()) {
        if referenced.contains(&e.id) {
            e.rank = Rank::Referenced;
        }
    }
    drop(referenced);
    // only the posts something belongs to or is about
    let wanted: HashSet<u64> = links.iter().copied().collect();
    let posts: HashMap<u64, (Rank, u64)> = entries.iter().filter(|e| wanted.contains(&e.id)).map(|e| (e.id, (e.rank, e.created_at))).collect();
    drop(wanted);
    for e in entries.iter_mut().filter(|e| !e.links.is_empty() && e.rank != Rank::Never) {
        let to = links[e.links.start as usize..e.links.end as usize].iter().filter_map(|id| posts.get(id)).max();
        match to {
            Some(_) if e.deletion => e.rank = Rank::Never,
            // on what always stays: like a post that is referred to
            Some((Rank::Never | Rank::Last, _)) => e.rank = e.rank.max(Rank::Referenced),
            Some((rank, at)) => (e.rank, e.created_at) = (*rank, *at),
            None => {}
        }
    }
    let mut order: Vec<(Rank, u64, u64)> = entries.iter().filter(|e| e.rank != Rank::Never).map(|e| (e.rank, e.created_at, e.key)).collect();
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
pub fn run(store: &Store, now: u64, own: impl Fn() -> Option<HashSet<[u8; 32]>>) -> usize {
    let target = store.limit() / 100 * TARGET_PERCENT;
    let mut total = 0;
    'plan: loop {
        let Some(mine) = own() else { return total };
        let Some(keys) = plan(store, &mine, now) else { return total };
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
            match store.ndb().delete_notes(&rest[..size.min(rest.len())]) {
                Some((done, deleted)) => {
                    total += deleted;
                    rest = &rest[done.max(1)..];
                    one_by_one = false;
                }
                // too much for the pages there are: one at a time, and
                // what does not fit even so is left for the next run
                None if size > 1 => one_by_one = true,
                None => rest = &rest[1..],
            }
            std::thread::sleep(PAUSE);
        }
        return total;
    }
}
