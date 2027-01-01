//! The cover of the song being listened to, when the device itself cannot give it:
//! from Apple by the song's number in its store (never by name: that could be
//! another song's cover), or from the address a music app on Android names.

use std::time::{Duration, Instant};

use unicode_normalization::UnicodeNormalization;

use crate::now_playing::NowPlayingSong;

const LOOKUP: &str = "https://itunes.apple.com/lookup";
/// for everything together: the picture is added to a post being written
const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_ANSWER: u64 = 256 * 1024;
const MAX_IMAGE: u64 = 5 * 1024 * 1024;

/// The cover (600 px) of the song with this number in Apple's store; `country` is the
/// region of the device. None when Apple does not know it or it is another song. Blocks.
#[uniffi::export]
pub fn now_playing_store_cover(store_id: String, country: String, song: NowPlayingSong) -> Option<Vec<u8>> {
    let end = Instant::now() + TIMEOUT;
    store_cover(&store_id, &country, &song, |url, max| fetch(url, max, end))
}

/// The picture at an https address on the public internet. Blocks.
#[uniffi::export]
pub fn now_playing_cover_at(url: String) -> Option<Vec<u8>> {
    let at = url::Url::parse(&url).ok().filter(|u| u.scheme() == "https" && u.username().is_empty() && u.password().is_none())?;
    fetch(at.as_str(), MAX_IMAGE, Instant::now() + TIMEOUT)
}

fn store_cover(id: &str, country: &str, song: &NowPlayingSong, get: impl Fn(&str, u64) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    // "0" or empty: not from the store
    let number = id.parse::<u64>().ok().filter(|n| *n > 0)?;
    let country = country.to_ascii_lowercase();
    let mut countries = vec![];
    for c in [country.as_str(), "jp", "us"] {
        if c.len() == 2 && c.bytes().all(|b| b.is_ascii_lowercase()) && !countries.contains(&c) {
            countries.push(c);
        }
    }
    let picture = countries.iter().find_map(|c| picture_in(&get(&format!("{LOOKUP}?id={number}&country={c}"), MAX_ANSWER)?, number, song))?;
    get(&picture, MAX_IMAGE)
}

/// The address of the cover in an answer about the song `number`.
fn picture_in(answer: &[u8], number: u64, song: &NowPlayingSong) -> Option<String> {
    let v: serde_json::Value = serde_json::from_slice(answer).ok()?;
    let found = v["results"].as_array()?.iter().find(|r| r["kind"] == "song" && r["trackId"].as_u64() == Some(number))?;
    // names differ by country ("ジャック・ジョンソン"): one of title and album is enough next to the number
    let same = |field: &str, ours: &str| found[field].as_str().is_some_and(|theirs| !letters(ours).is_empty() && letters(theirs) == letters(ours));
    if !same("trackName", &song.title) && !same("collectionName", &song.album) {
        return None;
    }
    let small = url::Url::parse(found["artworkUrl100"].as_str()?).ok()?;
    let apple = small.host_str().is_some_and(|h| h == "mzstatic.com" || h.ends_with(".mzstatic.com"));
    if small.scheme() != "https" || !apple || small.port().is_some() || !small.username().is_empty() {
        return None;
    }
    Some(small.as_str().replace("/100x100bb.", "/600x600bb."))
}

