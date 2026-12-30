//! What is kept of the events behind the own statistics: who, when, what kind and
//! about which post, never the text. One small file per account.
use std::collections::{HashMap, HashSet};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use nostr::prelude::*;
use sha2::{Digest, Sha256};

use super::super::history::Spans;
use super::super::{parent_of, post_parent, song_identifier, tag_value, zaps};
use crate::store::FeedNote;

/// In the data directory: a file per account, named by its public key.
const DIR: &str = "stats";
/// Another number when the meaning changes: older files are collected again.
const MAGIC: &[u8; 8] = b"nsstats2";
/// The oldest records go when the file would become larger. In memory they take
/// about twice as much, and the app has little.
pub(super) const MAX_BYTES: usize = 3 << 20;
const RECORD_BYTES: usize = 29;
/// Reactions are an emoji or a shortcode; longer ones are cut.
const REACTION_CHARS: usize = 64;
const URL_MAX: usize = 2048;
/// Quotes and deletions read from one event.
const TAGS_MAX: usize = 500;

pub(super) type Key = [u8; 32];
/// No entry in a table.
pub(super) const NONE: u32 = u32::MAX;
/// Entry of the account itself in `Book::keys`.
pub(super) const ME: u32 = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub(super) enum Sort {
    Note,
    Poll,
    /// `target`: the channel
    Message,
    /// `target`: the address, for these three; `text`: the `d` identifier
    Article,
    Song,
    Drawing,
    Reply,
    Quote,
    Repost,
    /// `text`: the reaction and its picture
    Reaction,
    /// `text`: the invoice, which counts once
    Zap,
    Deletion,
}

impl Sort {
    const ALL: [Sort; 12] = [
        Sort::Note, Sort::Poll, Sort::Message, Sort::Article, Sort::Song, Sort::Drawing,
        Sort::Reply, Sort::Quote, Sort::Repost, Sort::Reaction, Sort::Zap, Sort::Deletion,
    ];

    pub fn is_post(self) -> bool {
        (self as u8) < Sort::Reply as u8
    }

    pub fn is_work(self) -> bool {
        matches!(self, Sort::Article | Sort::Song | Sort::Drawing)
    }
}

/// One thing an event says. An event can say several (a post that is a reply).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Entry {
    pub sort: Sort,
    /// a song without content: withdrawn by its author
    pub withdrawn: bool,
    /// who did it; None for an anonymous Zap
    pub actor: Option<Key>,
    /// author of the target, as far as the event itself tells
    pub owner: Option<Key>,
    pub target: Option<Key>,
    pub text: Option<String>,
}

