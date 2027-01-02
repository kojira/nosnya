//! Split note content into display segments: text, links, images, custom
//! emoji (NIP-30 `:shortcode:` + `emoji` tags), mentions (`nostr:npub…`,
//! `nostr:nevent…`/`note1…`) and hashtags. Done once in Rust so Swift only
//! lays out ready-made pieces.

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Segment {
    Text { text: String },
    Link { url: String },
    Image { url: String },
    /// a video file (mp4 / mov / m4v / webm): played inline
    Video { url: String },
    Emoji { shortcode: String, url: String },
    /// npub / nprofile → pubkey hex; label filled in by the engine
    Mention { pubkey: String, label: String },
    /// note / nevent → event id hex, plus relay hints from nevent
    Quote { id: String, relays: Vec<String> },
    /// naddr → addressable event (kind, author, d identifier), plus relay hints
    Addr { kind: u32, pubkey: String, identifier: String, relays: Vec<String> },
    /// An exact (note/nevent) song reference, unlike an updatable naddr.
    Song { id: String },
    Hashtag { tag: String },
}

const IMAGE_EXT: [&str; 7] = [".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".heic"];

const VIDEO_EXT: [&str; 4] = [".mp4", ".mov", ".m4v", ".webm"];

fn is_video(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase();
    VIDEO_EXT.iter().any(|e| path.ends_with(e))
}

fn is_image(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase();
    IMAGE_EXT.iter().any(|e| path.ends_with(e))
}

/// `emoji` tags: shortcode -> image url.
pub fn emoji_map(tags: &[Vec<String>]) -> HashMap<String, String> {
    tags.iter()
        .filter(|t| t.first().map(String::as_str) == Some("emoji"))
        .filter_map(|t| Some((t.get(1)?.clone(), t.get(2)?.clone())))
        .filter(|(k, v)| !k.is_empty() && v.starts_with("http"))
        .collect()
}

fn push_text(out: &mut Vec<Segment>, s: &str) {
    if s.is_empty() {
        return;
    }
    if let Some(Segment::Text { text }) = out.last_mut() {
        text.push_str(s);
    } else {
        out.push(Segment::Text { text: s.to_string() });
    }
}

/// Split plain text (no URLs / nostr: refs) on `:shortcode:` and, with `hashtags`, `#tag`.
fn split_inline(out: &mut Vec<Segment>, s: &str, emoji: &HashMap<String, String>, hashtags: bool) {
    let mut rest = s;
    'outer: while !rest.is_empty() {
        // earliest of ':' (emoji) and '#' (hashtag)
        let mut search = 0;
        while let Some(off) = rest[search..].find([':', '#']) {
            let i = search + off;
            let c = rest.as_bytes()[i];
            if c == b':' {
                if let Some(j) = rest[i + 1..].find(':') {
                    let code = &rest[i + 1..i + 1 + j];
                    if let Some(url) = emoji.get(code) {
                        push_text(out, &rest[..i]);
                        out.push(Segment::Emoji { shortcode: code.to_string(), url: url.clone() });
                        rest = &rest[i + 2 + j..];
                        continue 'outer;
                    }
                }
            } else if hashtags {
                // hashtag: '#' at start or after whitespace, followed by a word
                let prev_ok = i == 0 || rest[..i].chars().last().is_some_and(char::is_whitespace);
                let word: String = rest[i + 1..].chars().take_while(|ch| ch.is_alphanumeric() || *ch == '_').collect();
                if prev_ok && !word.is_empty() && !word.chars().all(|c| c.is_ascii_digit()) {
                    push_text(out, &rest[..i]);
                    let len = word.len();
                    out.push(Segment::Hashtag { tag: word });
                    rest = &rest[i + 1 + len..];
                    continue 'outer;
                }
            }
            search = i + 1;
        }
        push_text(out, rest);
        break;
    }
}

