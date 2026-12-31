//! The records of one account, in one file that only grows: memory holds what is
//! needed to tell known events from new ones, and counting reads the file through.
//!
//! After the header come frames: length, checksum, items. What a relay answered
//! and the stretch of time it answered for are written together, so whatever is
//! cut off at the end is asked for again.
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::super::history::Spans;
use super::records::{key, short, Entry, Key, Reduced, Sort, Stream};

/// In the data directory: a file per account, named by its public key.
const DIR: &str = "stats";
/// Another number when the meaning changes: older files are collected again.
const MAGIC: &[u8; 8] = b"nsstats4";
/// The magic and the account.
const HEADER: u64 = 40;
/// The oldest records go when there are more. An event takes about 80 bytes in
/// the file, and 8 in memory (some 20 while counting).
const MAX_BYTES: u64 = 64 << 20;
const MAX_EVENTS: usize = 500_000;
/// A frame is closed when it has this much: they are read one at a time.
const FRAME: usize = 64 << 10;
/// One event has 500 items at most.
const FRAME_MAX: usize = 1 << 20;
const FRAME_HEAD: usize = 12;
/// More than any single item takes.
const ITEM_MAX: usize = 4096;

// the first byte of an item: a `Sort`, or one of these
const WITHDRAWN: u8 = 0x80;
const AUTHOR: u8 = 0x20;
const COVER: u8 = 0x21;
const CUT: u8 = 0x22;
// what a record has, its second byte
const ACTOR_ME: u8 = 1;
const ACTOR: u8 = 2;
const OWNER_ME: u8 = 4;
const OWNER: u8 = 8;
const TARGET: u8 = 16;
/// the whole id, where it is shown or looked up later
const TARGET_KEY: u8 = 32;
const TEXT: u8 = 64;

/// Somebody a record names; `at`: where in the file their key is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Who<'a> {
    Nobody,
    Me,
    Other { key: &'a Key, at: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Record<'a> {
    pub sort: Sort,
    pub withdrawn: bool,
    /// ids are `short`, except where a whole one is named
    pub id: u64,
    /// of our own posts
    pub post: Option<&'a Key>,
    pub at: u32,
    /// Nobody: an anonymous Zap
    pub actor: Who<'a>,
    /// author of the target, as far as the event itself tells
    pub owner: Who<'a>,
    pub target: Option<u64>,
    pub target_key: Option<&'a Key>,
    pub text: &'a str,
    /// of an own post in words
    pub characters: u32,
    /// where in the file this record is
    pub place: u32,
}

pub(super) enum Item<'a> {
    Record(Record<'a>),
    /// author of an answered or quoted event, looked up; None: not found
    Author { event: u64, author: Option<(u64, u32)> },
    Cover { relay: &'a str, stream: Stream, from: u64, to: u64 },
    Cut(u64),
}

/// Reads items one after the other; `at`: where in the file it is.
struct Reader<'a> {
    rest: &'a [u8],
    at: u32,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = (self.rest.get(..n)?, &self.rest[n..]);
        self.rest = b;
        self.at += n as u32;
        Some(a)
    }
    fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn key(&mut self) -> Option<&'a Key> {
        self.take(32)?.try_into().ok()
    }
    fn text(&mut self) -> Option<&'a str> {
        let n = u16::from_le_bytes(self.take(2)?.try_into().ok()?);
        std::str::from_utf8(self.take(n.into())?).ok()
    }
    fn who(&mut self, flags: u8, me: u8, other: u8) -> Option<Who<'a>> {
        if flags & me != 0 {
            return Some(Who::Me);
        }
        let at = self.at;
        Some(if flags & other != 0 { Who::Other { key: self.key()?, at } } else { Who::Nobody })
    }

    fn item(&mut self) -> Option<Item<'a>> {
        let place = self.at;
        let first = self.byte()?;
        match first {
            AUTHOR => {
                let (event, known) = (self.u64()?, self.byte()? != 0);
                let at = self.at;
                let author = if known { Some((short(self.key()?), at)) } else { None };
                return Some(Item::Author { event, author });
            }
            COVER => {
                let stream = *Stream::ALL.get(usize::from(self.byte()?))?;
                return Some(Item::Cover { stream, from: self.u64()?, to: self.u64()?, relay: self.text()? });
            }
            CUT => return Some(Item::Cut(self.u64()?)),
            _ => {}
        }
        let sort = *Sort::ALL.get(usize::from(first & !WITHDRAWN))?;
        let flags = self.byte()?;
        let at = self.u32()?;
        let post = if sort.is_post() { Some(self.key()?) } else { None };
        let id = match post {
            Some(k) => short(k),
            None => self.u64()?,
        };
        let actor = self.who(flags, ACTOR_ME, ACTOR)?;
        let owner = self.who(flags, OWNER_ME, OWNER)?;
        let target_key = if flags & TARGET_KEY != 0 { Some(self.key()?) } else { None };
        let target = if flags & TARGET != 0 { Some(self.u64()?) } else { target_key.map(short) };
        let text = if flags & TEXT != 0 { self.text()? } else { "" };
        let characters = if sort.is_text() { self.u32()? } else { 0 };
        // counting relies on this
        if sort.is_work() && target.is_none() {
            return None;
        }
        Some(Item::Record(Record { sort, withdrawn: first & WITHDRAWN != 0, id, post, at, actor, owner, target, target_key, text, characters, place }))
    }
}