/// An event with a valid signature, reduced to what is counted.
pub(super) struct Reduced {
    pub id: Key,
    pub at: u32,
    pub entries: Vec<Entry>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Record {
    /// `short` of the event id
    pub id: u64,
    pub at: u32,
    pub sort: Sort,
    pub withdrawn: bool,
    /// these are places in `Book::keys`, and `text` in `Book::texts`
    pub actor: u32,
    /// author of the target; for a post (`Sort::is_post`) the post's own id
    pub owner: u32,
    pub target: u32,
    pub text: u32,
}

pub(super) fn key(hex_id: &str) -> Option<Key> {
    hex::decode(hex_id).ok()?.try_into().ok()
}

/// Addresses are kept as a hash: the same size as an event id.
pub(super) fn address_key(address: &str) -> Key {
    Sha256::digest(address.as_bytes()).into()
}

/// (address, author) of `kind:pubkey:d` of an addressable event.
fn address_of(a: &str) -> Option<(Key, Key)> {
    let mut parts = a.splitn(3, ':');
    let kind: u32 = parts.next()?.parse().ok()?;
    let author = key(parts.next()?)?;
    parts.next()?;
    (30000..40000).contains(&kind).then(|| (address_key(a), author))
}

fn tags<'a>(n: &'a FeedNote, name: &'a str) -> impl DoubleEndedIterator<Item = &'a Vec<String>> {
    n.tags.iter().filter(move |t| t.len() > 1 && t[0] == name)
}

/// The event a reply answers. Some apps mark only the root and add the event
/// answered without a mark; `parent_of` takes those for answers to the root.
fn answered(n: &FeedNote) -> Option<String> {
    let mark = |t: &Vec<String>| t.get(3).cloned().unwrap_or_default();
    let es: Vec<&Vec<String>> = tags(n, "e").filter(|t| t[1].len() == 64).collect();
    if !es.iter().any(|t| mark(t) == "reply") {
        if let Some(root) = es.iter().find(|t| mark(t) == "root") {
            if let Some(t) = es.iter().rev().find(|t| mark(t).is_empty() && t[1] != root[1]) {
                return Some(t[1].clone());
            }
        }
    }
    if n.kind == 42 { post_parent(n) } else { parent_of(&n.tags) }
}

/// Author of the event a reply answers: named in its `e` tag, known on this
/// device, or the only person mentioned. The others mentioned do not count.
fn parent_owner(n: &FeedNote, parent: &str, author_of: &dyn Fn(&str) -> Option<String>) -> Option<Key> {
    if let Some(k) = tags(n, "e").find(|t| t[1] == parent).and_then(|t| key(t.get(4)?)) {
        return Some(k);
    }
    if let Some(k) = author_of(parent).and_then(|p| key(&p)) {
        return Some(k);
    }
    let people: HashSet<&str> = tags(n, "p").map(|t| t[1].as_str()).collect();
    if people.len() == 1 { key(people.into_iter().next()?) } else { None }
}

/// What a reaction, repost or Zap is about, and whose that is.
fn target_of(n: &FeedNote) -> (Option<Key>, Option<Key>) {
    let person = tags(n, "p").next_back().and_then(|t| key(&t[1]));
    if let Some((address, author)) = tags(n, "a").find_map(|t| address_of(&t[1])) {
        return (Some(address), Some(author));
    }
    (tags(n, "e").next_back().and_then(|t| key(&t[1])), person)
}

fn reaction_text(n: &FeedNote) -> String {
    let content = if n.content.is_empty() { "+" } else { &n.content };
    let url = crate::content::emoji_map(&n.tags).remove(n.content.trim_matches(':')).filter(|u| u.len() <= URL_MAX);
    let content: String = content.chars().filter(|c| *c != '\0').take(REACTION_CHARS).collect();
    format!("{content}\0{}", url.unwrap_or_default())
}

/// The event in an EVENT message, with its signature checked.
pub(super) fn event_of(message: &str) -> Option<Event> {
    let RelayMessage::Event { event, .. } = RelayMessage::from_json(message).ok()? else { return None };
    let event = event.into_owned();
    event.verify().is_ok().then_some(event)
}

/// Reduces one event by `me`, or addressed to `me`. None: nothing in it counts.
pub(super) fn reduce(event: &Event, me: &str, author_of: &dyn Fn(&str) -> Option<String>) -> Option<Reduced> {
    let n = FeedNote {
        id: event.id.to_hex(),
        pubkey: event.pubkey.to_hex(),
        created_at: event.created_at.as_secs(),
        kind: event.kind.as_u16() as u32,
        content: event.content.clone(),
        tags: event.tags.iter().map(|t| t.as_slice().to_vec()).collect(),
    };
    let mine = n.pubkey == me;
    if !mine && n.kind != 9735 && !tags(&n, "p").any(|t| t[1] == me) {
        return None;
    }
    let actor = key(&n.pubkey);
    let entry = |sort| Entry { sort, withdrawn: false, actor, owner: None, target: None, text: None };
    let mut entries = vec![];
    match n.kind {
        1 | 42 | 1068 | 30023 | 30078 | 31892 => {
            if mine {
                entries.push(own_post(&n, entry(Sort::Note))?);
            }
            if matches!(n.kind, 1 | 42) {
                let parent = answered(&n);
                if let Some(p) = &parent {
                    entries.push(Entry { owner: parent_owner(&n, p, author_of), target: key(p), ..entry(Sort::Reply) });
                }
                for q in tags(&n, "q").filter(|t| Some(&t[1]) != parent.as_ref()).take(TAGS_MAX) {
                    if let Some((address, author)) = address_of(&q[1]) {
                        entries.push(Entry { owner: Some(author), target: Some(address), ..entry(Sort::Quote) });
                    } else if let Some(id) = key(&q[1]) {
                        let owner = q.get(3).and_then(|p| key(p)).or_else(|| key(&author_of(&q[1])?));
                        entries.push(Entry { owner, target: Some(id), ..entry(Sort::Quote) });
                    }
                }
            }
        }
        6 | 16 => {
            let (target, owner) = target_of(&n);
            entries.push(Entry { owner, target, ..entry(Sort::Repost) });
        }
        7 => {
            let (target, owner) = target_of(&n);
            entries.push(Entry { owner, target, text: Some(reaction_text(&n)), ..entry(Sort::Reaction) });
        }
        9735 => {
            let z = zaps::read_receipt(&n)?;
            let recipient = tags(&n, "p").next()?[1].clone();
            if z.sender != me && recipient != me {
                return None;
            }
            let target = tags(&n, "a").find_map(|t| address_of(&t[1])).map(|a| a.0).or_else(|| key(z.target.as_ref()?));
            let invoice = hex::encode(&Sha256::digest(z.invoice.as_bytes())[..16]);
            entries.push(Entry {
                actor: if z.anonymous { None } else { key(&z.sender) },
                owner: key(&recipient),
                target,
                text: Some(invoice),
                ..entry(Sort::Zap)
            });
        }
        5 => {
            let events = tags(&n, "e").filter_map(|t| key(&t[1]));
            let works = tags(&n, "a").filter_map(|t| address_of(&t[1])).filter(|a| Some(a.1) == actor).map(|a| a.0);
            entries.extend(events.chain(works).take(TAGS_MAX).map(|k| Entry { target: Some(k), ..entry(Sort::Deletion) }));
        }
        _ => {}
    }
    let at = u32::try_from(n.created_at).ok()?;
    (!entries.is_empty()).then_some(Reduced { id: key(&n.id)?, at, entries })
}

fn own_post(n: &FeedNote, base: Entry) -> Option<Entry> {
    let work = |sort, withdrawn| {
        let d = tag_value(&n.tags, "d").filter(|d| d.len() <= URL_MAX)?;
        let address = address_key(&format!("{}:{}:{d}", n.kind, n.pubkey));
        Some(Entry { sort, withdrawn, target: Some(address), text: Some(d), ..base.clone() })
    };
    match n.kind {
        1 => Some(base),
        1068 => Some(Entry { sort: Sort::Poll, ..base }),
        42 => Some(Entry { sort: Sort::Message, target: super::super::thread_root(&n.tags).and_then(|c| key(&c)), ..base }),
        30023 => work(Sort::Article, false),
        31892 => work(Sort::Drawing, false),
        30078 => {
            // other apps keep their data under this kind too
            song_identifier(n)?;
            work(Sort::Song, crate::song::parse(&n.content, "", String::new(), false).withdrawn)
        }
        _ => None,
    }
}

/// Which events are asked for in one go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub(super) enum Stream {
    Own,
    ToMe,
    /// Zaps we sent: written by the recipient's wallet, naming us in `P`
    ZapsSent,
}

