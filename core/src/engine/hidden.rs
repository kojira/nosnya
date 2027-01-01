//! What muting takes out besides the muted posts themselves: reposts and quotes of
//! them, posts that were nothing but such a quote, and the pages of a list they
//! would leave empty.
use super::*;
use crate::content::Segment;
use crate::store::FeedNote;
use std::collections::HashSet;
use std::sync::atomic::Ordering;

/// how far quotes of quotes are followed
const MAX_NESTED: u8 = 4;
/// stored notes read at once while looking for ones to show
const MAX_READ: u32 = 4000;
/// the preview line of a message that is nothing but quotes
const QUOTE_ONLY: &str = "❝…❞";

/// The filter `addressable` waits with.
pub(super) fn address_filter(kind: u32, pubkey: &str, identifier: &str) -> serde_json::Value {
    serde_json::json!({"kinds": [kind], "authors": [pubkey], "#d": [identifier]})
}

/// `segs` without those at `hidden`, and without the gaps they would leave in the text.
fn without(segs: Vec<Segment>, hidden: &[bool]) -> Vec<Segment> {
    let mut out: Vec<Segment> = vec![];
    // the space before a quote taken out
    let mut gap: Option<String> = None;
    for (s, hide) in segs.into_iter().zip(hidden) {
        if *hide {
            let before = match out.last_mut() {
                Some(Segment::Text { text }) => {
                    let space = text.split_off(text.trim_end().len());
                    if text.is_empty() {
                        out.pop();
                    }
                    space
                }
                _ => String::new(),
            };
            gap = Some(gap.unwrap_or_default() + &before);
            continue;
        }
        let Some(before) = gap.take() else {
            out.push(s);
            continue;
        };
        let (mut text, rest) = match s {
            Segment::Text { text } => (text, None),
            s => (String::new(), Some(s)),
        };
        let after = &text[..text.len() - text.trim_start().len()];
        if out.is_empty() {
            text = text.trim_start().to_owned();
        } else if rest.is_some() || (before.contains('\n') && !after.contains('\n')) {
            text = before + text.trim_start();
        }
        match out.last_mut() {
            Some(Segment::Text { text: t }) => t.push_str(&text),
            _ if text.is_empty() => {}
            _ => out.push(Segment::Text { text }),
        }
        out.extend(rest);
    }
    out
}

/// `text` without `nostr:note1…` and the like that name nothing (mistyped or cut).
fn without_broken_references(text: &str) -> String {
    let mut parts = text.split("nostr:");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for p in parts {
        if ["note1", "nevent1", "naddr1", "npub1", "nprofile1"].iter().any(|k| p.starts_with(k)) {
            out.push_str(p.trim_start_matches(|c: char| c.is_ascii_alphanumeric()));
        } else {
            out.push_str("nostr:");
            out.push_str(p);
        }
    }
    out
}

impl Engine {
    /// Whether nothing of this note may be shown in a list, a quote or a preview: it is
    /// muted, reposts something hidden, or was only a quote of something hidden.
    pub(super) fn hides(&self, mutes: &Mutes, n: &FeedNote) -> bool {
        self.hides_nested(mutes, n, 0)
    }

    fn hides_nested(&self, mutes: &Mutes, n: &FeedNote, depth: u8) -> bool {
        if mutes.is_empty() {
            return false;
        }
        if mutes.hides(&n.pubkey, &n.content) || (n.kind >= 30_000 && mutes.hides(&n.pubkey, &format!("{}\n{}", addr_title(n), addr_summary(n)))) {
            return true;
        }
        if depth >= MAX_NESTED {
            return false;
        }
        match n.kind {
            6 | 16 => {
                let original = last_e(&n.tags).and_then(|id| self.store.note(&id));
                self.hides_repost(mutes, n, original.as_ref(), depth)
            }
            1 | 42 if n.content.contains("nostr:") => self.visible_segments(mutes, n.kind, crate::content::parse(&n.content, &n.tags), depth).is_none(),
            _ => false,
        }
    }

    /// `original`: the reposted note, when it is here. Until then the people named decide.
    pub(super) fn hides_repost(&self, mutes: &Mutes, repost: &FeedNote, original: Option<&FeedNote>, depth: u8) -> bool {
        if mutes.is_empty() {
            return false;
        }
        match original {
            Some(o) => self.hides_nested(mutes, o, depth + 1),
            None => {
                if let Some(id) = last_e(&repost.tags) {
                    self.awaited.lock().unwrap().insert(id);
                }
                repost.tags.iter().any(|t| t.first().map(String::as_str) == Some("p") && t.get(1).is_some_and(|p| mutes.pubkeys.contains(p)))
            }
        }
    }

