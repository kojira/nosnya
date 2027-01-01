//! The line a composer puts into a post for the song being listened to, made
//! from the user's format (`♪ {title} / {artist} #nowplaying`). Song data comes
//! from other apps: it must not break the post, mention anyone or add a hashtag.

use unicode_segmentation::UnicodeSegmentation;

/// What a music app says about the song; empty when it does not say.
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct NowPlayingSong {
    pub title: String,
    pub artist: String,
    pub album: String,
}

/// Characters of one field; the rest becomes `…`.
const MAX_FIELD: usize = 200;

const BRACKETS: [(char, char); 17] = [
    ('(', ')'),
    ('[', ']'),
    ('<', '>'),
    ('（', '）'),
    ('［', '］'),
    ('【', '】'),
    ('〔', '〕'),
    ('「', '」'),
    ('『', '』'),
    ('〈', '〉'),
    ('《', '》'),
    ('“', '”'),
    ('‘', '’'),
    ('«', '»'),
    ('"', '"'),
    ('\'', '\''),
    ('*', '*'),
];

/// The text for `song`. A field without a value goes together with the brackets
/// around it and the separator next to it; the hashtags of the format stay.
#[uniffi::export]
pub fn now_playing_text(format: String, song: NowPlayingSong) -> String {
    let song = NowPlayingSong { title: plain(&song.title), artist: plain(&song.artist), album: plain(&song.album) };
    format.lines().filter_map(|l| line(l, &song)).collect::<Vec<_>>().join("\n").trim().to_string()
}

/// `piece` with the spaces it needs between `before` and `after`, so that a hashtag
/// at its end does not grow into the next word (also one typed later).
#[uniffi::export]
pub fn now_playing_insertion(piece: String, before: String, after: String) -> String {
    let lead = if before.chars().last().is_none_or(char::is_whitespace) { "" } else { " " };
    let trail = if after.chars().next().is_some_and(char::is_whitespace) { "" } else { " " };
    format!("{lead}{piece}{trail}")
}

/// What to add to the end of `text` for the song put in as `piece`: each of its addresses on
/// a line of its own, with a line break so that what is added later stays apart from them.
/// Empty when the song was taken out meanwhile; an address that is there already is left out.
#[uniffi::export]
pub fn now_playing_links_end(text: String, piece: String, urls: Vec<String>) -> String {
    if piece.is_empty() || !text.contains(&piece) {
        return String::new();
    }
    // the page of song 12 is not the one of song 123
    let there = |url: &str| text.match_indices(url).any(|(at, _)| !text[at + url.len()..].starts_with(|c: char| c.is_ascii_alphanumeric()));
    let new: String = urls.iter().filter(|url| !there(url)).map(|url| format!("{url}\n")).collect();
    if new.is_empty() || text.ends_with('\n') { new } else { format!("\n{new}") }
}

/// `title - artist`, the content of a NIP-38 music status; empty without a title.
pub(crate) fn status_text(song: &NowPlayingSong) -> String {
    let (title, artist) = (plain(&song.title), plain(&song.artist));
    if title.is_empty() || artist.is_empty() {
        return title;
    }
    format!("{title} - {artist}")
}

/// `field` (such as `{album}`) as a button adds it to the format after `before`:
/// apart from a hashtag, which would otherwise take the value in. `#{artist}` stays possible.
#[uniffi::export]
pub fn now_playing_field(field: String, before: String) -> String {
    let word = before.rsplit(char::is_whitespace).next().unwrap_or_default();
    if word.len() > 1 && word.starts_with('#') {
        format!(" {field}")
    } else {
        field
    }
}

/// Song data as harmless text on one line: no control or direction characters, and
/// full-width look-alikes where `#`, `nostr:` or `scheme://` would mean something.
fn plain(s: &str) -> String {
    let spaced: String = s
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !c.is_control() && !matches!(c, '\u{200b}' | '\u{2060}' | '\u{feff}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .collect();
    let mut one_line = spaced.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    if let Some((end, _)) = one_line.grapheme_indices(true).nth(MAX_FIELD) {
        one_line.truncate(end);
        one_line.push('…');
    }
    let mut out = String::with_capacity(one_line.len());
    for (i, c) in one_line.char_indices() {
        let refers = || one_line[i + 1..].starts_with("//") || out.to_ascii_lowercase().ends_with("nostr");
        out.push(match c {
            '#' => '＃',
            ':' if refers() => '：',
            c => c,
        });
    }
    out
}

/// A field of the format with the brackets right around it.
struct Field<'a> {
    open: &'a str,
    value: &'a str,
    close: &'a str,
}