impl Stream {
    pub const ALL: [Stream; 3] = [Stream::Own, Stream::ToMe, Stream::ZapsSent];

    pub fn kinds(self) -> &'static [u32] {
        match self {
            Stream::Own => &[1, 5, 6, 7, 16, 42, 1068, 30023, 30078, 31892],
            Stream::ToMe => &[1, 5, 6, 7, 16, 42, 9735],
            Stream::ZapsSent => &[9735],
        }
    }

    /// From one second earlier: some relays leave out the second of `since` itself.
    pub fn filter(self, me: &str, kinds: &[u32], since: u64, until: u64, limit: usize) -> String {
        let mut f = serde_json::json!({"kinds": kinds, "since": since.saturating_sub(1), "until": until, "limit": limit});
        f[match self {
            Stream::Own => "authors",
            Stream::ToMe => "#p",
            Stream::ZapsSent => "#P",
        }] = serde_json::json!([me]);
        f.to_string()
    }
}

/// The records of one account.
pub(super) struct Book {
    pub account: String,
    path: PathBuf,
    /// people, events and addresses the records name; the account itself first
    pub keys: Vec<Key>,
    /// by the start of the key
    places: HashMap<u64, u32>,
    pub texts: Vec<String>,
    text_places: HashMap<String, u32>,
    text_bytes: usize,
    pub records: Vec<Record>,
    /// events counted already, by the start of their id
    seen: HashSet<u64>,
    /// author of an answered or quoted event, looked up (NONE: not found)
    pub authors: HashMap<u32, u32>,
    /// what each relay has answered for
    pub spans: HashMap<(String, Stream), Spans>,
    /// older records were dropped to keep the file small (0: none)
    pub cut: u64,
    pub changed: bool,
    max_bytes: usize,
}

