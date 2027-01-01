//! Local event store on nostrdb (LMDB, zero-copy reads).
//!
//! Relay messages go in as raw JSON (`["EVENT", sub, {...}]`); nostrdb
//! validates signatures on its ingester threads and drops duplicates.
//! Reads return small owned structs for the UI, never whole events.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nostrdb::{Config, Filter, Ndb, Note, Transaction};

/// iOS gives apps limited virtual address space; keep the LMDB map modest.
pub const DEFAULT_MAPSIZE: usize = 512 * 1024 * 1024;

pub const KIND_METADATA: u64 = 0;
pub const KIND_CHANNEL_CREATE: u64 = 40;
pub const KIND_CHANNEL_METADATA: u64 = 41;
pub const KIND_CHANNEL_MESSAGE: u64 = 42;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("nostrdb: {0}")]
    Ndb(#[from] nostrdb::Error),
}

pub struct Store {
    ndb: Ndb,
    limit: usize,
    /// the follow list last asked for with `follow_set`
    follow_set: Mutex<Option<FollowSet>>,
}

struct FollowSet {
    /// id of the kind 3 event it was read from
    event: [u8; 32],
    pubkeys: Arc<HashSet<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelMessage {
    pub id: String,
    pub pubkey: String,
    pub created_at: u64,
    pub content: String,
    /// event id this message replies to (NIP-10 "reply" marker on an `e` tag)
    pub reply_to: Option<String>,
    pub tags: Vec<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelInfo {
    pub id: String,
    pub creator: String,
    pub created_at: u64,
    pub name: String,
    pub about: String,
    pub picture: String,
    /// created_at of the newest kind 41 from the creator, if any
    pub updated_at: Option<u64>,
    /// "relays" of the kind 40 / newest kind 41 content (NIP-28)
    pub relays: Vec<String>,
    /// tags of the event the shown metadata came from (custom emoji)
    pub tags: Vec<Vec<String>>,
}

/// A channel's metadata as published: see `Store::channel_content`.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelContent {
    pub id: String,
    pub creator: String,
    pub created_at: u64,
    /// created_at of the newest kind 41 from the creator, if any
    pub updated_at: Option<u64>,
    pub content: serde_json::Map<String, serde_json::Value>,
    /// tags of the newest kind 41, else of the kind 40
    pub tags: Vec<Vec<String>>,
}

/// nostrdb drops events whose JSON has `\uXXXX` escapes (it checks the id on
/// the text as written), but relays written in Go escape `&`, `<`, `>` and
/// others that way. Re-serialize such messages the NIP-01 way (serde writes
/// those characters as they are), so the id matches again.
pub fn normalize_escapes(json: &str) -> std::borrow::Cow<'_, str> {
    if !json.contains("\\u") {
        return std::borrow::Cow::Borrowed(json);
    }
    match serde_json::from_str::<serde_json::Value>(json) {
        Ok(v) => std::borrow::Cow::Owned(v.to_string()),
        Err(_) => std::borrow::Cow::Borrowed(json),
    }
}

/// How much of its last message a channel is listed with.
pub const PREVIEW_CHARS: usize = 120;
/// references kept in it besides
const PREVIEW_REFS: usize = 8;

/// The start of a message for the preview line. References (`nostr:…`) stay whole and do
/// not count: a cut one could not be told from text.
pub fn preview_start(content: &str) -> String {
    let (mut out, mut left, mut rest) = (String::new(), PREVIEW_CHARS, content);
    for _ in 0..PREVIEW_REFS {
        let Some(at) = rest.find("nostr:") else { break };
        let before = rest[..at].chars().count();
        if before >= left {
            break;
        }
        left -= before;
        let end = rest[at + 6..].find(|c: char| !c.is_ascii_alphanumeric()).map_or(rest.len(), |i| at + 6 + i);
        out.push_str(&rest[..end]);
        rest = &rest[end..];
    }
    // (past the last one kept, no part of another)
    let text = rest.find("nostr:").map_or(rest, |at| &rest[..at]);
    out.extend(text.chars().take(left));
    out
}
/// Notes read at once by `Store::scan_channel_notes`.
const SCAN_PAGE: i32 = 1000;

impl Store {
    pub fn open(dir: &str, mapsize: usize) -> Result<Self, StoreError> {
        std::fs::create_dir_all(dir).ok();
        let cfg = Config::new().set_mapsize(mapsize).set_ingester_threads(2);
        let ndb = Ndb::new(dir, &cfg)?;
        #[cfg(all(test, target_vendor = "apple"))]
        tests::unname_semaphores(dir);
        Ok(Self { ndb, limit: mapsize, follow_set: Mutex::new(None) })
    }

    pub(crate) fn ndb(&self) -> &Ndb {
        &self.ndb
    }

    /// Bytes the store may take.
    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Bytes in use. The file does not shrink when events are deleted.
    pub fn used_bytes(&self) -> usize {
        self.ndb.used_bytes()
    }

    /// Take what was read of the file out of the memory of the app, see `Ndb::release_pages`.
    pub fn release_pages(&self) {
        self.ndb.release_pages();
    }

    /// Times that events were lost because they could not be written.
    pub fn write_failures(&self) -> u64 {
        self.ndb.write_failures()
    }

    /// Index entries left without their event (none, unless deleting is broken). For tests.
    pub fn stray_entries(&self) -> i32 {
        Transaction::new(&self.ndb).map_or(-1, |t| self.ndb.stray_entries(&t))
    }

    pub(crate) fn last_note_key(&self) -> Option<u64> {
        self.last_note_key_in(&Transaction::new(&self.ndb).ok()?)
    }