/// One line of the format; none when it was only about fields without a value.
fn line(format: &str, song: &NowPlayingSong) -> Option<String> {
    // texts[i] is before fields[i], the last one after all fields
    let (mut texts, mut fields) = (vec![], vec![]);
    let mut rest = format;
    let mut from = 0;
    while let Some(at) = rest[from..].find('{').map(|i| from + i) {
        let known = [("{title}", &song.title), ("{artist}", &song.artist), ("{album}", &song.album)];
        let Some((name, value)) = known.into_iter().find(|(name, _)| rest[at..].starts_with(name)) else {
            from = at + 1;
            continue;
        };
        let (mut before, mut after) = (&rest[..at], &rest[at + name.len()..]);
        let (open_end, close_start) = (before.len(), after);
        while let (Some(o), Some(c)) = (before.chars().last(), after.chars().next()) {
            if !BRACKETS.contains(&(o, c)) {
                break;
            }
            before = &before[..before.len() - o.len_utf8()];
            after = &after[c.len_utf8()..];
        }
        texts.push(before);
        fields.push(Field { open: &rest[before.len()..open_end], value, close: &close_start[..close_start.len() - after.len()] });
        rest = after;
        from = 0;
    }
    texts.push(rest);
    if fields.is_empty() {
        return Some(format.to_string());
    }
    let any = fields.iter().any(|f| !f.value.is_empty());
    let mut out = String::new();
    let mut shown = false;
    for (i, (text, f)) in texts.iter().zip(&fields).enumerate() {
        // what is before the first field stays; between two, it separates two values
        if any && (i == 0 || (shown && !f.value.is_empty())) {
            out.push_str(text);
        } else {
            push_hashtags(&mut out, text);
        }
        if !f.value.is_empty() {
            for part in [f.open, f.value, f.close] {
                out.push_str(part);
            }
            shown = true;
        }
    }
    let last = texts[fields.len()];
    if any {
        // the text before a missing field may have left its space
        out.push_str(if out.ends_with(' ') { last.trim_start() } else { last });
    } else {
        push_hashtags(&mut out, last);
    }
    let out = out.trim();
    (!out.is_empty()).then(|| out.to_string())
}