/// Enough to tell ids apart.
pub(super) fn short(id: &Key) -> u64 {
    u64::from_le_bytes(id[..8].try_into().unwrap())
}

pub(super) fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join(DIR)
}

impl Book {
    fn empty(data_dir: &Path, account: &str) -> Self {
        let mut b = Self {
            account: account.to_string(),
            path: dir(data_dir).join(account),
            keys: vec![],
            places: HashMap::new(),
            texts: vec![],
            text_places: HashMap::new(),
            text_bytes: 0,
            records: vec![],
            seen: HashSet::new(),
            authors: HashMap::new(),
            spans: HashMap::new(),
            cut: 0,
            changed: false,
            max_bytes: MAX_BYTES,
        };
        b.place(key(account).unwrap_or_default());
        b
    }

    /// Without a usable file, start again.
    pub fn open(data_dir: &Path, account: &str) -> Self {
        let mut b = Self::empty(data_dir, account);
        let Ok(file) = std::fs::File::open(&b.path) else { return b };
        if b.decode(file).is_none() {
            let _ = std::fs::remove_file(&b.path);
            b = Self::empty(data_dir, account);
        }
        b
    }

    #[cfg(test)]
    pub fn limit_bytes(&mut self, max: usize) {
        self.max_bytes = max;
    }

    fn place(&mut self, k: Key) -> u32 {
        let keys = &mut self.keys;
        *self.places.entry(short(&k)).or_insert_with(|| {
            keys.push(k);
            keys.len() as u32 - 1
        })
    }

    pub fn place_of(&self, k: &Key) -> Option<u32> {
        self.places.get(&short(k)).copied()
    }

    fn text_place(&mut self, t: String) -> u32 {
        if let Some(i) = self.text_places.get(&t) {
            return *i;
        }
        self.text_bytes += t.len() + 2;
        self.texts.push(t.clone());
        self.text_places.insert(t, self.texts.len() as u32 - 1);
        self.texts.len() as u32 - 1
    }

    pub fn add(&mut self, events: Vec<Reduced>) {
        // an eighth at a time: doubling would hold twice the memory
        if self.records.capacity() - self.records.len() < events.len() * 2 {
            self.records.reserve_exact(events.len() * 2 + self.records.len() / 8);
        }
        for e in events {
            if u64::from(e.at) < self.cut || !self.seen.insert(short(&e.id)) {
                continue;
            }
            for x in e.entries {
                let mut place = |k: Option<Key>| k.map_or(NONE, |k| self.place(k));
                let owner = if x.sort.is_post() { Some(e.id) } else { x.owner };
                let (actor, owner, target) = (place(x.actor), place(owner), place(x.target));
                let text = x.text.map_or(NONE, |t| self.text_place(t));
                self.records.push(Record { id: short(&e.id), at: e.at, sort: x.sort, withdrawn: x.withdrawn, actor, owner, target, text });
            }
            self.changed = true;
        }
        if self.bytes() > self.max_bytes {
            self.drop_oldest();
        }
    }

    fn bytes(&self) -> usize {
        self.records.len() * RECORD_BYTES + self.keys.len() * 32 + self.text_bytes + self.authors.len() * 8
    }

