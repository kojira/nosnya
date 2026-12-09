//! Yo reactions (nostr-yo convention, https://github.com/kojira/nostr-yo/blob/main/SPEC.md).
//! A Yo is a NIP-25 kind 7 reaction `:yo:` (NIP-30 emoji) to the recipient's
//! newest kind 0. Not an adopted NIP; we follow the spec rules 1-6 exactly.

use nostr::prelude::*;

pub const YO_CONTENT: &str = ":yo:";
pub const YO_SHORTCODE: &str = "yo";
pub const YO_EMOJI_URL: &str = "https://kojira.github.io/nostr-yo/yo.png";
pub const MAX_FUTURE_SKEW: u64 = 10 * 60;

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// Any https URL without credentials, at most 2048 chars (never fetched).
pub fn acceptable_emoji_url(u: &str) -> bool {
    if u.len() > 2048 {
        return false;
    }
    match url::Url::parse(u) {
        Ok(x) => x.scheme() == "https" && x.host_str().is_some_and(|h| !h.is_empty()) && x.username().is_empty() && x.password().is_none(),
        Err(_) => false,
    }
}

/// Tags of a Yo to `recipient` reacting to their kind 0 `profile_id`.
pub fn build_tags(profile_id: &str, recipient: &str, relay_hint: &str) -> Vec<Vec<String>> {
    vec![
        vec!["e".into(), profile_id.into(), relay_hint.into(), recipient.into()],
        vec!["p".into(), recipient.into(), relay_hint.into()],
        vec!["k".into(), "0".into()],
        vec!["emoji".into(), YO_SHORTCODE.into(), YO_EMOJI_URL.into()],
        vec!["t".into(), "yo".into()],
    ]
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YoShape {
    pub author: String,
    pub recipient: String,
    pub target_id: String,
    pub emoji_url: String,
    pub has_tag: bool,
}

fn named<'a>(tags: &'a [Vec<String>], name: &str) -> Vec<&'a Vec<String>> {
    tags.iter().filter(|t| t.first().map(String::as_str) == Some(name)).collect()
}

/// SPEC rules 1-6 (who is looking does not matter here). `verified` must
/// already be true (id and signature checked) for rule 1.
pub fn parse_shape(kind: u16, content: &str, created_at: u64, author: &str, tags: &[Vec<String>], now: u64, verified: bool) -> Option<YoShape> {
    // 1
    if !verified || kind != 7 || content != YO_CONTENT {
        return None;
    }
    // 6
    if created_at > now + MAX_FUTURE_SKEW {
        return None;
    }
    // 2
    let em = named(tags, "emoji");
    if em.len() != 1 || em[0].get(1).map(String::as_str) != Some(YO_SHORTCODE) {
        return None;
    }
    let emoji_url = em[0].get(2)?.clone();
    if !acceptable_emoji_url(&emoji_url) {
        return None;
    }
    // 3
    let ps = named(tags, "p");
    if ps.len() != 1 {
        return None;
    }
    let recipient = ps[0].get(1)?.clone();
    if !is_hex64(&recipient) {
        return None;
    }
    // 5
    let ks = named(tags, "k");
    if ks.len() != 1 || ks[0].get(1).map(String::as_str) != Some("0") || !named(tags, "a").is_empty() {
        return None;
    }
    // 4
    let es = named(tags, "e");
    if es.len() != 1 {
        return None;
    }
    let target_id = es[0].get(1)?.clone();
    if !is_hex64(&target_id) {
        return None;
    }
    if let Some(h) = es[0].get(3) {
        if !h.is_empty() && *h != recipient {
            return None;
        }
    }
    let has_tag = named(tags, "t").iter().any(|t| t.get(1).is_some_and(|v| v.eq_ignore_ascii_case("yo")));
    Some(YoShape { author: author.into(), recipient, target_id, emoji_url, has_tag })
}

/// A full event: verifies id + signature, then the shape.
pub fn parse_event(ev: &Event, now: u64) -> Option<YoShape> {
    let tags: Vec<Vec<String>> = ev.tags.iter().map(|t| t.as_slice().to_vec()).collect();
    parse_shape(ev.kind.as_u16(), &ev.content, ev.created_at.as_secs(), &ev.pubkey.to_hex(), &tags, now, ev.verify().is_ok())
}

#[cfg(test)]
mod tests {
    //! Port of nostr-yo test/yo.test.ts "parseIncomingYo: recognition rule".
    use super::*;

    const NOW: u64 = 1_700_000_000;
    const RELAY: &str = "wss://relay.example.com";

    struct Fx {
        a: Keys,
        b: Keys,
        prof_b: String,
    }

    fn fx() -> Fx {
        let a = Keys::generate();
        let b = Keys::generate();
        let prof = EventBuilder::new(Kind::Metadata, "{}").finalize(&b).unwrap();
        Fx { a, b, prof_b: prof.id.to_hex() }
    }