/// Only the hashtags of a text that is left out.
fn push_hashtags(out: &mut String, text: &str) {
    for tag in text.split_whitespace().filter(|w| w.len() > 1 && w.starts_with('#')) {
        if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
        out.push_str(tag);
        out.push(' ');
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{parse, Segment};

    const JA: &str = "♪ {title} / {artist} #なうぷれ";

    fn text(format: &str, title: &str, artist: &str, album: &str) -> String {
        now_playing_text(format.into(), NowPlayingSong { title: title.into(), artist: artist.into(), album: album.into() })
    }

    #[test]
    fn the_first_format() {
        assert_eq!(text(JA, "夜に駆ける", "YOASOBI", "THE BOOK"), "♪ 夜に駆ける / YOASOBI #なうぷれ");
    }

    #[test]
    fn a_missing_field_takes_its_separator_along() {
        for (format, title, artist, album, want) in [
            (JA, "T", "", "", "♪ T #なうぷれ"),
            (JA, "", "A", "", "♪ A #なうぷれ"),
            (JA, "", "", "", "#なうぷれ"),
            (JA, " \n", "A", "", "♪ A #なうぷれ"),
            ("{title} / {artist} / {album}", "T", "", "B", "T / B"),
            ("{title} / {artist} / {album}", "", "", "B", "B"),
            ("{title} / {artist} / {album}", "T", "", "", "T"),
            ("{title} by {artist} ({album}) #np", "T", "A", "B", "T by A (B) #np"),
            ("{title} by {artist} ({album}) #np", "T", "A", "", "T by A #np"),
            ("{title} by {artist} ({album}) #np", "T", "", "B", "T (B) #np"),
            ("{artist}「{title}」", "", "A", "", "A"),
            ("{artist}『「{title}」』", "T", "", "", "『「T」』"),
            ("#np {title} - {artist}", "", "A", "", "#np A"),
            ("{title} #np {artist}", "T", "", "", "T #np"),
            ("{title} #np {artist}", "", "A", "", "#np A"),
            ("♪ {title}\nby {artist}\n\n#np", "T", "", "", "♪ T\n\n#np"),
        ] {
            assert_eq!(text(format, title, artist, album), want, "{format:?} {title:?} {artist:?} {album:?}");
        }
    }

    #[test]
    fn the_rest_of_the_format_stays_as_written() {
        assert_eq!(text("{foo} {title}{", "T", "", ""), "{foo} T{");
        assert_eq!(text("music!", "T", "", ""), "music!");
        assert_eq!(text("{title}  /  {artist}", "{artist}", "A", ""), "{artist}  /  A");
        assert_eq!(text("", "T", "A", ""), "");
    }

    #[test]
    fn a_long_title_is_cut_between_characters() {
        let family = "👨‍👩‍👧‍👦";
        assert_eq!(text("{title}", &family.repeat(200), "", ""), family.repeat(200));
        assert_eq!(text("{title}", &family.repeat(201), "", ""), family.repeat(200) + "…");
    }

    #[test]
    fn emoji_and_other_scripts_stay() {
        for t in ["👍🏽🇯🇵1️⃣❤️", "می‌خواهم", "か\u{3099}", "Re:Re: 12:34", "will.i.am"] {
            let want = t.to_string();
            assert_eq!(text("{title}", t, "", ""), want);
        }
    }

    #[test]
    fn line_breaks_and_control_characters_go() {
        assert_eq!(text(JA, "a\r\nb\u{2028}c\td\0", "\u{202e}x\u{2066}y\u{7}", ""), "♪ a b c d / xy #なうぷれ");
    }

    #[test]
    fn song_data_never_becomes_a_tag_a_mention_or_a_link() {
        let npub = "npub180cvv07tjdrrgpa0j7j7tmnyl2yr6yr7l8j4s3evf6u64th6gkwsyjh6w6";
        for bad in [
            "#tag",
            "a #tag b",
            "\n#tag",
            &format!("nostr:{npub}"),
            &format!("NOSTR:{npub}"),
            &format!("nos\u{200b}tr\0:{npub}"),
            "https://x.example/a.jpg",
            "see http://x.example/",
            "ws://x.example",
        ] {
            let t = text(JA, bad, bad, "");
            let segments = parse(&t, &[]);
            assert_eq!(segments.len(), 2, "{t}");
            assert!(matches!(segments[0], Segment::Text { .. }), "{t}");
            assert_eq!(segments[1], Segment::Hashtag { tag: "なうぷれ".into() }, "{t}");
            assert!(!t.contains("://") && !t.to_lowercase().contains("nostr:"), "{t}");
        }
        assert_eq!(text("{title}", "C# / #1", "", ""), "C＃ / ＃1");
    }

    #[test]
    fn a_field_added_to_the_format_stays_out_of_a_hashtag() {
        for (before, want) in [("", "{album}"), ("♪ (", "{album}"), ("{title} #", "{album}"), ("{title} #np", " {album}"), ("#np ", "{album}")] {
            assert_eq!(now_playing_field("{album}".into(), before.into()), want, "{before:?}");
        }
    }

    #[test]
    fn put_between_what_is_written() {
        let put = |before: &str, after: &str| format!("{before}{}{after}", now_playing_insertion("♪ T #np".into(), before.into(), after.into()));
        assert_eq!(put("", ""), "♪ T #np ");
        assert_eq!(put("いま", "すき"), "いま ♪ T #np すき");
        assert_eq!(put("a ", " b"), "a ♪ T #np b");
        assert_eq!(put("a\n", "\nb"), "a\n♪ T #np\nb");
    }

    #[test]
    fn the_addresses_go_to_the_end_once() {
        let (page, cover) = ("https://x.example/a?i=12", "https://x.example/a.jpg");
        let add = |text: &str, urls: &[&str]| now_playing_links_end(text.into(), "♪ T #np".into(), urls.iter().map(|u| u.to_string()).collect());
        assert_eq!(add("いま ♪ T #np すき", &[cover]), format!("\n{cover}\n"));
        assert_eq!(add("♪ T #np \n", &[page]), format!("{page}\n"));
        let text = format!("♪ T #np {}", add("♪ T #np ", &[page, cover]));
        assert_eq!(text, format!("♪ T #np \n{page}\n{cover}\n"));
        assert_eq!(parse(&text, &[])[3..6], [Segment::Link { url: page.into() }, Segment::Text { text: "\n".into() }, Segment::Image { url: cover.into() }]);
        for gone in [&text, "", "\n", "another post", "♪ U #np "] {
            assert_eq!(add(gone, &[page, cover]), "", "{gone:?}");
        }
        assert_eq!(add(&format!("♪ T #np\n{page}"), &[page, cover]), format!("\n{cover}\n"), "only the one not there");
        assert_eq!(add(&format!("♪ T #np\n{page}3\n"), &[page]), format!("{page}\n"), "the page of another song");
        assert_eq!(add("♪ T #np", &[]), "");
        assert_eq!(now_playing_links_end("a".into(), String::new(), vec![page.into()]), "");
    }
}