    /// The parts of a post to show, without hidden quotes, and how many of the quoted
    /// notes are here. None: a hidden quote was all there was.
    pub(super) fn visible_segments(&self, mutes: &Mutes, kind: u32, segs: Vec<Segment>, depth: u8) -> Option<(Vec<Segment>, u32)> {
        let mut ready = 0;
        let hidden: Vec<bool> = segs
            .iter()
            .map(|s| {
                let (note, wait) = match s {
                    Segment::Quote { id, .. } => (self.store.note(id), id.clone()),
                    Segment::Addr { pubkey, .. } if mutes.pubkeys.contains(pubkey) => return true,
                    Segment::Addr { kind, pubkey, identifier, .. } => {
                        let f = address_filter(*kind, pubkey, identifier);
                        (self.store.feed(&f, 1, None).ok().and_then(|v| v.into_iter().last()), format!("a:{f}"))
                    }
                    _ => return false,
                };
                match note {
                    Some(n) if self.hides_nested(mutes, &n, depth + 1) => return true,
                    Some(_) => ready += 1,
                    None if !mutes.is_empty() => {
                        self.awaited.lock().unwrap().insert(wait);
                    }
                    None => {}
                }
                false
            })
            .collect();
        if !hidden.contains(&true) {
            return Some((segs, ready));
        }
        let left = without(segs, &hidden);
        // (a poll still has its choices)
        (!left.is_empty() || !matches!(kind, 1 | 42)).then_some((left, ready))
    }

    /// The preview line of a channel: the newest message that is not hidden, or none.
    pub(super) fn skip_hidden_preview(&self, s: &mut crate::chanindex::Entry) {
        let mutes = self.mutes();
        if mutes.is_empty() || s.last_pubkey.is_empty() {
            return;
        }
        // most lines tell by themselves; one that quotes something, or was cut before a muted word, has to be read
        let whole = mutes.words.is_empty() || s.last_content.chars().count() < crate::store::PREVIEW_CHARS;
        if whole && !s.last_content.contains("nostr:") && !mutes.hides(&s.last_pubkey, &s.last_content) {
            return;
        }
        let f = serde_json::json!({"kinds": [42], "#e": [s.id]});
        let shown = [1, 50].into_iter().find_map(|limit| {
            let newest = self.store.feed(&f, limit, None).unwrap_or_default();
            newest.into_iter().rev().find(|n| thread_root(&n.tags).as_deref() == Some(s.id.as_str()) && !self.hides(&mutes, n))
        });
        if let Some(n) = &shown {
            let mut unknown = vec![];
            self.unknown_quotes(n, 0, &mut unknown);
            self.ask_line_quotes(unknown);
        }
        (s.last_pubkey, s.last_content) = shown.map_or_else(Default::default, |n| (n.pubkey, crate::store::preview_start(&n.content)));
    }

    /// Quotes not here yet that decide whether a post of nothing but quotes is hidden:
    /// what `awaited` calls them, and the filter to ask with.
    fn unknown_quotes(&self, n: &FeedNote, depth: u8, out: &mut Vec<(String, String)>) {
        if depth >= MAX_NESTED || !matches!(n.kind, 1 | 42) {
            return;
        }
        let segs = crate::content::parse(&n.content, &n.tags);
        if segs.iter().any(|s| match s {
            Segment::Text { text } => !text.trim().is_empty(),
            s => !matches!(s, Segment::Quote { .. } | Segment::Addr { .. }),
        }) {
            return;
        }
        for s in &segs {
            match s {
                Segment::Quote { id, .. } => match self.store.note(id) {
                    Some(q) => self.unknown_quotes(&q, depth + 1, out),
                    None => out.push((id.clone(), serde_json::json!({"ids": [id]}).to_string())),
                },
                Segment::Addr { kind, pubkey, identifier, .. } => {
                    let f = address_filter(*kind, pubkey, identifier);
                    if self.store.feed(&f, 1, None).is_ok_and(|v| v.is_empty()) {
                        out.push((format!("a:{f}"), f.to_string()));
                    }
                }
                _ => {}
            }
        }
    }

    /// Ask our relays for them, each once and all rows of the list together. Relays named
    /// in the quotes are left for when the channel is opened.
    fn ask_line_quotes(&self, unknown: Vec<(String, String)>) {
        for (wait, filter) in unknown {
            if self.asked_notes.lock().unwrap().insert(format!("line:{wait}")) {
                self.waiting_quotes.lock().unwrap().push(filter);
            }
        }
    }

    /// The preview line as it is shown: names for the people mentioned, no references.
    pub(super) fn preview_line(&self, content: String) -> String {
        if !content.contains("nostr:") {
            return content;
        }
        let segs = crate::content::parse(&content, &[]);
        let quotes: Vec<bool> = segs.iter().map(|s| matches!(s, Segment::Quote { .. } | Segment::Addr { .. })).collect();
        let mut line = String::new();
        for s in without(segs, &quotes) {
            match s {
                Segment::Text { text } => line.push_str(&without_broken_references(&text)),
                Segment::Mention { pubkey, .. } => line.extend(["@", &self.name_of(&pubkey)]),
                Segment::Hashtag { tag } => line.extend(["#", &tag]),
                Segment::Link { url } | Segment::Image { url } | Segment::Video { url } => line.push_str(&url),
                // not made from a text without tags, or taken out above
                Segment::Emoji { .. } | Segment::Quote { .. } | Segment::Addr { .. } | Segment::Song { .. } => {}
            }
        }
        if line.trim().is_empty() { QUOTE_ONLY.to_owned() } else { line.trim_end().to_owned() }
    }