/// A name without what is written differently here and there: case, width, spaces, signs.
fn letters(name: &str) -> String {
    name.nfkc().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// https only, no redirects, no cookies, no addresses of the local network (see the agent).
fn fetch(url: &str, max: u64, end: Instant) -> Option<Vec<u8>> {
    let left = end.checked_duration_since(Instant::now()).filter(|l| !l.is_zero())?;
    let mut resp = crate::tls::cover_agent(crate::nip05::PublicResolver::default()).get(url).config().timeout_global(Some(left)).build().call().ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.body_mut().with_config().limit(max).read_to_vec().ok().filter(|b| !b.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const PICTURE: &str = "https://is1-ssl.mzstatic.com/image/thumb/Music115/v4/a.rgb.jpg/100x100bb.jpg";

    fn song(title: &str, album: &str) -> NowPlayingSong {
        NowPlayingSong { title: title.into(), artist: "Jack Johnson".into(), album: album.into() }
    }

    fn answer(id: u64, title: &str, picture: &str) -> Vec<u8> {
        serde_json::json!({"resultCount": 1, "results": [{
            "wrapperType": "track", "kind": "song", "trackId": id, "trackName": title, "artistName": "ジャック・ジョンソン",
            "collectionName": "In Between Dreams", "artworkUrl100": picture,
        }]})
        .to_string()
        .into_bytes()
    }

    #[test]
    fn the_countries_are_asked_in_turn_until_one_has_the_song() {
        let asked = RefCell::new(vec![]);
        let get = |url: &str, _| {
            asked.borrow_mut().push(url.to_string());
            match url {
                u if u.contains("mzstatic") => Some(b"jpeg".to_vec()),
                u if u.ends_with("country=us") => Some(answer(7, "Better Together", PICTURE)),
                _ => Some(br#"{"resultCount":0,"results":[]}"#.to_vec()),
            }
        };
        assert_eq!(store_cover("7", "DE", &song("Better Together", ""), get).unwrap(), b"jpeg");
        assert_eq!(
            *asked.borrow(),
            [
                "https://itunes.apple.com/lookup?id=7&country=de",
                "https://itunes.apple.com/lookup?id=7&country=jp",
                "https://itunes.apple.com/lookup?id=7&country=us",
                "https://is1-ssl.mzstatic.com/image/thumb/Music115/v4/a.rgb.jpg/600x600bb.jpg",
            ]
        );
        asked.borrow_mut().clear();
        assert!(store_cover("7", "JP", &song("Another", ""), get).is_none());
        assert_eq!(asked.borrow().len(), 2, "each country once, and no picture");
        asked.borrow_mut().clear();
        assert!(store_cover("7", "x&y", &song("Another", ""), get).is_none());
        assert_eq!(asked.borrow().len(), 2);
    }

    #[test]
    fn a_song_without_a_store_number_asks_nobody() {
        for id in ["", "0", "-1", "i.abc", "7&country=us"] {
            assert!(store_cover(id, "jp", &song("T", ""), |_, _| panic!("asked for {id}")).is_none());
        }
    }

    #[test]
    fn the_answer_must_be_about_the_song() {
        let found = |a: &[u8], s: &NowPlayingSong| picture_in(a, 7, s).is_some();
        let a = answer(7, "Better Together", PICTURE);
        assert!(found(&a, &song("ＢＥＴＴＥＲ together!", "")));
        assert!(found(&a, &song("ベター・トゥゲザー", "In between dreams")), "the album is the same");
        assert!(!found(&a, &song("Banana Pancakes", "Another")));
        assert!(!found(&a, &song("♪", "")));
        assert!(!found(&answer(8, "Better Together", PICTURE), &song("Better Together", "")));
        assert!(!found(&answer(7, "♪", PICTURE), &song("♫", "")));
        assert!(!found(b"<html>", &song("Better Together", "")));
    }

    #[test]
    fn only_pictures_of_apple() {
        for bad in ["http://is1-ssl.mzstatic.com/a/100x100bb.jpg", "https://mzstatic.com.evil.example/a.jpg", "https://evilmzstatic.com/a.jpg", "https://a@is1.mzstatic.com/a.jpg", "https://is1.mzstatic.com:8443/a.jpg", ""] {
            assert!(picture_in(&answer(7, "T", bad), 7, &song("T", "")).is_none(), "{bad}");
        }
    }

    #[test]
    fn addresses_must_be_https_and_public() {
        for bad in ["http://example.com/a.jpg", "file:///etc/hosts", "https://user:pw@example.com/a.jpg", "https://127.0.0.1/a.jpg", "https://localhost/a.jpg", "a"] {
            assert!(now_playing_cover_at(bad.into()).is_none(), "{bad}");
        }
    }
}