    /// A tenth at least, so that this is rare.
    fn drop_oldest(&mut self) {
        let mut ats: Vec<u32> = self.records.iter().map(|r| r.at).collect();
        ats.sort_unstable();
        self.cut = u64::from(ats[ats.len() / 10]) + 1;
        drop(ats);
        let (keys, texts) = (std::mem::take(&mut self.keys), std::mem::take(&mut self.texts));
        // changed in place: a second list would show in the app's memory
        let (mut records, authors) = (std::mem::take(&mut self.records), std::mem::take(&mut self.authors));
        self.places.clear();
        self.text_places.clear();
        self.text_bytes = 0;
        self.seen.clear();
        self.place(keys[ME as usize]);
        let cut = self.cut;
        records.retain(|r| u64::from(r.at) >= cut);
        for r in &mut records {
            self.seen.insert(r.id);
            let mut again = |i: u32| if i == NONE { NONE } else { self.place(keys[i as usize]) };
            let (actor, owner, target) = (again(r.actor), again(r.owner), again(r.target));
            let text = if r.text == NONE { NONE } else { self.text_place(texts[r.text as usize].clone()) };
            *r = Record { actor, owner, target, text, ..*r };
        }
        self.records = records;
        for (event, author) in authors {
            if let Some(e) = self.place_of(&keys[event as usize]) {
                let a = if author == NONE { NONE } else { self.place(keys[author as usize]) };
                self.authors.insert(e, a);
            }
        }
    }

    /// Events we answered, quoted, reposted or reacted to without saying whose they are.
    pub fn unknown_authors(&self) -> Vec<Key> {
        let own: HashSet<u32> = self.records.iter().filter(|r| r.sort.is_post()).map(|r| r.owner).collect();
        let mut places: Vec<u32> = self
            .records
            .iter()
            .filter(|r| r.actor == ME && r.owner == NONE && r.target != NONE && matches!(r.sort, Sort::Reply | Sort::Quote | Sort::Repost | Sort::Reaction))
            .map(|r| r.target)
            .filter(|t| !self.authors.contains_key(t) && !own.contains(t))
            .collect();
        places.sort_unstable();
        places.dedup();
        places.into_iter().map(|t| self.keys[t as usize]).collect()
    }

    pub fn set_author(&mut self, event: Key, author: Option<Key>) {
        let Some(e) = self.place_of(&event) else { return };
        let a = author.map_or(NONE, |a| self.place(a));
        self.authors.insert(e, a);
        self.changed = true;
    }

    pub fn cover(&mut self, relay: &str, stream: Stream, from: u64, to: u64) {
        self.spans.entry((relay.to_string(), stream)).or_default().add(from, to);
        self.changed = true;
    }

    /// Written beside the old one, then put in place: never half a file.
    pub fn save(&mut self) {
        if !self.changed {
            return;
        }
        let Some(folder) = self.path.parent() else { return };
        let tmp = self.path.with_extension("tmp");
        let write = || {
            std::fs::create_dir_all(folder)?;
            self.encode(std::fs::File::create(&tmp)?)?;
            std::fs::rename(&tmp, &self.path)
        };
        if write().is_ok() {
            self.changed = false;
        }
    }

    /// Piece by piece, with a checksum at the end: a copy of it all would show in
    /// the app's memory.
    fn encode(&self, file: std::fs::File) -> io::Result<()> {
        let mut o = Summed { inner: BufWriter::new(file), sum: Sha256::new() };
        o.write_all(MAGIC)?;
        o.write_all(&self.cut.to_le_bytes())?;
        o.num(self.keys.len())?;
        for k in &self.keys {
            o.write_all(k)?;
        }
        o.num(self.texts.len())?;
        for t in &self.texts {
            o.text(t)?;
        }
        o.num(self.records.len())?;
        for r in &self.records {
            o.write_all(&r.id.to_le_bytes())?;
            o.write_all(&[r.sort as u8 | if r.withdrawn { 0x80 } else { 0 }])?;
            for v in [r.at, r.actor, r.owner, r.target, r.text] {
                o.write_all(&v.to_le_bytes())?;
            }
        }
        o.num(self.authors.len())?;
        for (e, a) in &self.authors {
            o.write_all(&e.to_le_bytes())?;
            o.write_all(&a.to_le_bytes())?;
        }
        o.num(self.spans.len())?;
        for ((relay, stream), spans) in &self.spans {
            o.text(relay)?;
            o.write_all(&[*stream as u8])?;
            o.num(spans.0.len())?;
            for (from, to) in &spans.0 {
                o.write_all(&from.to_le_bytes())?;
                o.write_all(&to.to_le_bytes())?;
            }
        }
        let Summed { mut inner, sum } = o;
        inner.write_all(&sum.finalize())?;
        inner.flush()
    }