    /// Rows of the newest notes before `before` (exclusive) and not before `floor`,
    /// oldest first: goes on past hidden ones until there are `limit` rows.
    /// `read`: the newest stored notes, oldest first; `key`: id and time of one.
    pub(super) fn page_of<N, R>(
        limit: u32,
        before: Option<u64>,
        floor: u64,
        read: impl Fn(u32, Option<u64>) -> Vec<N>,
        key: impl Fn(&N) -> (&str, u64),
        rows: impl Fn(Vec<N>) -> Vec<R>,
    ) -> Vec<R> {
        let (mut until, mut ask) = (before, limit);
        let mut seen: HashSet<String> = HashSet::new();
        let mut out: Vec<R> = vec![];
        while limit > 0 && until.is_none_or(|u| u > floor) {
            let mut raw = read(ask, until);
            let more = raw.len() >= ask as usize;
            let Some(oldest) = raw.iter().map(|n| key(n).1).min() else { break };
            raw.retain(|n| {
                let (id, at) = key(n);
                at >= floor && before.is_none_or(|b| at < b) && seen.insert(id.to_owned())
            });
            let stuck = raw.is_empty();
            let had = out.len();
            if !stuck {
                let mut page = rows(raw);
                page.append(&mut out);
                out = page;
            }
            if out.len() >= limit as usize || !more || oldest < floor {
                break;
            }
            // the rest of that second too, unless it holds more than is read at once
            until = Some(if stuck && ask >= MAX_READ { oldest } else { oldest + 1 });
            // a few are missing: read few; nothing came of it: reach further
            ask = if out.len() > had { limit - out.len() as u32 + 8 } else { (ask * 2).min(MAX_READ.max(limit)) };
        }
        out.drain(..out.len().saturating_sub(limit as usize));
        out
    }

    /// The same going up: rows of the oldest notes after a time. `read`: that many of them,
    /// or fewer when it could not tell which come first.
    pub(super) fn page_after<N, R>(limit: u32, read: impl Fn(u32) -> Vec<N>, key: impl Fn(&N) -> &str, rows: impl Fn(Vec<N>) -> Vec<R>) -> Vec<R> {
        let mut ask = limit;
        let mut seen: HashSet<String> = HashSet::new();
        let mut out: Vec<R> = vec![];
        loop {
            let mut raw = read(ask);
            raw.retain(|n| seen.insert(key(n).to_owned()));
            let new = raw.len();
            if new > 0 {
                out.extend(rows(raw));
            }
            // all of them shown, or a larger read brought nothing more
            if out.len() >= limit as usize || (new > 0 && out.len() == seen.len()) || (new == 0 && ask > limit) || ask >= MAX_READ {
                break;
            }
            ask = (ask * 4).min(MAX_READ);
        }
        out.truncate(limit as usize);
        out
    }