fn decode_ref(bech: &str) -> Option<Segment> {
    use nostr::prelude::*;
    match Nip19::from_bech32(bech).ok()? {
        Nip19::Pubkey(p) => Some(Segment::Mention { pubkey: p.to_hex(), label: String::new() }),
        Nip19::Profile(p) => Some(Segment::Mention { pubkey: p.public_key.to_hex(), label: String::new() }),
        Nip19::EventId(id) => Some(Segment::Quote { id: id.to_hex(), relays: vec![] }),
        Nip19::Event(e) => Some(Segment::Quote { id: e.event_id.to_hex(), relays: e.relays.iter().map(|r| r.to_string()).collect() }),
        Nip19::Coordinate(c) => Some(Segment::Addr {
            kind: c.coordinate.kind.as_u16() as u32,
            pubkey: c.coordinate.public_key.to_hex(),
            identifier: c.coordinate.identifier.clone(),
            relays: c.relays.iter().map(|r| r.to_string()).collect(),
        }),
        _ => None,
    }
}

pub fn parse(content: &str, tags: &[Vec<String>]) -> Vec<Segment> {
    let emoji = emoji_map(tags);
    let mut out = vec![];
    let mut rest = content;
    while !rest.is_empty() {
        // next token start: http(s):// or nostr: (or bare npub1/note1/nevent1)
        let candidates = ["https://", "http://", "nostr:"];
        let next = candidates.iter().filter_map(|p| rest.find(p).map(|i| (i, *p))).min_by_key(|(i, _)| *i);
        let Some((i, prefix)) = next else {
            split_inline(&mut out, rest, &emoji, true);
            break;
        };
        split_inline(&mut out, &rest[..i], &emoji, true);
        let tail = &rest[i..];
        let end = tail.find(|c: char| c.is_whitespace() || "<>\"「」（）、。".contains(c)).unwrap_or(tail.len());
        let mut token = &tail[..end];
        // trailing punctuation is not part of a URL
        while let Some(c) = token.chars().last() {
            if ".,!?:;)]}'".contains(c) && token.len() > prefix.len() {
                token = &token[..token.len() - c.len_utf8()];
            } else {
                break;
            }
        }
        if prefix == "nostr:" {
            // text can follow without a space (nostr:npub…さん)
            let end = token[6..].find(|c: char| !c.is_ascii_alphanumeric()).map_or(token.len(), |i| 6 + i);
            token = &token[..end];
            match decode_ref(&token[6..]) {
                Some(seg) => out.push(seg),
                None => push_text(&mut out, token),
            }
        } else if token.len() > prefix.len() {
            out.push(if is_image(token) {
                Segment::Image { url: token.to_string() }
            } else if is_video(token) {
                Segment::Video { url: token.to_string() }
            } else {
                Segment::Link { url: token.to_string() }
            });
        } else {
            push_text(&mut out, token);
        }
        rest = &tail[token.len()..];
    }
    out
}

/// Nothing to see: spaces, line breaks, and characters without a width.
/// A NIP-38 status as text and custom emoji (https pictures only), at most `max`
/// characters and emoji. Empty when it has no such emoji: then it is just its text.
pub fn status_segments(text: &str, tags: &[Vec<String>], max: usize) -> Vec<Segment> {
    let mut emoji = emoji_map(tags);
    emoji.retain(|_, url| url.starts_with("https://"));
    if emoji.is_empty() {
        return vec![];
    }
    let mut all = vec![];
    split_inline(&mut all, text, &emoji, false);
    if !all.iter().any(|s| matches!(s, Segment::Emoji { .. })) {
        return vec![];
    }
    let mut out = vec![];
    let mut left = max;
    for s in all {
        let size = if let Segment::Text { text } = &s { text.chars().count() } else { 1 };
        if size > left {
            let start: String = if let Segment::Text { text } = &s { text.chars().take(left).collect() } else { String::new() };
            push_text(&mut out, &(start + "…"));
            break;
        }
        left -= size;
        out.push(s);
    }
    out
}