    /// The same for a thread that has a transaction open: it cannot have two.
    pub(crate) fn last_note_key_in(&self, txn: &Transaction) -> Option<u64> {
        let (mut lo, mut hi) = (0u64, 1u64 << 62);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            match self.ndb.next_note(txn, mid) {
                Some(n) => lo = n.key()?.as_u64(),
                None => hi = mid,
            }
        }
        Some(lo)
    }

    /// Ingest a relay message `["EVENT", "<sub>", {...}]`. Returns immediately.
    pub fn ingest_relay_message(&self, json: &str) -> Result<(), StoreError> {
        Ok(self.ndb.process_event(&normalize_escapes(json))?)
    }

    /// Ingest a relay message and record which relay it came from (nostrdb keeps
    /// every relay an event was seen on, also for duplicates).
    pub fn ingest_from(&self, json: &str, relay: &str) -> Result<(), StoreError> {
        let json = normalize_escapes(json);
        Ok(self.ndb.process_event_with(&json, nostrdb::IngestMetadata::new().client(false).relay(relay))?)
    }

    /// Relays this event was received from, in the order first seen.
    pub fn seen_on(&self, id: &str) -> Vec<String> {
        let Some(id): Option<[u8; 32]> = hex::decode(id).ok().and_then(|v| v.try_into().ok()) else { return vec![] };
        let Ok(txn) = Transaction::new(&self.ndb) else { return vec![] };
        let Ok(n) = self.ndb.get_note_by_id(&txn, &id) else { return vec![] };
        let mut out: Vec<String> = vec![];
        for r in n.relays(&txn) {
            if !r.is_empty() && !out.iter().any(|x| x == r) {
                out.push(r.to_string());
            }
        }
        out
    }

    /// Ingest an event we created ourselves (`["EVENT", {...}]`).
    pub fn ingest_own_event(&self, event_json: &str) -> Result<(), StoreError> {
        self.ndb.process_client_event(&format!("[\"EVENT\",{event_json}]"))?;
        // nostrdb stores on its own threads: wait (briefly) until our event can be
        // read, so lists drawn right after posting already have it
        if let Some(id) = serde_json::from_str::<serde_json::Value>(event_json).ok().and_then(|v| v.get("id")?.as_str().map(str::to_string)) {
            let f = format!("{{\"ids\":[\"{id}\"]}}");
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(500) {
                if self.query_json(&f, 1).map(|v| !v.is_empty()).unwrap_or(false) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        Ok(())
    }

    fn query_json(&self, filter_json: &str, max: i32) -> Result<Vec<OwnedNote>, StoreError> {
        let f = Filter::from_json(filter_json)?;
        let txn = Transaction::new(&self.ndb)?;
        let mut v: Vec<OwnedNote> =
            self.ndb.query(&txn, &[f], max)?.into_iter().map(|r| OwnedNote::from(&r.note)).collect();
        v.sort_by_key(|n| n.created_at);
        Ok(v)
    }

    /// Newest `limit` messages of a channel, oldest first (chat order).
    /// `before`: only messages strictly older than this (nostrdb treats `until`
    /// as exclusive), i.e. pass the oldest timestamp on screen to page back.
    pub fn channel_messages(&self, channel_id: &str, limit: u32, before: Option<u64>) -> Result<Vec<ChannelMessage>, StoreError> {
        let until = before.map(|u| format!(",\"until\":{u}")).unwrap_or_default();
        let f = format!("{{\"kinds\":[{KIND_CHANNEL_MESSAGE}],\"#e\":[\"{channel_id}\"],\"limit\":{limit}{until}}}");
        Ok(self.query_json(&f, limit as i32)?.into_iter().map(to_message).collect())
    }

    /// Generic "chat feed" query: newest `limit` notes matching `base` (a filter
    /// JSON object without limit/until/since), oldest first. `before` exclusive.
    pub fn feed(&self, base: &serde_json::Value, limit: u32, before: Option<u64>) -> Result<Vec<FeedNote>, StoreError> {
        if let (Some(id), None) = (only_id(base), before) {
            return Ok(self.note(id).into_iter().take(limit as usize).collect());
        }
        // nostrdb fills `limit` kind by kind, so with several kinds the newest
        // of a later kind (e.g. reposts after notes) can be cut off: query each
        // kind on its own and keep the newest `limit` overall.
        let kinds: Vec<serde_json::Value> = base.get("kinds").and_then(|k| k.as_array()).cloned().unwrap_or_default();
        let groups: Vec<Option<serde_json::Value>> = if kinds.len() > 1 { kinds.into_iter().map(Some).collect() } else { vec![None] };
        let mut all: Vec<OwnedNote> = vec![];
        for k in groups {
            let mut f = base.clone();
            if let Some(k) = k {
                f["kinds"] = serde_json::json!([k]);
            }
            f["limit"] = limit.into();
            if let Some(b) = before {
                f["until"] = b.into();
            }
            all.extend(self.query_json(&f.to_string(), limit as i32)?);
        }
        all.sort_by_key(|n| n.created_at);
        let skip = all.len().saturating_sub(limit as usize);
        Ok(all.into_iter().skip(skip).map(FeedNote::from).collect())
    }

    /// One note by id, without building a query.
    pub fn note(&self, id: &str) -> Option<FeedNote> {
        let id: [u8; 32] = hex::decode(id).ok()?.try_into().ok()?;
        let txn = Transaction::new(&self.ndb).ok()?;
        let n = self.ndb.get_note_by_id(&txn, &id).ok()?;
        Some(OwnedNote::from(&n).into())
    }

    /// The number an event is stored under.
    pub(crate) fn note_key(&self, id: &str) -> Option<u64> {
        let id: [u8; 32] = hex::decode(id).ok()?.try_into().ok()?;
        let txn = Transaction::new(&self.ndb).ok()?;
        Some(self.ndb.get_notekey_by_id(&txn, &id).ok()?.as_u64())
    }

    /// The same for the newest profile of somebody.
    pub(crate) fn profile_note_key(&self, pubkey: &str) -> Option<u64> {
        let pubkey: [u8; 32] = hex::decode(pubkey).ok()?.try_into().ok()?;
        let txn = Transaction::new(&self.ndb).ok()?;
        let profile = self.ndb.get_profile_by_pubkey(&txn, &pubkey).ok()?;
        Some(profile.record().note_key())
    }

    pub fn has_note(&self, id: &str) -> bool {
        let Some(id): Option<[u8; 32]> = hex::decode(id).ok().and_then(|v| v.try_into().ok()) else { return false };
        let Ok(txn) = Transaction::new(&self.ndb) else { return false };
        let found = self.ndb.get_note_by_id(&txn, &id).is_ok();
        found
    }

    /// NIP-09: `author` published a kind 5 naming `id`. Asked for every row of
    /// every list, so the filter is built directly instead of parsed from JSON.
    pub fn is_deleted(&self, id: &str, author: &str) -> bool {
        let Some(pk): Option<[u8; 32]> = hex::decode(author).ok().and_then(|v| v.try_into().ok()) else { return false };
        let Some(e): Option<[u8; 32]> = hex::decode(id).ok().and_then(|v| v.try_into().ok()) else { return false };
        let Ok(txn) = Transaction::new(&self.ndb) else { return false };
        let f = Filter::new_with_capacity(1).kinds([5]).authors([&pk]).event(&e).limit(1).build();
        self.ndb.query(&txn, &[f], 1).map(|v| !v.is_empty()).unwrap_or(false)
    }

    /// `base` as one parsed filter per kind (see `feed`), each with `limit`.
    fn kind_filters(&self, base: &serde_json::Value, limit: u32) -> Result<Vec<Filter>, StoreError> {
        let mut f = base.clone();
        f["limit"] = limit.into();
        let kinds = base.get("kinds").and_then(|k| k.as_array()).cloned().unwrap_or_default();
        if kinds.len() < 2 {
            return Ok(vec![Filter::from_json(&f.to_string())?]);
        }
        kinds
            .into_iter()
            .map(|k| {
                f["kinds"] = serde_json::json!([k]);
                Ok(Filter::from_json(&f.to_string())?)
            })
            .collect()
    }

    /// Notes after `after` (exclusive) for a feed, oldest first, without gaps.
    pub fn feed_after(&self, base: &serde_json::Value, after: u64, limit: u32, now: u64) -> Result<Vec<FeedNote>, StoreError> {
        let txn = Transaction::new(&self.ndb)?;
        // Usually everything up to now fits: ask for that at once.
        // `whole` is where the loop below would end.
        let mut whole = 64u64;
        while after + 1 + whole <= now + 60 {
            whole *= 2;
        }
        let mut f = base.clone();
        f["since"] = (after + 1).into();
        f["until"] = (after + 1 + whole).into();
        // The queries below differ only in `until`: the filters are parsed once,
        // which is slow with a thousand authors.
        let mut filters = self.kind_filters(&f, limit + 1)?;
        let mut up_to = |until: u64| -> Result<Vec<nostrdb::QueryResult<'_>>, StoreError> {
            filters = std::mem::take(&mut filters).into_iter().map(|f| f.until_mut(until)).collect();
            let mut all = vec![];
            for f in &filters {
                all.extend(self.ndb.query(&txn, std::slice::from_ref(f), limit as i32 + 1)?);
            }
            Ok(all)
        };
        let mut found = up_to(after + 1 + whole)?;
        if found.len() > limit as usize {
            let mut good = 0u64;
            let mut span = 64u64;
            loop {
                let until = after + 1 + span;
                if up_to(until)?.len() > limit as usize {
                    break;
                }
                good = span;
                if until > now + 60 {
                    break;
                }
                span *= 2;
            }
            if good == 0 {
                span = 32;
                while span > 1 && up_to(after + 1 + span)?.len() > limit as usize {
                    span /= 2;
                }
                good = span;
            }
            found = up_to(after + 1 + good)?;
        }
        let mut all: Vec<OwnedNote> = found.iter().map(|r| OwnedNote::from(&r.note)).collect();
        all.sort_by_key(|n| n.created_at);
        all.truncate(limit as usize);
        Ok(all.into_iter().map(FeedNote::from).collect())
    }

    /// Reactions (kind 7) to these notes: (target id, reactor pubkey, content, emoji url).
    pub fn reactions(&self, ids: &[String], max: i32) -> Vec<(String, String, String, Option<String>)> {
        self.reactions_tagged("e", ids, max)
    }

    /// Reactions (kind 7) whose `tag` ("e": event id, the last one; "a":
    /// `kind:pubkey:d` of a replaceable work, any of them) names one of `values`:
    /// (target value, reactor pubkey, content, emoji url).
    pub fn reactions_tagged(&self, tag: &str, values: &[String], max: i32) -> Vec<(String, String, String, Option<String>)> {
        if values.is_empty() {
            return vec![];
        }
        let mut f = serde_json::json!({"kinds": [7], "limit": max});
        f[format!("#{tag}")] = values.into();
        let f = f.to_string();
        let notes = self.query_json(&f, max).unwrap_or_default();
        // reactions taken back by their authors (NIP-09)
        let rx_ids: Vec<String> = notes.iter().map(|n| n.id.clone()).collect();
        let mut deleted = std::collections::HashSet::new();
        for chunk in rx_ids.chunks(300) {
            let df = serde_json::json!({"kinds": [5], "#e": chunk, "limit": 2000}).to_string();
            for d in self.query_json(&df, 2000).unwrap_or_default() {
                for t in d.tags.iter().filter(|t| t.first().map(String::as_str) == Some("e")) {
                    if let Some(id) = t.get(1) {
                        deleted.insert((id.clone(), d.pubkey.clone()));
                    }
                }
            }
        }
        notes
            .into_iter()
            .filter(|n| !deleted.contains(&(n.id.clone(), n.pubkey.clone())))
            .filter_map(|n| {
                let mut named = n.tags.iter().rev().filter(|t| t.first().map(String::as_str) == Some(tag)).filter_map(|t| t.get(1));
                let target = if tag == "e" { named.next() } else { named.find(|v| values.contains(v)) }?.clone();
                let url = crate::content::emoji_map(&n.tags).get(n.content.trim_matches(':')).cloned();
                Some((target, n.pubkey, n.content, url))
            })
            .collect()
    }

    /// Newest kind 3 of `pubkey` as (tags, content), to edit and republish.
    pub fn contact_list(&self, pubkey: &str) -> Option<(Vec<Vec<String>>, String, u64)> {
        let f = format!("{{\"kinds\":[3],\"authors\":[\"{pubkey}\"],\"limit\":1}}");
        self.query_json(&f, 1).ok()?.into_iter().last().map(|n| (n.tags, n.content, n.created_at))
    }

    /// NIP-65 relay list (kind 10002) of `pubkey`: (url, read, write).
    pub fn relay_list(&self, pubkey: &str) -> Option<Vec<(String, bool, bool)>> {
        let n = self.relay_metadata(pubkey)?;
        Some(
            n.tags
                .iter()
                .filter(|t| t.first().map(String::as_str) == Some("r"))
                .filter_map(|t| {
                    let url = crate::cluster::normalize_relay_url(t.get(1)?)?;
                    let (r, w) = match t.get(2).map(String::as_str) {
                        Some("read") => (true, false),
                        Some("write") => (false, true),
                        _ => (true, true),
                    };
                    Some((url, r, w))
                })
                .collect(),
        )
    }

    pub(crate) fn relay_metadata(&self, pubkey: &str) -> Option<FeedNote> {
        let f = format!("{{\"kinds\":[10002],\"authors\":[\"{pubkey}\"],\"limit\":1}}");
        self.query_json(&f, 1).ok()?.into_iter().last().map(Into::into)
    }

    /// Check the public post kind and the NIP-70 marker without serializing each list row.
    pub fn forwardable_post(&self, id: &str) -> Option<String> {
        let id: [u8; 32] = hex::decode(id).ok()?.try_into().ok()?;
        let txn = Transaction::new(&self.ndb).ok()?;
        let note = self.ndb.get_note_by_id(&txn, &id).ok()?;
        if !matches!(note.kind(), 1 | 6 | 16 | 42) || note.tags().iter().any(|t| {
            t.get(0).is_some_and(|v| matches!(v.variant(), nostrdb::NdbStrVariant::Str("-")))
        }) {
            return None;
        }
        Some(hex::encode(note.pubkey()))
    }

    /// Raw JSON of a stored event, as nostrdb has it (signed, verified).
    pub fn event_json(&self, id: &str) -> Option<String> {
        let id: [u8; 32] = hex::decode(id).ok()?.try_into().ok()?;
        let txn = Transaction::new(&self.ndb).ok()?;
        let n = self.ndb.get_note_by_id(&txn, &id).ok()?;
        n.json().ok()
    }

    /// Follow list (kind 3) of `pubkey`: followed pubkeys in hex.
    pub fn follows(&self, pubkey: &str) -> Vec<String> {
        let f = format!("{{\"kinds\":[3],\"authors\":[\"{pubkey}\"],\"limit\":1}}");
        self.query_json(&f, 1)
            .ok()
            .and_then(|v| v.into_iter().last())
            .map(|n| n.tags.into_iter().filter(|t| t.first().map(String::as_str) == Some("p")).filter_map(|t| t.get(1).cloned()).filter(|p| p.len() == 64).collect())
            .unwrap_or_default()
    }

    /// `follows` as a set, read again only when a newer kind 3 is stored: rows ask
    /// for it one by one, and reading a thousand tags each time is slow.
    pub fn follow_set(&self, pubkey: &str) -> Arc<HashSet<String>> {
        let newest = || -> Option<[u8; 32]> {
            let pk: [u8; 32] = hex::decode(pubkey).ok()?.try_into().ok()?;
            let txn = Transaction::new(&self.ndb).ok()?;
            let f = Filter::new_with_capacity(1).kinds([3]).authors([&pk]).limit(1).build();
            let found = self.ndb.query(&txn, &[f], 1).ok()?;
            found.first().map(|r| *r.note.id())
        };
        let Some(event) = newest() else { return Arc::default() };
        if let Some(c) = self.follow_set.lock().unwrap().as_ref().filter(|c| c.event == event) {
            return c.pubkeys.clone();
        }
        let pubkeys: Arc<HashSet<String>> = Arc::new(self.follows(pubkey).into_iter().collect());
        *self.follow_set.lock().unwrap() = Some(FollowSet { event, pubkeys: pubkeys.clone() });
        pubkeys
    }

    /// (newest created_at, count up to `max`) of a channel's messages: a cheap change check.
    /// Newest time, count and a digest of the ids of the newest `max`
    /// messages: the digest changes when a late message lands among them.
    pub fn channel_head(&self, channel_id: &str, max: i32) -> (u64, usize, u64) {
        let Ok(f) = Filter::from_json(&format!("{{\"kinds\":[{KIND_CHANNEL_MESSAGE}],\"#e\":[\"{channel_id}\"],\"limit\":{max}}}")) else { return (0, 0, 0) };
        let Ok(txn) = Transaction::new(&self.ndb) else { return (0, 0, 0) };
        let Ok(v) = self.ndb.query(&txn, &[f], max) else { return (0, 0, 0) };
        let digest = id_digest(v.iter().map(|r| r.note.id()));
        (v.iter().map(|r| r.note.created_at()).max().unwrap_or(0), v.len(), digest)
    }

    /// Channel metadata: the kind 40 content, overridden by the newest kind 41
    /// from the same author (NIP-28).
    pub fn channel_info(&self, channel_id: &str) -> Result<Option<ChannelInfo>, StoreError> {
        let Some(c) = self.channel_content(channel_id)? else { return Ok(None) };
        let s = |k: &str| c.content.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        let relays = c
            .content
            .get("relays")
            .and_then(|r| r.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str()).map(|x| x.trim().to_string()).filter(|x| x.starts_with("ws")).take(20).collect())
            .unwrap_or_default();
        Ok(Some(ChannelInfo {
            id: c.id,
            creator: c.creator,
            created_at: c.created_at,
            name: s("name"),
            about: s("about"),
            picture: s("picture"),
            updated_at: c.updated_at,
            relays,
            tags: c.tags,
        }))
    }

    /// The kind 40 content object with every key of the newest kind 41 from the
    /// same author laid over it (a key there wins even when empty; keys it lacks
    /// keep the kind 40 value). Unknown keys are kept.
    pub fn channel_content(&self, channel_id: &str) -> Result<Option<ChannelContent>, StoreError> {
        let created = self.query_json(&format!("{{\"ids\":[\"{channel_id}\"],\"kinds\":[{KIND_CHANNEL_CREATE}]}}"), 1)?;
        let Some(c) = created.into_iter().next() else { return Ok(None) };
        let mut content = content_object(&c.content);
        let mut tags = c.tags;
        let mut updated_at = None;
        let updates = self.query_json(
            &format!("{{\"kinds\":[{KIND_CHANNEL_METADATA}],\"authors\":[\"{}\"],\"#e\":[\"{channel_id}\"],\"limit\":1}}", c.pubkey),
            1,
        )?;
        if let Some(u) = updates.into_iter().last() {
            content.extend(content_object(&u.content));
            updated_at = Some(u.created_at);
            tags = u.tags;
        }
        Ok(Some(ChannelContent { id: c.id, creator: c.pubkey, created_at: c.created_at, updated_at, content, tags }))
    }

    /// Channels that have recent messages, newest activity first.
    /// Scans the newest `scan` kind 42 messages; cheap on nostrdb (no copies).
    pub fn active_channels(&self, scan: i32, max: usize) -> Result<Vec<ChannelSummary>, StoreError> {
        let f = Filter::from_json(&format!("{{\"kinds\":[{KIND_CHANNEL_MESSAGE}],\"limit\":{scan}}}"))?;
        let txn = Transaction::new(&self.ndb)?;
        let mut by_channel: std::collections::HashMap<String, ChannelSummary> = std::collections::HashMap::new();
        for r in self.ndb.query(&txn, &[f], scan)? {
            let n = &r.note;
            let Some(cid) = root_channel(n) else { continue };
            let e = by_channel.entry(cid.clone()).or_insert_with(|| ChannelSummary {
                id: cid,
                last_at: 0,
                last_pubkey: String::new(),
                last_content: String::new(),
                recent_count: 0,
            });
            e.recent_count += 1;
            if n.created_at() > e.last_at {
                e.last_at = n.created_at();
                e.last_pubkey = hex::encode(n.pubkey());
                e.last_content = n.content().chars().take(120).collect();
            }
        }
        let mut v: Vec<ChannelSummary> = by_channel.into_values().collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.last_at));
        v.truncate(max);
        Ok(v)
    }

    /// Display name from the author's kind 0 (nostrdb indexes profiles).
    pub fn display_name(&self, pubkey_hex: &str) -> Option<String> {
        let pk: [u8; 32] = hex::decode(pubkey_hex).ok()?.try_into().ok()?;
        let txn = Transaction::new(&self.ndb).ok()?;
        let p = self.ndb.get_profile_by_pubkey(&txn, &pk).ok()?;
        let rec = p.record();
        let prof = rec.profile()?;
        prof.display_name().filter(|s| !s.is_empty()).or(prof.name()).filter(|s| !s.is_empty()).map(str::to_string)
    }

    /// Full kind 0 profile fields we show on the profile screen.
    pub fn profile(&self, pubkey_hex: &str) -> Option<ProfileInfo> {
        let pk: [u8; 32] = hex::decode(pubkey_hex).ok()?.try_into().ok()?;
        let txn = Transaction::new(&self.ndb).ok()?;
        let p = self.ndb.get_profile_by_pubkey(&txn, &pk).ok()?;
        let r = p.record();
        let pr = r.profile()?;
        let s = |x: Option<&str>| x.unwrap_or("").to_string();
        Some(ProfileInfo {
            name: s(pr.name()),
            display_name: s(pr.display_name()),
            about: s(pr.about()),
            picture: s(pr.picture()),
            banner: s(pr.banner()),
            website: s(pr.website()),
            nip05: s(pr.nip05()),
            lud16: s(pr.lud16()),
        })
    }

    /// nostrdb profile index search (name / display name prefix).
    /// nostrdb's search index is ordered by key, not filtered: walking it from the
    /// query returns every later name too, so keep only names that start with it.
    pub fn search_profiles(&self, query: &str, limit: u32) -> Vec<String> {
        let q = query.to_lowercase();
        // collect ids and close the read transaction before looking profiles up
        let found: Vec<String> = {
            let Ok(txn) = Transaction::new(&self.ndb) else { return vec![] };
            let Ok(v) = self.ndb.search_profile(&txn, query, limit.saturating_mul(4).max(40)) else { return vec![] };
            v.into_iter().map(hex::encode).collect()
        };
        let mut out: Vec<String> = vec![];
        for hex_pk in found {
            if out.contains(&hex_pk) {
                continue;
            }
            let ok = self.profile(&hex_pk).is_some_and(|p| {
                [p.name, p.display_name].iter().any(|n| n.to_lowercase().starts_with(&q) || n.to_lowercase().split_whitespace().any(|w| w.starts_with(&q)))
            });
            if ok {
                out.push(hex_pk);
                if out.len() >= limit as usize {
                    break;
                }
            }
        }
        out
    }

    pub fn picture(&self, pubkey_hex: &str) -> Option<String> {
        let pk: [u8; 32] = hex::decode(pubkey_hex).ok()?.try_into().ok()?;
        let txn = Transaction::new(&self.ndb).ok()?;
        let p = self.ndb.get_profile_by_pubkey(&txn, &pk).ok()?;
        p.record().profile()?.picture().filter(|s| !s.is_empty()).map(str::to_string)
    }

    /// Messages strictly after `after` (exclusive), oldest first, at most `limit`.
    /// nostrdb returns the newest N of a range, so the range is grown from `after`
    /// until it holds about `limit` notes; nothing in between is skipped.
    pub fn channel_messages_after(&self, channel_id: &str, after: u64, limit: u32, now: u64) -> Result<Vec<ChannelMessage>, StoreError> {
        let count = |until: u64| -> usize {
            self.count(
                &format!("{{\"kinds\":[{KIND_CHANNEL_MESSAGE}],\"#e\":[\"{channel_id}\"],\"since\":{},\"until\":{until},\"limit\":{}}}", after + 1, limit + 1),
                limit as i32 + 1,
            )
        };
        let mut good = 0u64; // span known to hold <= limit
        let mut span = 64u64;
        loop {
            let until = after + 1 + span;
            if count(until) > limit as usize {
                break;
            }
            good = span;
            if until > now + 60 {
                break;
            }
            span *= 2;
        }
        if good == 0 {
            // more than `limit` within 64 s: narrow down
            span = 32;
            while span > 1 && count(after + 1 + span) > limit as usize {
                span /= 2;
            }
            good = span;
        }
        let f = format!(
            "{{\"kinds\":[{KIND_CHANNEL_MESSAGE}],\"#e\":[\"{channel_id}\"],\"since\":{},\"until\":{},\"limit\":{limit}}}",
            after + 1,
            after + 1 + good
        );
        Ok(self.query_json(&f, limit as i32)?.into_iter().map(to_message).collect())
    }

    /// Newest `max` notes of kinds 40/42 for building the channel index.
    pub fn scan_channel_notes(&self, kind: u64, max: i32, mut f: impl FnMut(ChannelNote)) -> Result<(), StoreError> {
        let mut left = max;
        let mut page = SCAN_PAGE;
        // what comes next is older than this (exclusive), or one of the same second
        let mut until = None;
        let mut same_second = HashSet::new();
        while left > 0 {
            let end = until.map(|u: u64| format!(",\"until\":{u}")).unwrap_or_default();
            let filter = Filter::from_json(&format!("{{\"kinds\":[{kind}],\"limit\":{page}{end}}}"))?;
            let txn = Transaction::new(&self.ndb)?;
            let found = self.ndb.query(&txn, &[filter], page)?;
            let count = found.len();
            let mut new = 0;
            for r in found.iter().filter(|r| !same_second.contains(r.note.id())).take(left as usize) {
                new += 1;
                if let Some(c) = ChannelNote::from_note(&r.note) {
                    f(c);
                }
            }
            left -= new;
            if let Some(oldest) = found.iter().map(|r| r.note.created_at()).min() {
                if until != Some(oldest + 1) {
                    same_second.clear();
                }
                same_second.extend(found.iter().filter(|r| r.note.created_at() == oldest).map(|r| *r.note.id()));
                until = Some(oldest + 1);
            }
            drop(found);
            drop(txn);
            // it goes through a good part of the file
            self.ndb.release_pages();
            if count < page as usize {
                break;
            }
            if new == 0 {
                // more of one second than a page holds
                page *= 2;
            }
        }
        Ok(())
    }

    /// New kind 40/42 notes on a subscription, as channel index updates.
    pub fn poll_channel_notes(&self, sub: nostrdb::Subscription, max: u32) -> Vec<ChannelNote> {
        let keys = self.ndb.poll_for_notes(sub, max);
        if keys.is_empty() {
            return vec![];
        }
        let Ok(txn) = Transaction::new(&self.ndb) else { return vec![] };
        keys.into_iter().filter_map(|k| self.ndb.get_note_by_key(&txn, k).ok()).filter_map(|n| ChannelNote::from_note(&n)).collect()
    }

    /// nostrdb subscription for new notes of these kinds (no polling of the DB).
    pub fn subscribe_kinds(&self, kinds: &[u64]) -> Result<nostrdb::Subscription, StoreError> {
        let f = Filter::from_json(&serde_json::json!({ "kinds": kinds }).to_string())?;
        Ok(self.ndb.subscribe(&[f])?)
    }

    /// The same for new notes of every kind.
    pub fn subscribe_all(&self) -> Result<nostrdb::Subscription, StoreError> {
        Ok(self.ndb.subscribe(&[Filter::from_json(r#"{"since":0}"#)?])?)
    }

    /// Number of new notes on a subscription since the last call (keys are dropped).
    pub fn poll_new(&self, sub: nostrdb::Subscription, max: u32) -> usize {
        self.ndb.poll_for_notes(sub, max).len()
    }

    /// The new notes themselves on a subscription since the last call.
    pub fn poll_notes(&self, sub: nostrdb::Subscription, max: u32) -> Vec<FeedNote> {
        let keys = self.ndb.poll_for_notes(sub, max);
        if keys.is_empty() {
            return vec![];
        }
        let Ok(txn) = Transaction::new(&self.ndb) else { return vec![] };
        keys.into_iter().filter_map(|k| self.ndb.get_note_by_key(&txn, k).ok()).map(|n| OwnedNote::from(&n).into()).collect()
    }

    /// Number of stored notes matching a filter (bounded by `max`).
    pub fn count(&self, filter_json: &str, max: i32) -> usize {
        // per kind (see `feed`): nostrdb's limit is filled kind by kind
        let Ok(txn) = Transaction::new(&self.ndb) else { return 0 };
        let v: serde_json::Value = serde_json::from_str(filter_json).unwrap_or_default();
        let kinds = v.get("kinds").and_then(|k| k.as_array()).cloned().unwrap_or_default();
        let filters: Vec<String> = if kinds.len() > 1 {
            kinds.into_iter().map(|k| { let mut f = v.clone(); f["kinds"] = serde_json::json!([k]); f.to_string() }).collect()
        } else {
            vec![filter_json.to_string()]
        };
        let mut n = 0;
        for fj in filters {
            let Ok(f) = Filter::from_json(&fj) else { continue };
            n += self.ndb.query(&txn, &[f], max).map(|v| v.len()).unwrap_or(0);
        }
        n.min(max.max(0) as usize)
    }

    /// Wait (bounded) until the ingester threads have written `n` notes matching `filter_json`.
    /// Test helper; ingestion is asynchronous.
    pub fn wait_for(&self, filter_json: &str, n: usize, timeout: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if self.query_json(filter_json, (n + 1) as i32).map(|v| v.len() >= n).unwrap_or(false) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileInfo {
    pub name: String,
    pub display_name: String,
    pub about: String,
    pub picture: String,
    pub banner: String,
    pub website: String,
    pub nip05: String,
    pub lud16: String,
}

/// A note for a generic feed (timeline, notifications).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedNote {
    pub id: String,
    pub pubkey: String,
    pub created_at: u64,
    pub kind: u32,
    pub content: String,
    pub tags: Vec<Vec<String>>,
}

/// The id when `base` is just `{"ids": [id]}`.
fn only_id(base: &serde_json::Value) -> Option<&str> {
    let o = base.as_object().filter(|o| o.len() == 1)?;
    match o.get("ids")?.as_array()?.as_slice() {
        [id] => id.as_str(),
        _ => None,
    }
}

impl From<OwnedNote> for FeedNote {
    fn from(n: OwnedNote) -> Self {
        Self { id: n.id, pubkey: n.pubkey, created_at: n.created_at, kind: n.kind, content: n.content, tags: n.tags }
    }
}

fn to_message(n: OwnedNote) -> ChannelMessage {
    ChannelMessage {
        reply_to: n.tags.iter().find(|t| t.first().map(String::as_str) == Some("e") && t.get(3).map(String::as_str) == Some("reply")).and_then(|t| t.get(1).cloned()),
        id: n.id,
        pubkey: n.pubkey,
        created_at: n.created_at,
        content: n.content,
        tags: n.tags,
    }
}

/// What the channel index needs from a kind 40 (creation) or 42 (message).
#[derive(Debug, Clone)]
pub struct ChannelNote {
    pub channel: String,
    pub created_at: u64,
    pub is_create: bool,
    pub pubkey: String,
    pub content: String,
}

impl ChannelNote {
    fn from_note(n: &Note<'_>) -> Option<Self> {
        let k = n.kind() as u64;
        let channel = match k {
            KIND_CHANNEL_CREATE => hex::encode(n.id()),
            KIND_CHANNEL_MESSAGE => root_channel(n)?,
            _ => return None,
        };
        Some(Self {
            channel,
            created_at: n.created_at(),
            is_create: k == KIND_CHANNEL_CREATE,
            pubkey: hex::encode(n.pubkey()),
            content: if k == KIND_CHANNEL_MESSAGE { preview_start(n.content()) } else { String::new() },
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelSummary {
    pub id: String,
    pub last_at: u64,
    pub last_pubkey: String,
    pub last_content: String,
    pub recent_count: u32,
}

/// The channel a kind 42 belongs to: the `e` tag marked "root", else the first `e`.
fn root_channel(n: &Note<'_>) -> Option<String> {
    let mut first = None;
    for t in n.tags().iter() {
        if t.count() < 2 || t.get_str(0) != Some("e") {
            continue;
        }
        let id = match t.get(1)?.variant() {
            nostrdb::NdbStrVariant::Id(id) => hex::encode(id),
            nostrdb::NdbStrVariant::Str(s) => s.to_string(),
        };
        if t.count() >= 4 && t.get_str(3) == Some("root") {
            return Some(id);
        }
        first.get_or_insert(id);
    }
    first
}

/// A kind 40 / 41 content as a JSON object (empty when it is not one).
fn content_object(content: &str) -> serde_json::Map<String, serde_json::Value> {
    match serde_json::from_str(content) {
        Ok(serde_json::Value::Object(m)) => m,
        _ => serde_json::Map::new(),
    }
}

struct OwnedNote {
    id: String,
    pubkey: String,
    created_at: u64,
    kind: u32,
    content: String,
    tags: Vec<Vec<String>>,
}

impl From<&Note<'_>> for OwnedNote {
    fn from(n: &Note<'_>) -> Self {
        let tags = n
            .tags()
            .iter()
            .map(|t| {
                (0..t.count())
                    .filter_map(|i| {
                        let s = t.get(i)?;
                        Some(match s.variant() {
                            nostrdb::NdbStrVariant::Str(s) => s.to_string(),
                            nostrdb::NdbStrVariant::Id(id) => hex::encode(id),
                        })
                    })
                    .collect()
            })
            .collect();
        Self {
            id: hex::encode(n.id()),
            pubkey: hex::encode(n.pubkey()),
            created_at: n.created_at(),
            kind: n.kind(),
            content: n.content().to_string(),
            tags,
        }
    }
}

#[cfg(test)]
mod escape_tests {
    #[test]
    fn go_style_escapes_are_normalized() {
        use nostr::prelude::*;
        let dir = std::env::temp_dir().join(format!("nosnya-esc-{}", std::process::id()));
        let s = super::Store::open(dir.to_str().unwrap(), 1 << 28).unwrap();
        let k = Keys::generate();
        let ev = EventBuilder::new(Kind::TextNote, "https://example.com/?a=1&b=<2>").finalize(&k).unwrap().as_json();
        let go = ev.replace('&', "\\u0026").replace('<', "\\u003c").replace('>', "\\u003e");
        assert!(go.contains("\\u0026"));
        s.ingest_from(&format!("[\"EVENT\",\"x\",{go}]"), "ws://x/").unwrap();
        for _ in 0..20 {
            if !s.feed(&serde_json::json!({"kinds": [1]}), 10, None).unwrap().is_empty() { break; }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let got = s.feed(&serde_json::json!({"kinds": [1]}), 10, None).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].content, "https://example.com/?a=1&b=<2>");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nostr::prelude::*;

    /// LMDB names two semaphores per database on Apple systems and removes the names when
    /// it is closed. Tests end with databases open, and the names would stay until the Mac
    /// restarts (10000 at most). Without a name they work on and go with the process.
    #[cfg(target_vendor = "apple")]
    pub(super) fn unname_semaphores(dir: &str) {
        let lock = std::fs::read(format!("{dir}/lock.mdb")).unwrap();
        for mark in [b"/MDBr", b"/MDBw"] {
            let at = lock.windows(mark.len()).position(|w| w == mark).unwrap();
            let name = std::ffi::CStr::from_bytes_until_nul(&lock[at..]).unwrap();
            assert_eq!(unsafe { libc::sem_unlink(name.as_ptr()) }, 0);
        }
    }

    fn tmpdir(name: &str) -> String {
        let d = std::env::temp_dir().join(format!("nosnya-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d.to_string_lossy().into_owned()
    }

    fn relay_msg(e: &Event) -> String {
        format!("[\"EVENT\",\"s\",{}]", e.as_json())
    }

    #[test]
    fn note_by_id_and_deletion() {
        let store = Store::open(&tmpdir("byid"), 64 * 1024 * 1024).unwrap();
        let (a, b) = (Keys::generate(), Keys::generate());
        let n = EventBuilder::new(Kind::TextNote, "hi").finalize(&a).unwrap();
        let id = n.id.to_hex();
        let ids = serde_json::json!({"ids": [id]});
        assert!(store.feed(&ids, 1, None).unwrap().is_empty() && !store.has_note(&id));
        store.ingest_relay_message(&relay_msg(&n)).unwrap();
        assert!(store.wait_for(&ids.to_string(), 1, Duration::from_secs(5)));
        assert!(store.has_note(&id) && !store.has_note("zz"));
        assert_eq!(store.feed(&ids, 1, None).unwrap()[0].content, "hi");
        assert!(store.feed(&ids, 0, None).unwrap().is_empty());
        // someone else's kind 5 does not count, the author's does
        for (k, deleted) in [(&b, false), (&a, true)] {
            let d = EventBuilder::new(Kind::EventDeletion, "").tag(Tag::parse(["e", &id]).unwrap()).finalize(k).unwrap();
            store.ingest_relay_message(&relay_msg(&d)).unwrap();
            assert!(store.wait_for(&serde_json::json!({"ids": [d.id.to_hex()]}).to_string(), 1, Duration::from_secs(5)));
            assert_eq!(store.is_deleted(&id, &a.public_key().to_hex()), deleted);
        }
    }

    #[test]
    fn follow_set_follows_the_newest_list() {
        let store = Store::open(&tmpdir("follows"), 64 * 1024 * 1024).unwrap();
        let (a, b) = (Keys::generate(), Keys::generate());
        let friends: Vec<String> = (0..3).map(|_| Keys::generate().public_key().to_hex()).collect();
        let (pa, pb) = (a.public_key().to_hex(), b.public_key().to_hex());
        assert!(store.follow_set(&pa).is_empty());
        // a longer list, then a shorter one (unfollow), then another account's
        for (t, k, who) in [(1u64, &a, &friends[..2]), (2, &a, &friends[2..]), (3, &b, &friends[..1])] {
            let e = EventBuilder::new(Kind::ContactList, "").tags(who.iter().map(|p| Tag::parse(["p", p]).unwrap())).custom_created_at(Timestamp::from(1_700_000_000 + t)).finalize(k).unwrap();
            store.ingest_relay_message(&relay_msg(&e)).unwrap();
            assert!(store.wait_for(&serde_json::json!({"ids": [e.id.to_hex()]}).to_string(), 1, Duration::from_secs(5)));
            for _ in 0..2 {
                assert_eq!(*store.follow_set(&k.public_key().to_hex()), who.iter().cloned().collect::<HashSet<_>>());
            }
        }
        for p in [&pa, &pb, &pa] {
            assert_eq!(*store.follow_set(p), store.follows(p).into_iter().collect::<HashSet<_>>());
        }
    }

    #[test]
    fn feed_after_has_no_gaps() {
        let store = Store::open(&tmpdir("after"), 64 * 1024 * 1024).unwrap();
        let k = Keys::generate();
        let base_t = 1_700_000_000u64;
        // two kinds, three posts of each kind per 10 s (same second)
        let mut want: Vec<(u64, String)> = vec![];
        for i in 0..120u64 {
            let t = base_t + i / 6 * 10;
            let kind = if i % 2 == 0 { Kind::TextNote } else { Kind::Repost };
            let e = EventBuilder::new(kind, format!("n{i}")).custom_created_at(Timestamp::from(t)).finalize(&k).unwrap();
            store.ingest_relay_message(&relay_msg(&e)).unwrap();
            want.push((t, e.id.to_hex()));
        }
        let base = serde_json::json!({"kinds": [1, 6], "authors": [k.public_key().to_hex()]});
        assert!(store.wait_for(&base.to_string(), 120, Duration::from_secs(5)));
        let now = base_t + 1000;
        for limit in [6u32, 10, 50, 119, 120, 500] {
            for after in [base_t - 1, base_t, base_t + 95, base_t + 190, base_t + 500] {
                let got = store.feed_after(&base, after, limit, now).unwrap();
                let all: Vec<_> = want.iter().filter(|(t, _)| *t > after).collect();
                assert!(got.windows(2).all(|w| w[0].created_at <= w[1].created_at));
                assert!(got.len() <= limit as usize);
                assert_eq!(got.is_empty(), all.is_empty(), "limit {limit} after {after}");
                if all.len() <= limit as usize {
                    assert_eq!(got.len(), all.len(), "limit {limit} after {after}");
                }
                // nothing skipped: every post up to the last one returned is there
                let last = got.last().map_or(0, |n| n.created_at);
                let ids: std::collections::HashSet<_> = got.iter().map(|n| n.id.clone()).collect();
                assert_eq!(ids.len(), got.len());
                assert!(all.iter().filter(|(t, _)| *t <= last).all(|(_, id)| ids.contains(id)), "limit {limit} after {after}");
            }
        }
    }

    #[test]
    fn a_preview_keeps_references_whole() {
        let r = format!("nostr:nevent1{}", "q".repeat(150));
        let a = |n| "あ".repeat(n);
        assert_eq!(preview_start(&a(130)), a(120));
        assert_eq!(preview_start(&format!("{}{r}{}", a(100), a(30))), format!("{}{r}{}", a(100), a(20)));
        assert_eq!(preview_start(&format!("{}{r}", a(119))), format!("{}{r}", a(119)));
        assert_eq!(preview_start(&format!("{}{r}", a(120))), a(120));
        assert_eq!(preview_start(&format!("{r} ").repeat(50)), format!("{}{r} ", format!("{r} ").repeat(7)));
    }

    #[test]
    fn channel_roundtrip() {
        let store = Store::open(&tmpdir("chan"), 64 * 1024 * 1024).unwrap();
        let alice = Keys::generate();
        let bob = Keys::generate();
        let create = EventBuilder::new(Kind::ChannelCreation, r#"{"name":"nostr-dev","about":"dev chat","picture":""}"#)
            .finalize(&alice)
            .unwrap();
        let cid = create.id.to_hex();
        store.ingest_relay_message(&relay_msg(&create)).unwrap();

        let update = EventBuilder::new(Kind::ChannelMetadata, r#"{"about":"Nostr 開発の雑談"}"#)
            .tag(Tag::parse(["e", &cid]).unwrap())
            .custom_created_at(Timestamp::from(create.created_at.as_secs() + 1))
            .finalize(&alice)
            .unwrap();
        store.ingest_relay_message(&relay_msg(&update)).unwrap();
        // a kind 41 from someone else must be ignored
        let fake = EventBuilder::new(Kind::ChannelMetadata, r#"{"name":"hijacked"}"#)
            .tag(Tag::parse(["e", &cid]).unwrap())
            .custom_created_at(Timestamp::from(create.created_at.as_secs() + 2))
            .finalize(&bob)
            .unwrap();
        store.ingest_relay_message(&relay_msg(&fake)).unwrap();

        let mut ids: Vec<String> = vec![];
        for i in 0..5u64 {
            let mut b = EventBuilder::new(Kind::ChannelMessage, format!("msg {i}"))
                .tag(Tag::parse(["e", &cid, "", "root"]).unwrap())
                .custom_created_at(Timestamp::from(1_700_000_000 + i));
            if i == 4 {
                b = b.tag(Tag::parse(["e", &ids[0], "", "reply"]).unwrap());
            }
            let m = b.finalize(if i % 2 == 0 { &alice } else { &bob }).unwrap();
            ids.push(m.id.to_hex());
            store.ingest_relay_message(&relay_msg(&m)).unwrap();
            // duplicates are dropped by nostrdb
            store.ingest_relay_message(&relay_msg(&m)).unwrap();
        }
        // a message with a bad signature must not be stored
        let mut bad: serde_json::Value = serde_json::from_str(
            &EventBuilder::new(Kind::ChannelMessage, "forged").tag(Tag::parse(["e", &cid, "", "root"]).unwrap()).finalize(&bob).unwrap().as_json(),
        )
        .unwrap();
        bad["content"] = "tampered".into();
        store.ingest_relay_message(&format!("[\"EVENT\",\"s\",{bad}]")).unwrap();

        let f = format!("{{\"kinds\":[42],\"#e\":[\"{cid}\"]}}");
        assert!(store.wait_for(&f, 5, Duration::from_secs(5)));
        assert!(store.wait_for(&format!("{{\"kinds\":[41],\"authors\":[\"{}\"]}}", alice.public_key().to_hex()), 1, Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(200));

        let msgs = store.channel_messages(&cid, 50, None).unwrap();
        assert_eq!(msgs.iter().map(|m| m.content.as_str()).collect::<Vec<_>>(), ["msg 0", "msg 1", "msg 2", "msg 3", "msg 4"]);
        assert_eq!(msgs[4].reply_to.as_deref(), Some(ids[0].as_str()));
        let last2 = store.channel_messages(&cid, 2, None).unwrap();
        assert_eq!(last2.iter().map(|m| m.content.as_str()).collect::<Vec<_>>(), ["msg 3", "msg 4"]);
        let older = store.channel_messages(&cid, 2, Some(1_700_000_003)).unwrap();
        assert_eq!(older.iter().map(|m| m.content.as_str()).collect::<Vec<_>>(), ["msg 1", "msg 2"]);

        let info = store.channel_info(&cid).unwrap().unwrap();
        assert_eq!(info.name, "nostr-dev");
        assert_eq!(info.about, "Nostr 開発の雑談");
        assert_eq!(info.creator, alice.public_key().to_hex());
    }
}

#[cfg(test)]
mod search_tests {
    use super::Store;
    use nostr::prelude::*;

    #[test]
    fn search_finds_every_prefix_match() {
        let dir = std::env::temp_dir().join(format!("nosnya-srch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Store::open(dir.to_str().unwrap(), 64 * 1024 * 1024).unwrap();
        for (n, d) in [("alice", "ありす"), ("albert", ""), ("bob", "")] {
            let k = Keys::generate();
            let c = if d.is_empty() { format!(r#"{{"name":"{n}"}}"#) } else { format!(r#"{{"name":"{n}","display_name":"{d}"}}"#) };
            let ev = EventBuilder::new(Kind::Metadata, c).finalize(&k).unwrap();
            s.ingest_relay_message(&format!(r#"["EVENT","s",{}]"#, ev.as_json())).unwrap();
        }
        assert!(s.wait_for(r#"{"kinds":[0]}"#, 3, std::time::Duration::from_secs(3)));
        std::thread::sleep(std::time::Duration::from_millis(300));
        let r = s.search_profiles("al", 10);
        assert_eq!(r.len(), 2);
        assert_eq!(s.search_profiles("ありす", 10).len(), 1);
        assert_eq!(s.search_profiles("zz", 10).len(), 0);
    }
}

/// Order-free digest of event ids (XOR of their first 8 bytes).
pub fn id_digest<'a>(ids: impl Iterator<Item = &'a [u8; 32]>) -> u64 {
    ids.fold(0, |acc, id| acc ^ u64::from_le_bytes(id[..8].try_into().unwrap_or([0; 8])))
}

#[cfg(test)]
mod id_digest_tests {
    use super::id_digest;

    #[test]
    fn a_late_event_among_the_head_changes_the_digest() {
        let id = |b: u8| [b; 32];
        let head = [id(1), id(2), id(3)];
        let before = id_digest(head.iter());
        // same count, same newest: one row swapped for a late one
        let after = id_digest([id(1), id(9), id(3)].iter());
        assert_ne!(before, after);
        // order does not matter
        assert_eq!(before, id_digest([id(3), id(1), id(2)].iter()));
    }
}