    /// Some awaited note / addressable event is now stored (they are taken off the list).
    pub(super) fn embed_arrived(&self) -> bool {
        let waiting: Vec<String> = self.awaited.lock().unwrap().iter().cloned().collect();
        if waiting.is_empty() {
            return false;
        }
        let got: Vec<(String, FeedNote)> = waiting
            .into_iter()
            .filter_map(|w| {
                let n = match w.strip_prefix("a:") {
                    Some(f) => self.store.feed(&serde_json::from_str(f).ok()?, 1, None).ok()?.into_iter().last(),
                    None => self.store.note(&w),
                }?;
                Some((w, n))
            })
            .collect();
        {
            let mut a = self.awaited.lock().unwrap();
            for (w, _) in &got {
                a.remove(w);
            }
            // forget some asks that never came
            let extra: Vec<String> = a.iter().skip(500).cloned().collect();
            for w in extra {
                a.remove(&w);
            }
        }
        // a preview line in the channel list waited for it, or now for what it quotes
        if got.iter().any(|(w, _)| self.asked_notes.lock().unwrap().contains(&format!("line:{w}"))) {
            self.index_gen.fetch_add(1, Ordering::AcqRel);
        }
        // rows with a hidden one go: lists are built anew, like after muting
        let mutes = self.mutes();
        if got.iter().any(|(_, n)| self.hides(&mutes, n)) {
            self.mute_gen.fetch_add(1, Ordering::AcqRel);
        }
        !got.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::super::badges::tests::{engine, hex_of, t};
    use super::super::conversation::ConversationPost;
    use super::super::profile_refresh::tests::{relay, until};
    use super::*;

    fn say(k: &Keys, kind: u16, text: &str, at: u64, tags: &[Vec<String>]) -> Event {
        let tags: Vec<Tag> = tags.iter().map(|t| Tag::parse(t.iter().map(String::as_str)).unwrap()).collect();
        EventBuilder::new(Kind::from(kind), text).tags(tags).custom_created_at(Timestamp::from(at)).finalize(k).unwrap()
    }

    fn put(e: &Engine, ev: &Event) {
        e.store.ingest_own_event(&ev.as_json()).unwrap();
    }

    fn id(ev: &Event) -> String {
        ev.id.to_hex()
    }

    fn link(ev: &Event) -> String {
        format!("nostr:{}", Nip19Event::new(ev.id).to_bech32().unwrap())
    }

    fn e(ev: &Event, mark: &str) -> Vec<String> {
        t(&["e", &id(ev), "", mark])
    }

    fn repost(k: &Keys, kind: u16, of: &Event, at: u64) -> Event {
        say(k, kind, "", at, &[t(&["e", &id(of)]), t(&["p", &of.pubkey.to_hex()])])
    }

    fn login(e: &Engine) -> Keys {
        let me = Keys::generate();
        *e.keys.lock().unwrap() = Some(Signer::Local(me.clone()));
        me
    }

    fn ids(e: &Engine, feed: &str) -> Vec<String> {
        e.feed(feed.into(), 100, None).into_iter().map(|r| r.id).collect()
    }

    fn quotes(segs: &[Segment]) -> Vec<String> {
        segs.iter().filter_map(|s| if let Segment::Quote { id, .. } = s { Some(id.clone()) } else { None }).collect()
    }

    /// Waits until the engine has taken note of everything put so far, so that only what
    /// comes next can wake it. (The second label is seen a round after the first.)
    fn settle(e: &Engine) {
        let seen = || e.cat_gen.load(Ordering::Acquire);
        for i in 0..2 {
            let before = seen();
            put(e, &say(&Keys::generate(), 1985, "", 50 + i, &[]));
            until("settled", || seen() != before);
        }
    }

    /// The last field of a version: the apps rebuild their rows when it changes.
    fn rebuild(version: String) -> String {
        version.rsplit(':').next().unwrap().to_owned()
    }

    #[test]
    fn reposts_of_muted_posts_leave_every_list_and_come_back() {
        let en = engine("hide-repost");
        let me = login(&en);
        let (hidden, friend) = (Keys::generate(), Keys::generate());
        let by_person = say(&hidden, 1, "from a muted person", 100, &[]);
        let by_word = say(&friend, 1, "a Spoiler here", 101, &[]);
        let plain = say(&friend, 1, "plain", 102, &[]);
        let reposts = [repost(&friend, 6, &by_person, 110), repost(&friend, 16, &by_word, 111), repost(&friend, 6, &plain, 112)];
        for ev in [&by_person, &by_word, &plain].into_iter().chain(&reposts) {
            put(&en, ev);
        }
        let all: Vec<String> = [&by_person, &by_word, &plain].into_iter().chain(&reposts).map(id).collect();
        let kept = vec![id(&plain), id(&reposts[2])];
        let user = format!("user:{}", hex_of(&friend));
        assert_eq!(ids(&en, "global"), all);
        // on this device only
        en.set_muted_local(hex_of(&hidden), true).unwrap();
        en.set_muted_word_local("spoiler".into(), true).unwrap();
        assert_eq!(ids(&en, "global"), kept);
        assert_eq!(ids(&en, &user), kept);
        en.set_muted_local(hex_of(&hidden), false).unwrap();
        en.set_muted_word_local("spoiler".into(), false).unwrap();
        assert_eq!(ids(&en, "global"), all);
        // the synced list
        let list = serde_json::json!([["p", hex_of(&hidden)], ["word", "spoiler"]]).to_string();
        put(&en, &say(&me, 10000, &me.nip44_encrypt(&me.public_key(), &list).unwrap(), 200, &[]));
        en.mutes_changed();
        assert_eq!(ids(&en, "global"), kept);
    }

    #[test]
    fn a_repost_goes_when_its_original_arrives_muted() {
        let en = engine("hide-late");
        login(&en);
        let (hidden, friend) = (Keys::generate(), Keys::generate());
        en.set_muted_local(hex_of(&hidden), true).unwrap();
        en.set_muted_word_local("spoiler".into(), true).unwrap();
        let by_person = say(&hidden, 1, "x", 100, &[]);
        let by_word = say(&friend, 1, "a spoiler", 101, &[]);
        let known = repost(&friend, 6, &by_person, 110);
        let unknown = repost(&friend, 6, &by_word, 111);
        put(&en, &known);
        put(&en, &unknown);
        assert_eq!(ids(&en, "global"), [id(&unknown)]);
        let before = rebuild(en.feed_version("global".into()));
        put(&en, &by_word);
        until("rebuilt", || rebuild(en.feed_version("global".into())) != before);
        assert!(ids(&en, "global").is_empty());
    }

    #[test]
    fn a_repost_that_names_a_muted_person_returns_when_the_original_is_not_theirs() {
        let en = engine("hide-guess");
        login(&en);
        let (hidden, friend) = (Keys::generate(), Keys::generate());
        en.set_muted_local(hex_of(&hidden), true).unwrap();
        let original = say(&friend, 1, "fine", 100, &[]);
        let r = say(&friend, 6, "", 110, &[t(&["e", &id(&original)]), t(&["p", &hex_of(&friend)]), t(&["p", &hex_of(&hidden)])]);
        put(&en, &r);
        assert!(ids(&en, "global").is_empty());
        let before = en.card_gen.load(std::sync::atomic::Ordering::Acquire);
        put(&en, &original);
        until("redrawn", || en.card_gen.load(std::sync::atomic::Ordering::Acquire) != before);
        assert_eq!(ids(&en, "global"), [id(&original), id(&r)]);
    }

    #[test]
    fn muted_quotes_leave_no_trace() {
        let en = engine("hide-quote");
        login(&en);
        let (hidden, friend) = (Keys::generate(), Keys::generate());
        let bad = say(&hidden, 1, "muted", 100, &[]);
        let good = say(&friend, 1, "good", 101, &[]);
        let one = say(&friend, 1, &format!("look\n{}", link(&bad)), 110, &[]);
        let bare = say(&friend, 1, &format!(" {}\n", link(&bad)), 111, &[]);
        let several = say(&friend, 1, &format!("a\n{}\nb\n{}", link(&bad), link(&good)), 112, &[]);
        let bare_two = say(&friend, 1, &format!("{}\n{}", link(&bad), link(&good)), 113, &[]);
        let picture = say(&friend, 1, &format!("https://example.com/a.png {}", link(&bad)), 114, &[]);
        let nested = say(&friend, 1, &link(&bare), 115, &[]);
        let nested_text = say(&friend, 1, &link(&one), 116, &[]);
        let of_bare = repost(&friend, 6, &bare, 117);
        for ev in [&bad, &good, &one, &bare, &several, &bare_two, &picture, &nested, &nested_text, &of_bare] {
            put(&en, ev);
        }
        assert_eq!(ids(&en, "global").len(), 10);
        en.set_muted_local(hex_of(&hidden), true).unwrap();
        let rows = en.feed("global".into(), 100, None);
        let kept: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
        assert_eq!(kept, [&good, &one, &several, &bare_two, &picture, &nested_text].map(id));
        let segs = |ev: &Event| rows.iter().find(|r| r.id == id(ev)).unwrap().segments.clone();
        assert_eq!(segs(&one), [Segment::Text { text: "look".into() }]);
        assert_eq!(quotes(&segs(&several)), [id(&good)]);
        assert_eq!(segs(&several)[0], Segment::Text { text: "a\nb\n".into() });
        assert_eq!(quotes(&segs(&bare_two)), [id(&good)]);
        // the card of a post that quotes a muted one
        let card = en.quoted_note(id(&one), vec![]).unwrap();
        assert_eq!(card.segments, [Segment::Text { text: "look".into() }]);
        // no card for the muted post itself, also when an old row still asks for it
        assert!(en.quoted_note(id(&bad), vec![]).is_none());
        assert!(en.quoted_note(id(&bare), vec![]).is_none());
        // opened on purpose
        assert_eq!(en.note(id(&bad)).unwrap().content, "muted");
        en.set_muted_local(hex_of(&hidden), false).unwrap();
        assert_eq!(ids(&en, "global").len(), 10);
        assert_eq!(quotes(&en.note(id(&one)).unwrap().segments), [id(&bad)]);
    }

    #[test]
    fn quoted_articles_of_muted_people_or_words_go_too() {
        let en = engine("hide-article");
        login(&en);
        let (hidden, friend) = (Keys::generate(), Keys::generate());
        let article = |k: &Keys, d: &str, title: &str| say(k, 30023, "body", 100, &[t(&["d", d]), t(&["title", title])]);
        let (by_person, by_word) = (article(&hidden, "a", "One"), article(&friend, "b", "A Spoiler"));
        let address = |k: &Keys, d: &str| {
            let c = nostr::nips::nip01::Coordinate::new(Kind::from(30023), k.public_key()).identifier(d);
            format!("nostr:{}", Nip19Coordinate::new(c, Vec::<RelayUrl>::new()).to_bech32().unwrap())
        };
        let posts = [say(&friend, 1, &address(&hidden, "a"), 110, &[]), say(&friend, 1, &address(&friend, "b"), 111, &[])];
        for ev in [&by_person, &posts[0], &posts[1]] {
            put(&en, ev);
        }
        assert_eq!(ids(&en, "global").len(), 2);
        en.set_muted_local(hex_of(&hidden), true).unwrap();
        en.set_muted_word_local("spoiler".into(), true).unwrap();
        assert_eq!(ids(&en, "global"), [id(&posts[1])]);
        settle(&en);
        let before = rebuild(en.feed_version("global".into()));
        put(&en, &by_word);
        until("rebuilt", || rebuild(en.feed_version("global".into())) != before);
        assert!(ids(&en, "global").is_empty());
    }

    #[test]
    fn the_card_of_an_article_is_drawn_when_only_the_article_arrives() {
        let en = engine("article-card");
        let friend = Keys::generate();
        let card = || en.addressable(30023, hex_of(&friend), "a".into(), vec![]);
        assert!(card().is_none());
        settle(&en);
        let redraws = || en.card_gen.load(Ordering::Acquire);
        let before = redraws();
        put(&en, &say(&friend, 30023, "body", 100, &[t(&["d", "a"]), t(&["title", "One"])]));
        until("redrawn", || redraws() != before);
        assert_eq!(card().unwrap().title, "One");
    }

    #[test]
    fn a_quote_that_arrives_muted_goes_from_posts_and_messages() {
        let en = engine("hide-late-quote");
        login(&en);
        let friend = Keys::generate();
        en.set_muted_word_local("spoiler".into(), true).unwrap();
        let room = "ab".repeat(32);
        let place = t(&["e", &room, "", "root"]);
        let bad = say(&friend, 42, "a spoiler", 100, std::slice::from_ref(&place));
        let post = say(&friend, 1, &format!("see {}", link(&bad)), 110, &[]);
        let bare = say(&friend, 1, &link(&bad), 111, &[]);
        let message = say(&friend, 42, &format!("see {}", link(&bad)), 112, std::slice::from_ref(&place));
        let bare_message = say(&friend, 42, &link(&bad), 113, &[place]);
        for ev in [&post, &bare, &message, &bare_message] {
            put(&en, ev);
        }
        assert_eq!(ids(&en, "global").len(), 2);
        assert_eq!(en.messages(room.clone(), 10, None).len(), 2);
        let versions = || [rebuild(en.feed_version("global".into())), rebuild(en.channel_version(room.clone(), 10))];
        let before = versions();
        put(&en, &bad);
        until("rebuilt", || versions().iter().zip(&before).all(|(a, b)| a != b));
        let rows = en.feed("global".into(), 10, None);
        assert_eq!(rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>(), [id(&post)]);
        assert_eq!(rows[0].segments, [Segment::Text { text: "see".into() }]);
        let messages = en.messages(room.clone(), 10, None);
        assert_eq!(messages.iter().map(|m| m.id.clone()).collect::<Vec<_>>(), [id(&message)]);
        assert!(quotes(&messages[0].segments).is_empty());
    }

    #[test]
    fn replies_to_muted_posts_stay_without_a_preview() {
        let en = engine("hide-preview");
        let me = login(&en);
        let (hidden, friend) = (Keys::generate(), Keys::generate());
        let room = "cd".repeat(32);
        let place = t(&["e", &room, "", "root"]);
        let bad = say(&hidden, 1, "muted words", 100, &[]);
        let reply = say(&friend, 1, "reply", 101, &[e(&bad, "root")]);
        let of_reply = repost(&friend, 6, &reply, 102);
        let reaction = say(&friend, 7, "+", 103, &[t(&["e", &id(&bad)]), t(&["p", &hex_of(&me)])]);
        let chat = say(&hidden, 42, "muted chat", 104, std::slice::from_ref(&place));
        let answer = say(&friend, 42, "answer", 105, &[place, e(&chat, "reply")]);
        for ev in [&bad, &reply, &of_reply, &reaction, &chat, &answer] {
            put(&en, ev);
        }
        let previews = || {
            let rows = en.feed("global".into(), 10, None);
            let row = |ev: &Event| rows.iter().find(|r| r.id == id(ev)).unwrap().clone();
            let message = en.messages(room.clone(), 10, None).into_iter().find(|m| m.id == id(&answer)).unwrap();
            [
                row(&reply).target_content,
                row(&of_reply).reposted.unwrap().reply_to_content,
                en.feed("notifications".into(), 10, None).remove(0).target_content,
                en.quoted_note(id(&reply), vec![]).unwrap().target_content,
                message.reply_preview,
            ]
        };
        assert!(previews().iter().all(Option::is_some));
        en.set_muted_local(hex_of(&hidden), true).unwrap();
        assert!(previews().iter().all(Option::is_none));
        en.set_muted_local(hex_of(&hidden), false).unwrap();
        assert!(previews().iter().all(Option::is_some));
    }

    #[test]
    fn the_badge_counts_what_the_notifications_show() {
        let en = engine("hide-badge");
        let me = login(&en);
        let (hidden, friend) = (Keys::generate(), Keys::generate());
        let bad = say(&hidden, 1, "muted", 100, &[]);
        let mine = say(&me, 1, "mine", 100, &[]);
        let p = t(&["p", &hex_of(&me)]);
        let bare = say(&friend, 1, &link(&bad), 110, std::slice::from_ref(&p));
        let bad_repost = say(&friend, 6, "", 111, &[t(&["e", &id(&bad)]), p.clone()]);
        let kept = [say(&friend, 1, &format!("hi {}", link(&bad)), 112, &[p]), repost(&friend, 6, &mine, 113)];
        for ev in [&bad, &mine, &bare, &bad_repost, &kept[0], &kept[1]] {
            put(&en, ev);
        }
        assert_eq!((ids(&en, "notifications").len(), en.unread_notifications(0)), (4, 4));
        en.set_muted_local(hex_of(&hidden), true).unwrap();
        assert_eq!(ids(&en, "notifications"), kept.each_ref().map(id));
        assert_eq!(en.unread_notifications(0), 2);
    }

    #[test]
    fn a_page_of_hidden_rows_does_not_end_the_list() {
        let en = engine("hide-page");
        login(&en);
        let (hidden, friend) = (Keys::generate(), Keys::generate());
        let bad = say(&hidden, 1, "muted", 50, &[]);
        put(&en, &bad);
        let old: Vec<Event> = (0..4).map(|i| say(&friend, 1, &i.to_string(), 100, &[])).collect();
        let newest = say(&friend, 1, "newest", 300, &[]);
        for ev in old.iter().chain([&newest]) {
            put(&en, ev);
        }
        for i in 0..12 {
            put(&en, &repost(&friend, 6, &bad, 200 + i));
        }
        en.set_muted_local(hex_of(&hidden), true).unwrap();
        let sorted = |mut v: Vec<String>| {
            v.sort();
            v
        };
        let shown = |v: Vec<FeedRow>| sorted(v.into_iter().map(|r| r.id).collect());
        let old = sorted(old.iter().map(id).collect());
        // the newest page is hidden as a whole
        assert_eq!(shown(en.feed("global".into(), 5, Some(300))), old);
        assert_eq!(shown(en.feed_page("global".into(), 5, 300, 0)), old);
        // a page goes on past hidden rows until it is full, also within one second
        assert_eq!(en.feed_page("global".into(), 3, 301, 0).len(), 3);
        assert_eq!(en.feed_page("global".into(), 5, 301, 0).len(), 5);
        assert_eq!(en.feed_page("global".into(), 5, 301, 0).last().unwrap().id, id(&newest));
        // but not below the floor
        assert_eq!(shown(en.feed_page("global".into(), 5, 301, 150)), [id(&newest)]);
        assert_eq!(shown(en.feed_after("global".into(), 150, 5)), [id(&newest)]);
    }

    #[test]
    fn the_channel_list_shows_the_newest_message_that_is_not_hidden() {
        let en = engine("hide-channel-list");
        login(&en);
        let (hidden, friend) = (Keys::generate(), Keys::generate());
        let room = say(&friend, 40, r#"{"name":"room"}"#, 90, &[]);
        let place = t(&["e", &id(&room), "", "root"]);
        put(&en, &room);
        put(&en, &say(&friend, 42, "fine", 100, std::slice::from_ref(&place)));
        put(&en, &say(&friend, 42, &format!("{} spoiler", "a ".repeat(100)), 101, std::slice::from_ref(&place)));
        put(&en, &say(&hidden, 42, "muted", 102, &[place]));
        let last = || en.channels(0, 10).into_iter().find(|c| c.id == id(&room)).map(|c| c.last_content).unwrap_or_default();
        until("listed", || last() == "muted");
        en.set_muted_local(hex_of(&hidden), true).unwrap();
        assert!(last().starts_with("a a"));
        en.set_muted_word_local("spoiler".into(), true).unwrap();
        assert_eq!(last(), "fine");
        en.set_muted_word_local("fine".into(), true).unwrap();
        assert_eq!(last(), "");
        en.set_muted_local(hex_of(&hidden), false).unwrap();
        assert_eq!(last(), "muted");
    }

    fn last_line(e: &Engine, room: &Event) -> String {
        e.channels(0, 100).into_iter().find(|c| c.id == id(room)).map(|c| c.last_content).unwrap_or_default()
    }

    #[test]
    fn the_channel_list_never_shows_a_raw_reference() {
        let en = engine("hide-channel-raw");
        login(&en);
        let friend = Keys::generate();
        put(&en, &say(&friend, 0, r#"{"name":"mina"}"#, 80, &[]));
        until("profile", || en.store.display_name(&hex_of(&friend)).is_some());
        let away = say(&friend, 1, "not here", 90, &[]);
        let quote = link(&away);
        let npub = format!("nostr:{}", friend.public_key().to_bech32().unwrap());
        let address = {
            let c = nostr::nips::nip01::Coordinate::new(Kind::from(30023), friend.public_key()).identifier("a");
            format!("nostr:{}", Nip19Coordinate::new(c, Vec::<RelayUrl>::new()).to_bech32().unwrap())
        };
        let long = "あ".repeat(110);
        let cases = [
            (quote.clone(), QUOTE_ONLY.to_owned()),
            (format!(" {quote}\n{address}"), QUOTE_ONLY.to_owned()),
            (format!("look\n{quote}"), "look".to_owned()),
            (format!("{quote}\nlook"), "look".to_owned()),
            (format!("{quote}これ見て"), "これ見て".to_owned()),
            (format!("{npub} hi"), "@mina hi".to_owned()),
            (format!("{npub}さん、{quote}"), "@minaさん、".to_owned()),
            // where the line is cut
            (format!("{long} {quote} end"), format!("{long} end")),
            (format!("{long} {npub}"), format!("{long} @mina")),
            // no such note
            ("see nostr:note1qqqq".to_owned(), "see".to_owned()),
            // all else stays as it is
            (":kani: #cat https://example.com/a.png nostr:".to_owned(), ":kani: #cat https://example.com/a.png nostr:".to_owned()),
        ];
        let rooms: Vec<Event> = (0..cases.len()).map(|i| say(&friend, 40, &format!(r#"{{"name":"room {i}"}}"#), 90, &[])).collect();
        for (room, (text, _)) in rooms.iter().zip(&cases) {
            put(&en, room);
            put(&en, &say(&friend, 42, text, 100, &[t(&["e", &id(room), "", "root"])]));
        }
        until("listed", || rooms.iter().all(|r| !last_line(&en, r).is_empty()));
        let check = || {
            for (room, (text, want)) in rooms.iter().zip(&cases) {
                assert_eq!(&last_line(&en, room), want, "{text}");
            }
        };
        check();
        // the line is read from the store then
        en.set_muted_word_local("spoiler".into(), true).unwrap();
        check();
    }

    #[test]
    fn the_channel_list_asks_once_for_quotes_that_may_be_muted() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let en = engine("hide-channel-ask");
        login(&en);
        let (hidden, friend) = (Keys::generate(), Keys::generate());
        let bad = [say(&hidden, 1, "muted", 80, &[]), say(&hidden, 1, "muted too", 81, &[])];
        // a quote of a quote
        let outer = say(&friend, 1, &link(&bad[1]), 82, &[]);
        let good = say(&friend, 1, "good", 83, &[]);
        let beside_text = say(&friend, 1, "beside text", 84, &[]);
        let last = [link(&bad[0]), link(&outer), link(&good), format!("see {}", link(&beside_text))];
        let rooms: Vec<Event> = (0..last.len()).map(|i| say(&friend, 40, &format!(r#"{{"name":"room {i}"}}"#), 90, &[])).collect();
        for (room, text) in rooms.iter().zip(&last) {
            let place = t(&["e", &id(room), "", "root"]);
            put(&en, room);
            put(&en, &say(&friend, 42, "fine", 100, std::slice::from_ref(&place)));
            put(&en, &say(&friend, 42, text, 101, &[place]));
        }
        let lines = || rooms.iter().map(|r| last_line(&en, r)).collect::<Vec<_>>();
        until("listed", || lines() == [QUOTE_ONLY, QUOTE_ONLY, QUOTE_ONLY, "see"]);
        assert!(en.waiting_quotes.lock().unwrap().is_empty(), "nobody is muted: nothing to find out");
        en.set_muted_local(hex_of(&hidden), true).unwrap();
        // before any relay is connected
        lines();
        let (url, log) = relay(&rt, Arc::new(Mutex::new(vec![bad[0].clone(), bad[1].clone(), outer.clone(), good.clone(), beside_text.clone()])));
        en.set_fallback_relays(vec![url]);
        en.clone().start();
        // redrawn as the apps do: when the version changes
        let shown = Mutex::new((0, vec![]));
        until("the message before", || {
            let mut s = shown.lock().unwrap();
            let version = en.channels_version();
            if s.0 != version {
                *s = (version, lines());
            }
            s.1 == ["fine", "fine", QUOTE_ONLY, "see"]
        });
        lines();
        std::thread::sleep(std::time::Duration::from_millis(600));
        let asked = |ev: &Event| {
            let wanted = serde_json::json!(id(ev));
            log.lock().unwrap().iter().enumerate().filter(|(_, v)| v[0] == "REQ" && v.as_array().unwrap()[2..].iter().any(|f| f["ids"].as_array().is_some_and(|a| a.contains(&wanted)))).map(|(i, _)| i).collect::<Vec<_>>()
        };
        assert_eq!(asked(&bad[0]).len(), 1);
        assert_eq!(asked(&bad[0]), asked(&outer), "in one request");
        assert_eq!(asked(&bad[0]), asked(&good), "in one request");
        assert_eq!(asked(&bad[1]).len(), 1);
        assert!(asked(&beside_text).is_empty(), "it does not change the line");
        en.set_muted_local(hex_of(&hidden), false).unwrap();
        assert_eq!(lines(), [QUOTE_ONLY, QUOTE_ONLY, QUOTE_ONLY, "see"]);
    }

    #[test]
    fn a_muted_post_stays_in_a_conversation_only_as_a_link() {
        let en = engine("hide-talk");
        let (a, b, c) = (Keys::generate(), Keys::generate(), Keys::generate());
        let top = say(&a, 1, "top", 100, &[]);
        let mid = say(&b, 1, "muted mid", 101, &[e(&top, "root")]);
        let main = say(&a, 1, "main", 102, &[e(&top, "root"), e(&mid, "reply")]);
        let leaf = say(&b, 1, "muted leaf", 103, &[e(&main, "reply")]);
        let link_ = say(&b, 1, "muted link", 104, &[e(&main, "reply")]);
        let under = say(&c, 1, "under", 105, &[e(&link_, "reply")]);
        let only = say(&b, 1, "muted over muted", 106, &[e(&main, "reply")]);
        let below = say(&b, 1, "muted below", 107, &[e(&only, "reply")]);
        let bare = say(&c, 1, &link(&leaf), 108, &[e(&main, "reply")]);
        let text = say(&c, 1, &format!("see {}", link(&leaf)), 109, &[e(&main, "reply")]);
        for ev in [&top, &mid, &main, &leaf, &link_, &under, &only, &below, &bare, &text] {
            put(&en, ev);
        }
        let hex = id(&main);
        en.open_conversation(hex.clone());
        let shape = |v: &[ConversationPost]| -> Vec<String> { v.iter().map(|p| p.row.as_ref().map_or(format!("{:?}", p.state), |r| r.segments.iter().filter_map(|s| if let Segment::Text { text } = s { Some(text.clone()) } else { None }).collect())).collect() };
        let shown = || {
            let c = en.conversation(hex.clone());
            (shape(&c.above), shape(&c.replies))
        };
        let all = shown();
        assert_eq!((all.0.len(), all.1.len()), (2, 7));
        let version = en.conversation_version(hex.clone());
        en.set_muted_local(hex_of(&b), true).unwrap();
        assert_ne!(en.conversation_version(hex.clone()), version);
        let words = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(shown(), (words(&["top", "Muted"]), words(&["Muted", "under", "see"])));
        let talk = en.conversation(hex.clone());
        assert_eq!((talk.replies[1].depth, talk.replies[1].parent_author.clone()), (2, None));
        en.set_muted_local(hex_of(&b), false).unwrap();
        assert_eq!(shown(), all);
        // by a word, found in only one of them
        en.set_muted_word_local("muted leaf".into(), true).unwrap();
        assert_eq!(shown().1, words(&["muted link", "under", "muted over muted", "muted below", "see"]));
    }
}