fn is_blank(c: char) -> bool {
    c.is_whitespace() || c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}')
}

/// Characters as a person counts them, a custom emoji being one. Blanks, links,
/// media and `nostr:` references are none.
pub fn count_characters(content: &str, tags: &[Vec<String>]) -> usize {
    use unicode_segmentation::UnicodeSegmentation;
    let seen = |s: &str| s.graphemes(true).filter(|g| !g.chars().all(is_blank)).count();
    parse(content, tags)
        .iter()
        .map(|s| match s {
            Segment::Text { text } => seen(text),
            Segment::Hashtag { tag } => 1 + seen(tag),
            Segment::Emoji { .. } => 1,
            _ => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {

    #[test]
    fn emoji_of_a_status() {
        let text = |s: &str| Segment::Text { text: s.into() };
        let emoji = |code: &str| Segment::Emoji { shortcode: code.into(), url: format!("https://e.example/{code}.webp") };
        let tag = |code: &str| t(&["emoji", code, &format!("https://e.example/{code}.webp")]);
        let tags = [tag("gold_ingot"), tag("yudan_suruna"), tag("hoshii")];
        let status = "節:gold_ingot:慎🏍️痩:yudan_suruna::hoshii:ｾﾙﾌﾎｽﾄ？ #tag https://a.example/b.png";
        let all = [text("節"), emoji("gold_ingot"), text("慎🏍️痩"), emoji("yudan_suruna"), emoji("hoshii"), text("ｾﾙﾌﾎｽﾄ？ #tag https://a.example/b.png")];
        assert_eq!(status_segments(status, &tags, 200), all);
        // without a tag, or with a picture that is not https, it is text
        assert_eq!(status_segments(status, &[], 200), []);
        assert_eq!(status_segments(":cat:", &[t(&["emoji", "cat", "http://e.example/cat.png"])], 200), []);
        assert_eq!(status_segments(":dog::hoshii:", &tags, 200), [text(":dog:"), emoji("hoshii")]);
        assert_eq!(status_segments("12:30:hoshii:", &tags, 200), [text("12:30"), emoji("hoshii")]);
        // an emoji is one, however long its name, and never cut
        assert_eq!(status_segments(":hoshii::hoshii::hoshii:", &tags, 2), [emoji("hoshii"), emoji("hoshii"), text("…")]);
        assert_eq!(status_segments(":hoshii:あいう", &tags, 3), [emoji("hoshii"), text("あい…")]);
    }

    #[test]
    fn videos() {
        let s = parse("見て https://v.example/a.MP4?x=1 と https://v.example/b.webm", &[]);
        assert_eq!(s[1], Segment::Video { url: "https://v.example/a.MP4?x=1".into() });
        assert_eq!(s[3], Segment::Video { url: "https://v.example/b.webm".into() });
        assert!(matches!(parse("https://v.example/mp4", &[])[0], Segment::Link { .. }));
    }

    use super::*;

    fn t(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn splits_everything() {
        let tags = vec![t(&["emoji", "kani", "https://e.example/kani.png"])];
        let npub = "npub180cvv07tjdrrgpa0j7j7tmnyl2yr6yr7l8j4s3evf6u64th6gkwsyjh6w6";
        let s = format!("hi :kani: see https://x.example/a.jpg?w=1, and https://x.example/page. #nostr #123 nostr:{npub} :nope:");
        let segs = parse(&s, &tags);
        assert_eq!(
            segs,
            vec![
                Segment::Text { text: "hi ".into() },
                Segment::Emoji { shortcode: "kani".into(), url: "https://e.example/kani.png".into() },
                Segment::Text { text: " see ".into() },
                Segment::Image { url: "https://x.example/a.jpg?w=1".into() },
                Segment::Text { text: ", and ".into() },
                Segment::Link { url: "https://x.example/page".into() },
                Segment::Text { text: ". ".into() },
                Segment::Hashtag { tag: "nostr".into() },
                Segment::Text { text: " #123 ".into() },
                Segment::Mention { pubkey: "3bf0c63fcb93463407af97a5e5ee64fa883d107ef9e558472c4eb9aaaefa459d".into(), label: String::new() },
                Segment::Text { text: " :nope:".into() },
            ]
        );
    }

    #[test]
    fn quotes() {
        let id = "a".repeat(64);
        use nostr::prelude::*;
        let note = EventId::from_hex(&id).unwrap().to_bech32().unwrap();
        let segs = parse(&format!("許された！\nnostr:{note}"), &[]);
        assert_eq!(segs[1], Segment::Quote { id: id.clone(), relays: vec![] });
    }

    #[test]
    fn text_right_after_a_reference_stays() {
        let npub = "npub180cvv07tjdrrgpa0j7j7tmnyl2yr6yr7l8j4s3evf6u64th6gkwsyjh6w6";
        let segs = parse(&format!("nostr:{npub}さん https://x.example/"), &[]);
        assert!(matches!(segs[0], Segment::Mention { .. }));
        assert_eq!(segs[1], Segment::Text { text: "さん ".into() });
    }

    #[test]
    fn naddr() {
        let segs = parse("nostr:naddr1qqdhxenc94ek7mn89acxzun50ykkx6rpdaej66nfdenkcegzyqs6c22krdw7jrxuyxv4lsrsw5ju67xg55kcwus6k6qa84sf683d7qcyqqq82lsgmw9g2", &[]);
        assert_eq!(
            segs[0],
            Segment::Addr {
                kind: 30078,
                pubkey: "21ac29561b5de90cdc21995fc0707525cd78c8a52d87721ab681d3d609d1e2df".into(),
                identifier: "sfx-song/party-chaos-jingle".into(),
                relays: vec![]
            }
        );
    }

    #[test]
    fn japanese_and_plain() {
        assert_eq!(parse("こんにちは", &[]), vec![Segment::Text { text: "こんにちは".into() }]);
        let segs = parse("画像→https://i.example/猫.png。どう？", &[]);
        assert_eq!(segs[1], Segment::Image { url: "https://i.example/猫.png".into() });
        assert_eq!(segs[2], Segment::Text { text: "。どう？".into() });
        assert_eq!(parse("a#b", &[]), vec![Segment::Text { text: "a#b".into() }]);
    }

    #[test]
    fn characters_are_counted_as_a_person_does() {
        let tags = vec![t(&["emoji", "kani", "https://e.example/kani.png"])];
        let npub = "npub180cvv07tjdrrgpa0j7j7tmnyl2yr6yr7l8j4s3evf6u64th6gkwsyjh6w6";
        let mention = format!("nostr:{npub} やあ");
        let all = format!("nostr:{npub} 見て:kani:👍🏽 https://x.example/a.jpg\n#猫 です");
        for (text, want) in [
            ("", 0),
            ("こんにちは。", 6),
            ("Hello, world!", 12),
            // one each: a dakuten on its own, a family, a skin colour, a flag, a keycap, a heart
            ("か\u{3099}", 1),
            ("👨‍👩‍👧‍👦👍🏽🇯🇵1️⃣❤️", 5),
            (" \n\r\n\t\u{3000}\u{200b}\u{feff}", 0),
            ("  前 と\u{3000}後\n\n", 3),
            // links and media; what is around them counts
            ("https://x.example/a.jpg", 0),
            ("https://x.example/a.jpg\nhttps://x.example/b.mp4 https://x.example/", 0),
            ("画像→https://i.example/猫.png。どう？", 7),
            (&mention, 2),
            // an emoji without its tag is text
            (":kani: :kani::nope:", 8),
            ("#nostr #123", 10),
            (&all, 8),
        ] {
            assert_eq!(count_characters(text, &tags), want, "{text:?}");
        }
        assert_eq!(count_characters(":kani:", &[]), 6);
    }
}