    fn t(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn sign(keys: &Keys, kind: u16, content: &str, tags: &[Vec<String>], at: u64) -> Event {
        EventBuilder::new(Kind::from(kind), content)
            .tags(tags.iter().map(|x| Tag::parse(x.iter().map(String::as_str)).unwrap()))
            .custom_created_at(Timestamp::from(at))
            .finalize(keys)
            .unwrap()
    }

    #[test]
    fn recognition_rules() {
        let f = fx();
        let pkb = f.b.public_key().to_hex();
        let pka = f.a.public_key().to_hex();
        let req = build_tags(&f.prof_b, &pkb, RELAY);
        let (e, p, k, em, tt) = (req[0].clone(), req[1].clone(), req[2].clone(), req[3].clone(), req[4].clone());
        let check = |tags: &[Vec<String>], content: &str, kind: u16| -> Option<YoShape> {
            let ev = sign(&f.a, kind, content, tags, NOW);
            parse_event(&ev, NOW).filter(|y| y.recipient == pkb)
        };
        let yes = |tags: &[Vec<String>], why: &str| check(tags, ":yo:", 7).unwrap_or_else(|| panic!("{why}"));
        let no = |tags: &[Vec<String>], why: &str| assert!(check(tags, ":yo:", 7).is_none(), "{why}");

        let good = yes(&req, "built Yo");
        assert_eq!(good.target_id, f.prof_b);
        assert!(good.has_tag);
        assert_eq!(good.emoji_url, YO_EMOJI_URL);
        // compatibility
        assert!(!yes(&[e.clone(), p.clone(), k.clone(), em.clone()], "no t tag").has_tag);
        assert_eq!(yes(&[e.clone(), p.clone(), k.clone(), t(&["emoji", "yo", "https://cdn.example.org/emoji/yo.webp"]), tt.clone()], "other impl").emoji_url, "https://cdn.example.org/emoji/yo.webp");
        yes(&[t(&["e", &f.prof_b]), t(&["p", &pkb]), k.clone(), em.clone()], "minimal hints");
        yes(&[e.clone(), p.clone(), k.clone(), em.clone(), t(&["t", "YO"])], "t case-insensitive");
        yes(&[e.clone(), p.clone(), k.clone(), em.clone(), tt.clone(), t(&["t", "nostr"]), t(&["client", "x"])], "extra tags");
        // t=yo alone is never enough
        no(&[e.clone(), p.clone(), k.clone(), tt.clone()], "no emoji");
        assert!(check(&req, "+", 7).is_none(), "plain like");
        assert!(check(&req, "yo", 7).is_none(), "text content");
        assert!(check(&req, ":yo:", 1).is_none(), "kind 1");
        assert!(check(&[e.clone(), p.clone(), k.clone(), t(&["emoji", "wave", "https://x.example/w.png"]), tt.clone()], ":wave:", 7).is_none(), "other shortcode");
        no(&[p.clone(), k.clone(), em.clone(), tt.clone()], "no e");
        no(&[e.clone(), k.clone(), em.clone(), tt.clone()], "no p");
        no(&[e.clone(), p.clone(), em.clone(), tt.clone()], "no k");
        no(&[e.clone(), p.clone(), t(&["k", "1"]), em.clone(), tt.clone()], "reaction to a note");
        // emoji URL rules
        for (u, why) in [
            ("http://x.example/yo.png", "http"),
            ("javascript:alert(1)", "javascript"),
            ("data:image/png;base64,AAAA", "data"),
            ("https://u:p@x.example/yo.png", "credentials"),
        ] {
            no(&[e.clone(), p.clone(), k.clone(), t(&["emoji", "yo", u]), tt.clone()], why);
        }
        no(&[e.clone(), p.clone(), k.clone(), t(&["emoji", "yo", &format!("https://x.example/{}", "a".repeat(2100))]), tt.clone()], "too long");
        no(&[e.clone(), p.clone(), k.clone(), t(&["emoji", "yo"]), tt.clone()], "emoji without url");
        no(&[e.clone(), p.clone(), k.clone(), t(&["emoji", "yo2", YO_EMOJI_URL]), tt.clone()], "yo2");
        no(&[e.clone(), p.clone(), k.clone(), em.clone(), em.clone(), tt.clone()], "two emoji");
        // structure
        assert!(check(&req, ":yo:", 7).filter(|y| y.recipient == pka).is_none(), "not to me");
        assert!(check(&req, ":yo: hi", 7).is_none(), "extra content");
        no(&[t(&["e", &"f".repeat(64)]), e.clone(), p.clone(), k.clone(), em.clone(), tt.clone()], "two e");
        no(&[t(&["e", "nothex", RELAY, &pkb]), p.clone(), k.clone(), em.clone(), tt.clone()], "e not hex");
        no(&[t(&["e", &f.prof_b, RELAY, &pka]), p.clone(), k.clone(), em.clone(), tt.clone()], "e hint not me");
        no(&[e.clone(), p.clone(), t(&["p", &pka]), k.clone(), em.clone(), tt.clone()], "two p");
        no(&[e.clone(), p.clone(), k.clone(), em.clone(), tt.clone(), t(&["a", &format!("0:{pkb}:")])], "a tag");
        let future = sign(&f.a, 7, ":yo:", &req, NOW + 3600);
        assert!(parse_event(&future, NOW).is_none(), "future");
        // bad signature
        let mut j: serde_json::Value = serde_json::from_str(&sign(&f.a, 7, ":yo:", &req, NOW).as_json()).unwrap();
        j["sig"] = "f".repeat(128).into();
        assert!(Event::from_json(j.to_string()).ok().and_then(|ev| parse_event(&ev, NOW)).is_none(), "bad sig");
        // legacy kind 7117
        assert!(check(&[t(&["p", &pkb])], "Yo!", 7117).is_none(), "legacy");
    }
}