/// Items on their way into the file.
#[derive(Default)]
struct Writer {
    /// closed frames
    done: Vec<u8>,
    open: Vec<u8>,
}

impl Writer {
    fn close(&mut self) {
        if !self.open.is_empty() {
            self.done.extend((self.open.len() as u32).to_le_bytes());
            self.done.extend(&Sha256::digest(&self.open)[..8]);
            self.done.append(&mut self.open);
        }
    }
    /// Between two events: one of them never lies in two frames.
    fn pause(&mut self) {
        if self.open.len() >= FRAME {
            self.close();
        }
    }
    fn text(&mut self, t: &str) {
        self.open.extend((t.len() as u16).to_le_bytes());
        self.open.extend(t.as_bytes());
    }
    fn record(&mut self, e: &Reduced, x: &Entry, me: &Key) {
        let mine = x.actor.as_ref() == Some(me);
        // to look up whose it is, or to show the channel
        let whole = x.sort == Sort::Message || (mine && x.owner.is_none() && matches!(x.sort, Sort::Reply | Sort::Quote | Sort::Repost | Sort::Reaction));
        let who = |k: &Option<Key>, is_me: u8, other: u8| match k {
            Some(k) if k == me => is_me,
            Some(_) => other,
            None => 0,
        };
        let target = if x.target.is_none() { 0 } else if whole { TARGET_KEY } else { TARGET };
        let flags = who(&x.actor, ACTOR_ME, ACTOR) | who(&x.owner, OWNER_ME, OWNER) | target | if x.text.is_some() { TEXT } else { 0 };
        self.open.extend([x.sort as u8 | if x.withdrawn { WITHDRAWN } else { 0 }, flags]);
        self.open.extend(e.at.to_le_bytes());
        if x.sort.is_post() {
            self.open.extend(e.id);
        } else {
            self.open.extend(short(&e.id).to_le_bytes());
        }
        for k in [x.actor, x.owner].iter().flatten().filter(|k| *k != me) {
            self.open.extend(k);
        }
        match &x.target {
            Some(t) if whole => self.open.extend(t),
            Some(t) => self.open.extend(short(t).to_le_bytes()),
            None => {}
        }
        if let Some(t) = &x.text {
            self.text(t);
        }
        if x.sort.is_text() {
            self.open.extend(x.characters.to_le_bytes());
        }
    }
    fn cover(&mut self, relay: &str, stream: Stream, from: u64, to: u64) {
        self.open.extend([COVER, stream as u8]);
        self.open.extend(from.to_le_bytes());
        self.open.extend(to.to_le_bytes());
        self.text(relay);
    }
}

pub(super) struct Book {
    pub account: String,
    pub me: Key,
    path: PathBuf,
    /// None: it cannot be written here
    file: Option<File>,
    /// what is good in it
    len: u64,
    /// events counted already, sorted
    seen: Vec<u64>,
    /// own posts among them, each version of a work
    pub posts: usize,
    /// what each relay has answered for
    pub spans: HashMap<(String, Stream), Spans>,
    /// older records were dropped for space (0: none)
    pub cut: u64,
    /// moves when counting again would give something else
    pub version: u64,
    max: (u64, usize),
}

pub(super) fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join(DIR)
}

