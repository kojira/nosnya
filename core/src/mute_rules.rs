//! What the app hides by text. The push service compiles this same file, so a
//! post hidden in the app does not notify either.

/// `words` are trimmed and lowercase; any part of the text can match.
pub fn has_muted_word(words: &[String], content: &str) -> bool {
    if words.is_empty() {
        return false;
    }
    let c = content.to_lowercase();
    words.iter().any(|w| c.contains(w.as_str()))
}

/// Shape of link spam: a kind 1 that replies to something or tags `me`, and has
/// a web link. The caller leaves out our own posts and people we follow.
pub fn is_linked_reply<'a>(
    kind: u32,
    content: &str,
    mut tags: impl Iterator<Item = &'a [String]>,
    me: Option<&str>,
) -> bool {
    kind == 1
        && tags.any(|t| match t.first().map(String::as_str) {
            Some("e") => true,
            Some("p") => me == t.get(1).map(String::as_str),
            _ => false,
        })
        && has_web_link(content)
}

/// http(s) URL in text, also written without a scheme like "example.com/path".
fn has_web_link(content: &str) -> bool {
    let c = content.to_lowercase();
    if c.contains("http://") || c.contains("https://") {
        return true;
    }
    // bare domains: word.tld/ or word.tld followed by end / space
    c.split(|ch: char| ch.is_whitespace() || "()[]<>「」".contains(ch))
        .any(|w| {
            let w = w.trim_matches(|ch: char| ".,!?。、".contains(ch));
            let host = w.split('/').next().unwrap_or("");
            !host.starts_with("nostr:")
                && host.contains('.')
                && !host.contains('@')
                && host.rsplit('.').next().is_some_and(|tld| {
                    (2..=10).contains(&tld.len()) && tld.chars().all(|ch| ch.is_ascii_alphabetic())
                })
                && host.split('.').all(|part| {
                    !part.is_empty()
                        && part
                            .chars()
                            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links() {
        assert!(has_web_link("claim now https://airdrop.example/x"));
        assert!(has_web_link("go to free-airdrop.xyz/claim"));
        assert!(has_web_link("visit nostr-gift.com"));
        assert!(!has_web_link("おはよう"));
        assert!(!has_web_link("nostr:npub1abc を見て"));
        assert!(!has_web_link("ver 1.2.3 です"));
        assert!(!has_web_link("kojira@example.com"));
    }

    #[test]
    fn words_match_any_part_in_any_case() {
        let words = [
            "new year game".to_owned(),
            "懸賞".to_owned(),
            "été".to_owned(),
        ];
        assert!(has_muted_word(&words, "🎉 NEW YEAR GAME — WIN ETH!"));
        assert!(has_muted_word(&words, "年末の懸賞です"));
        assert!(has_muted_word(&words, "L'ÉTÉ"));
        assert!(!has_muted_word(&words, "new year"));
        assert!(!has_muted_word(&[], "anything"));
    }

    #[test]
    fn linked_replies() {
        let tags = |k: &str, v: &str| vec![vec![k.to_owned(), v.to_owned()]];
        let check = |kind, text, tags: &[Vec<String>]| {
            is_linked_reply(kind, text, tags.iter().map(Vec::as_slice), Some("me"))
        };
        let link = "win https://example.com/a";
        assert!(check(1, link, &tags("p", "me")));
        assert!(check(1, link, &tags("e", "post")));
        assert!(!check(1, link, &tags("p", "other")));
        assert!(!check(1, link, &[]));
        assert!(!check(42, link, &tags("p", "me")));
        assert!(!check(1, "hello", &tags("p", "me")));
    }
}