    fn decode(&mut self, file: std::fs::File) -> Option<()> {
        // no list can be longer than the file
        let most = file.metadata().ok()?.len();
        let mut r = Summed { inner: BufReader::new(file), sum: Sha256::new() };
        if &r.array::<8>()? != MAGIC {
            return None;
        }
        self.cut = r.u64()?;
        let account = self.keys.pop()?;
        self.places.clear();
        for _ in 0..r.u32()? {
            self.place(r.array()?);
        }
        if self.keys.first() != Some(&account) {
            return None;
        }
        for _ in 0..r.u32()? {
            let t = r.text()?;
            self.text_place(t);
        }
        let (keys, texts) = (self.keys.len() as u32, self.texts.len() as u32);
        let within = |i: u32, n: u32| i == NONE || i < n;
        let n = r.u32()?;
        if u64::from(n) * RECORD_BYTES as u64 > most {
            return None;
        }
        self.records.reserve_exact(n as usize);
        for _ in 0..n {
            let id = r.u64()?;
            let [sort] = r.array()?;
            let x = Record {
                id,
                sort: *Sort::ALL.get(usize::from(sort & 0x7f))?,
                withdrawn: sort & 0x80 != 0,
                at: r.u32()?,
                actor: r.u32()?,
                owner: r.u32()?,
                target: r.u32()?,
                text: r.u32()?,
            };
            if ![x.actor, x.owner, x.target].iter().all(|i| within(*i, keys)) || !within(x.text, texts) {
                return None;
            }
            // counting relies on these
            if x.sort.is_post() && x.owner == NONE {
                return None;
            }
            if x.sort.is_work() && (x.target == NONE || x.text == NONE) {
                return None;
            }
            self.seen.insert(id);
            self.records.push(x);
        }
        for _ in 0..r.u32()? {
            let (e, a) = (r.u32()?, r.u32()?);
            if e >= keys || !within(a, keys) {
                return None;
            }
            self.authors.insert(e, a);
        }
        for _ in 0..r.u32()? {
            let relay = r.text()?;
            let [stream] = r.array()?;
            let stream = *Stream::ALL.get(usize::from(stream))?;
            let mut spans = Spans::default();
            for _ in 0..r.u32()? {
                spans.add(r.u64()?, r.u64()?);
            }
            self.spans.insert((relay, stream), spans);
        }
        let Summed { mut inner, sum } = r;
        let mut rest = vec![];
        inner.by_ref().take(33).read_to_end(&mut rest).ok()?;
        (rest == sum.finalize().as_slice()).then_some(())
    }
}

/// Keeps the checksum of what goes through it.
struct Summed<T> {
    inner: T,
    sum: Sha256,
}

impl Summed<BufWriter<std::fs::File>> {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.sum.update(bytes);
        self.inner.write_all(bytes)
    }
    fn num(&mut self, n: usize) -> io::Result<()> {
        self.write_all(&(n as u32).to_le_bytes())
    }
    fn text(&mut self, t: &str) -> io::Result<()> {
        self.write_all(&(t.len() as u16).to_le_bytes())?;
        self.write_all(t.as_bytes())
    }
}

impl Summed<BufReader<std::fs::File>> {
    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        let mut a = [0; N];
        self.inner.read_exact(&mut a).ok()?;
        self.sum.update(a);
        Some(a)
    }
    fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }
    fn u64(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }
    fn text(&mut self) -> Option<String> {
        let mut t = vec![0; usize::from(u16::from_le_bytes(self.array()?))];
        self.inner.read_exact(&mut t).ok()?;
        self.sum.update(&t);
        String::from_utf8(t).ok()
    }
}