impl Book {
    /// Without a usable file, start again.
    pub fn open(data_dir: &Path, account: &str) -> Self {
        let path = dir(data_dir).join(account);
        let _ = std::fs::create_dir_all(dir(data_dir));
        let _ = std::fs::remove_file(path.with_extension("tmp"));
        let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path).ok();
        let me = key(account).unwrap_or_default();
        let mut b = Self { account: account.to_string(), me, path, file, len: 0, seen: vec![], posts: 0, spans: HashMap::new(), cut: 0, version: 0, max: (MAX_BYTES, MAX_EVENTS) };
        if b.load().is_none() {
            b.len = 0;
            let _ = b.start();
        }
        b
    }

    #[cfg(test)]
    pub fn limit(&mut self, bytes: u64, events: usize) {
        self.max = (bytes, events);
    }

    pub fn events(&self) -> usize {
        self.seen.len()
    }

    #[cfg(test)]
    pub fn bytes(&self) -> u64 {
        self.len
    }

    fn start(&mut self) -> io::Result<()> {
        let file = self.file.as_ref().ok_or(io::ErrorKind::NotFound)?;
        file.set_len(0)?;
        file.write_all_at(&header(&self.me), 0)?;
        self.len = HEADER;
        Ok(())
    }

    /// Reads what is needed in memory. What follows a damaged frame is dropped.
    fn load(&mut self) -> Option<()> {
        let file = self.file.take()?;
        let mut head = [0; HEADER as usize];
        let good = file.read_exact_at(&mut head, 0).is_ok() && head == header(&self.me);
        let mut index = Index::default();
        let len = if good { frames(&file, file.metadata().ok()?.len(), true, |r| index.frame(r)) } else { 0 };
        if good {
            let _ = file.set_len(len);
        }
        self.file = Some(file);
        self.len = len;
        self.take_index(index);
        good.then_some(())
    }

    fn take_index(&mut self, mut i: Index) {
        i.seen.sort_unstable();
        (self.seen, self.posts, self.spans, self.cut) = (i.seen, i.posts, i.spans, i.cut);
        self.version += 1;
    }

    /// Everything in the file, in the order it came. None: it could not be read.
    pub fn each(&self, mut f: impl FnMut(Item)) -> Option<()> {
        let end = frames(self.file.as_ref()?, self.len, false, |mut r| {
            while !r.rest.is_empty() {
                f(r.item()?);
            }
            Some(())
        });
        (end == self.len).then_some(())
    }

    pub fn each_record(&self, mut f: impl FnMut(Record)) -> Option<()> {
        self.each(|i| if let Item::Record(r) = i { f(r) })
    }

    /// The record at a place in the file.
    pub fn record<T>(&self, place: u32, f: impl FnOnce(Record) -> T) -> Option<T> {
        let mut buf = vec![0; ITEM_MAX];
        let n = self.file.as_ref()?.read_at(&mut buf, place.into()).ok()?;
        match (Reader { rest: &buf[..n], at: place }).item()? {
            Item::Record(r) => Some(f(r)),
            _ => None,
        }
    }

    pub fn key(&self, at: u32) -> Option<Key> {
        let mut k = [0; 32];
        self.file.as_ref()?.read_exact_at(&mut k, at.into()).ok()?;
        Some(k)
    }

    /// The new ones among `events`, and that this relay has nothing more to say
    /// about [from, to). False: not written, so neither counts.
    #[must_use]
    pub fn add(&mut self, events: &[Reduced], covered: Option<(&str, Stream, u64, u64)>) -> bool {
        let mut out = Writer::default();
        let mut new: Vec<u64> = vec![];
        let mut posts = 0;
        for e in events {
            let id = short(&e.id);
            if u64::from(e.at) < self.cut || self.seen.binary_search(&id).is_ok() {
                continue;
            }
            let Err(place) = new.binary_search(&id) else { continue };
            new.insert(place, id);
            out.pause();
            for x in &e.entries {
                out.record(e, x, &self.me);
                posts += usize::from(x.sort.is_post());
            }
        }
        if let Some((relay, stream, from, to)) = covered {
            out.cover(relay, stream, from, to);
        }
        if !self.append(out) {
            return false;
        }
        if let Some((relay, stream, from, to)) = covered {
            self.spans.entry((relay.to_string(), stream)).or_default().add(from, to);
        }
        if !new.is_empty() {
            self.posts += posts;
            self.version += 1;
            merge(&mut self.seen, &new);
            if (self.len > self.max.0 || self.seen.len() > self.max.1) && self.drop_oldest().is_err() {
                // as it was
                let _ = self.load();
            }
        }
        true
    }

    pub fn set_authors(&mut self, found: &[(Key, Option<Key>)]) -> bool {
        let mut out = Writer::default();
        for (event, author) in found {
            out.pause();
            out.open.push(AUTHOR);
            out.open.extend(short(event).to_le_bytes());
            out.open.push(author.is_some().into());
            out.open.extend(author.iter().flatten());
        }
        self.version += u64::from(!found.is_empty());
        self.append(out)
    }

    /// Always after what is good: the rest of a failed attempt is written over.
    fn append(&mut self, mut out: Writer) -> bool {
        out.close();
        let written = self.len >= HEADER && self.file.as_ref().is_some_and(|f| f.write_all_at(&out.done, self.len).is_ok());
        if written {
            self.len += out.done.len() as u64;
        }
        written
    }

    /// A tenth, so that this is rare. Into a second file, put in place when whole.
    fn drop_oldest(&mut self) -> io::Result<()> {
        let unread = || io::Error::from(io::ErrorKind::InvalidData);
        // not both lists at a time
        let mut ats: Vec<u32> = Vec::with_capacity(std::mem::take(&mut self.seen).len());
        let mut last = None;
        self.each_record(|r| {
            if last.replace(r.id) != Some(r.id) {
                ats.push(r.at);
            }
        })
        .ok_or_else(unread)?;
        let tenth = ats.len() / 10;
        let cut = u64::from(*ats.select_nth_unstable(tenth).1) + 1;
        drop(ats);

        let tmp = self.path.with_extension("tmp");
        let file = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&tmp)?;
        file.write_all_at(&header(&self.me), 0)?;
        let mut len = HEADER;
        let mut out = Writer::default();
        out.open.push(CUT);
        out.open.extend(cut.to_le_bytes());
        for ((relay, stream), spans) in &self.spans {
            for (from, to) in &spans.0 {
                out.cover(relay, *stream, *from, *to);
            }
        }
        let mut last = None;
        let mut written = Ok(());
        frames(self.file.as_ref().ok_or_else(unread)?, self.len, false, |mut r| {
            while !r.rest.is_empty() {
                let all = r.rest;
                let id = match r.item()? {
                    Item::Record(x) if u64::from(x.at) >= cut => Some(x.id),
                    Item::Author { .. } => None,
                    _ => continue,
                };
                if id.is_none() || id != last {
                    out.pause();
                }
                last = id;
                out.open.extend(&all[..all.len() - r.rest.len()]);
            }
            written = file.write_all_at(&out.done, len);
            len += out.done.len() as u64;
            out.done.clear();
            written.is_ok().then_some(())
        });
        written?;
        out.close();
        file.write_all_at(&out.done, len)?;
        std::fs::rename(&tmp, &self.path)?;
        self.file = Some(file);
        self.load().ok_or_else(unread)
    }
}

