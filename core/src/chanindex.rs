//! In-memory index of every known public channel (NIP-28), sorted by last
//! activity. Only ids, timestamps and one preview line per channel are kept,
//! so thousands of channels cost well under a megabyte. Built from nostrdb at
//! start, then updated from nostrdb subscriptions.

use std::collections::HashMap;

use crate::store::ChannelNote;

#[derive(Debug, Clone, Default)]
pub struct Entry {
    pub id: String,
    pub created_at: u64,
    /// newest message time; created_at when there is no message yet
    pub last_at: u64,
    pub last_pubkey: String,
    pub last_content: String,
}

#[derive(Default)]
pub struct ChannelIndex {
    by_id: HashMap<String, Entry>,
    /// ids sorted by last_at desc (rebuilt lazily)
    order: Vec<String>,
    dirty: bool,
}

impl ChannelIndex {
    pub fn apply(&mut self, n: ChannelNote) {
        let e = self.by_id.entry(n.channel.clone()).or_insert_with(|| Entry { id: n.channel.clone(), ..Default::default() });
        if n.is_create {
            e.created_at = n.created_at;
            if e.last_at == 0 {
                e.last_at = n.created_at;
            }
        } else if n.created_at >= e.last_at || e.last_pubkey.is_empty() {
            e.last_at = e.last_at.max(n.created_at);
            e.last_pubkey = n.pubkey;
            e.last_content = n.content;
        }
        self.dirty = true;
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    fn sort(&mut self) {
        if self.dirty {
            let mut v: Vec<(&String, u64)> = self.by_id.iter().map(|(k, e)| (k, e.last_at)).collect();
            v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
            self.order = v.into_iter().map(|(k, _)| k.clone()).collect();
            self.dirty = false;
        }
    }

    /// A page of channels, most recently active first.
    pub fn page(&mut self, offset: usize, limit: usize) -> Vec<Entry> {
        self.sort();
        self.order.iter().skip(offset).take(limit).filter_map(|id| self.by_id.get(id).cloned()).collect()
    }

    /// All channel ids, most recently active first.
    pub fn ids(&mut self) -> Vec<String> {
        self.sort();
        self.order.clone()
    }

    pub fn get(&self, id: &str) -> Option<Entry> {
        self.by_id.get(id).cloned()
    }

    /// Channels created at or after `since`, newest creation first.
    pub fn created_since(&self, since: u64, limit: usize) -> Vec<Entry> {
        let mut v: Vec<Entry> = self.by_id.values().filter(|e| e.created_at >= since && e.created_at > 0).cloned().collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.created_at));
        v.truncate(limit);
        v
    }

    /// Oldest activity time we know of (for asking relays for older channels).
    pub fn oldest(&mut self) -> Option<u64> {
        self.sort();
        self.order.last().and_then(|id| self.by_id.get(id)).map(|e| e.last_at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(ch: &str, t: u64, create: bool, who: &str) -> ChannelNote {
        ChannelNote { channel: ch.into(), created_at: t, is_create: create, pubkey: who.into(), content: format!("{who}@{t}") }
    }

    #[test]
    fn orders_by_last_activity_and_pages() {
        let mut ix = ChannelIndex::default();
        ix.apply(n("a", 10, true, "x"));
        ix.apply(n("b", 20, true, "x"));
        ix.apply(n("c", 5, true, "x"));
        ix.apply(n("a", 30, false, "p")); // a becomes newest
        ix.apply(n("a", 25, false, "q")); // older message does not replace preview
        ix.apply(n("d", 15, false, "r")); // message seen before its kind 40
        let ids: Vec<String> = ix.page(0, 10).into_iter().map(|e| e.id).collect();
        assert_eq!(ids, ["a", "b", "d", "c"]);
        let a = &ix.page(0, 1)[0];
        assert_eq!((a.last_at, a.last_content.as_str()), (30, "p@30"));
        assert_eq!(ix.page(2, 10).len(), 2);
        assert_eq!(ix.oldest(), Some(5));
        ix.apply(n("d", 2, true, "x")); // creation arrives later, keeps message time
        assert_eq!(ix.page(0, 10)[2].last_at, 15);
    }
}
