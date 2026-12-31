//! What is taken from the events behind the own statistics: who, when, what kind,
//! about which post and how long, never the text.
use std::collections::HashSet;

use nostr::prelude::*;
use sha2::{Digest, Sha256};

use super::super::{parent_of, post_parent, song_identifier, tag_value, zaps};
use crate::store::FeedNote;

/// Reactions are an emoji or a shortcode; longer ones are cut.
const REACTION_CHARS: usize = 64;
const URL_MAX: usize = 2048;
/// Quotes and deletions read from one event.
const TAGS_MAX: usize = 500;

pub(super) type Key = [u8; 32];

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
    pub const ALL: [Sort; 12] = [
        Sort::Note, Sort::Poll, Sort::Message, Sort::Article, Sort::Song, Sort::Drawing,
        Sort::Reply, Sort::Quote, Sort::Repost, Sort::Reaction, Sort::Zap, Sort::Deletion,
    ];

    pub fn is_post(self) -> bool {
        (self as u8) < Sort::Reply as u8
    }

    /// Own posts whose characters are counted.
    pub fn is_text(self) -> bool {
        matches!(self, Sort::Note | Sort::Poll | Sort::Message)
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
    /// of the post, where `Sort::is_text`
    pub characters: u32,
}

/// An event with a valid signature, reduced to what is counted.
pub(super) struct Reduced {
    pub id: Key,
    pub at: u32,
    pub entries: Vec<Entry>,
}

pub(super) fn key(hex_id: &str) -> Option<Key> {
    hex::decode(hex_id).ok()?.try_into().ok()
}

/// Enough to tell ids apart; in the order of the ids.
pub(super) fn short(id: &Key) -> u64 {
    u64::from_be_bytes(id[..8].try_into().unwrap())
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
    let entry = |sort| Entry { sort, withdrawn: false, actor, owner: None, target: None, text: None, characters: 0 };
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
    let characters = || crate::content::count_characters(&n.content, &n.tags) as u32;
    match n.kind {
        1 => Some(Entry { characters: characters(), ..base }),
        1068 => Some(Entry { sort: Sort::Poll, characters: characters(), ..base }),
        42 => {
            let channel = super::super::thread_root(&n.tags).and_then(|c| key(&c));
            Some(Entry { sort: Sort::Message, target: channel, characters: characters(), ..base })
        }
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