fn header(me: &Key) -> [u8; HEADER as usize] {
    let mut h = [0; HEADER as usize];
    h[..8].copy_from_slice(MAGIC);
    h[8..].copy_from_slice(me);
    h
}

/// Hands over one frame after the other; returns where the last good one ends.
fn frames(file: &File, len: u64, check: bool, mut f: impl FnMut(Reader) -> Option<()>) -> u64 {
    let mut at = HEADER;
    let mut buf = vec![];
    loop {
        let mut head = [0; FRAME_HEAD];
        let start = at + FRAME_HEAD as u64;
        if start > len || file.read_exact_at(&mut head, at).is_err() {
            return at;
        }
        let n = u32::from_le_bytes(head[..4].try_into().unwrap()) as usize;
        if n == 0 || n > FRAME_MAX || start + n as u64 > len {
            return at;
        }
        buf.resize(n, 0);
        if file.read_exact_at(&mut buf, start).is_err() || (check && Sha256::digest(&buf)[..8] != head[4..]) || f(Reader { rest: &buf, at: start as u32 }).is_none() {
            return at;
        }
        at = start + n as u64;
    }
}

/// What `Book` holds in memory, read from the file.
#[derive(Default)]
struct Index {
    seen: Vec<u64>,
    posts: usize,
    spans: HashMap<(String, Stream), Spans>,
    cut: u64,
}

impl Index {
    fn frame(&mut self, mut r: Reader) -> Option<()> {
        while !r.rest.is_empty() {
            match r.item()? {
                Item::Record(x) => {
                    if self.seen.last() != Some(&x.id) {
                        room(&mut self.seen, 1);
                        self.seen.push(x.id);
                    }
                    self.posts += usize::from(x.sort.is_post());
                }
                Item::Cover { relay, stream, from, to } => self.spans.entry((relay.to_string(), stream)).or_default().add(from, to),
                Item::Cut(at) => self.cut = at,
                Item::Author { .. } => {}
            }
        }
        Some(())
    }
}

/// An eighth at a time: doubling would hold twice the memory.
fn room<T>(v: &mut Vec<T>, more: usize) {
    if v.capacity() - v.len() < more {
        v.reserve_exact(more + v.len() / 8 + 512);
    }
}

/// Both sorted; in place, from the end.
fn merge(all: &mut Vec<u64>, new: &[u64]) {
    room(all, new.len());
    let mut old = all.len();
    all.resize(old + new.len(), 0);
    for (i, n) in new.iter().enumerate().rev() {
        let below = all[..old].partition_point(|a| a < n);
        all.copy_within(below..old, below + i + 1);
        all[below + i] = *n;
        old = below;
    }
}
