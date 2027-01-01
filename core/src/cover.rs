//! The cover of the song being listened to, when the device itself cannot give it:
//! from Apple by the song's number in its store (never by name: that could be
//! another song's cover), or from the address a music app on Android names.
//! Also the addresses of cover and page that go out with a music status.

use std::time::{Duration, Instant};

use unicode_normalization::UnicodeNormalization;

use crate::now_playing::NowPlayingSong;

const LOOKUP: &str = "https://itunes.apple.com/lookup";
/// for everything together: the picture is added to a post being written
const TIMEOUT: Duration = Duration::from_secs(15);
/// for the addresses in a music status: the song is sent without them rather than late
const LINKS_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_ANSWER: u64 = 256 * 1024;
const MAX_IMAGE: u64 = 5 * 1024 * 1024;
const MAX_URL: usize = 2048;

/// What the device knows about where the cover of a song is.
#[derive(uniffi::Enum, Clone, Debug, PartialEq)]
pub enum SongSource {
    /// the song's number in Apple's store, and the region of the device
    Store { id: String, country: String },
    /// the addresses of the cover that a music app names
    Pictures { urls: Vec<String> },
}

/// Addresses for everyone: the page of a song and its cover.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SongLinks {
    pub page: Option<String>,
    pub picture: Option<String>,
}

/// The links of a song; None when Apple did not answer in time. Blocks for the store.
pub(crate) fn song_links(source: &SongSource, song: &NowPlayingSong) -> Option<SongLinks> {
    match source {
        SongSource::Store { id, country } => {
            let end = Instant::now() + LINKS_TIMEOUT;
            store_links(id, country, song, |url, max| fetch(url, max, end))
        }
        SongSource::Pictures { urls } => Some(SongLinks { page: None, picture: urls.iter().find_map(|u| shareable(u)) }),
    }
}

/// An https address on the internet, as it may come from anyone: no user name or
/// password, and no address of this device or the local network.
pub(crate) fn web_url(s: &str) -> Option<String> {
    let u = url::Url::parse(s).ok().filter(|u| s.len() <= MAX_URL && u.scheme() == "https" && u.username().is_empty() && u.password().is_none())?;
    let public = match u.host()? {
        url::Host::Ipv4(ip) => crate::relay::public_ip(ip.into()),
        url::Host::Ipv6(ip) => crate::relay::public_ip(ip.into()),
        url::Host::Domain(name) => {
            let name = name.trim_end_matches('.');
            name.contains('.') && ![".localhost", ".local", ".lan", ".internal", ".home.arpa"].iter().any(|end| name.ends_with(end))
        }
    };
    public.then(|| u.to_string())
}

/// The address of a cover that may be published. One with a query may hold the key to
/// somebody's own music server.
fn shareable(s: &str) -> Option<String> {
    let clean = web_url(s)?;
    (!clean.contains(['?', '#'])).then_some(clean)
}

/// The address of a larger picture (600 px) of a cover someone else's music status names.
/// Only Apple's are known to have one; any other address comes back as it is.
#[uniffi::export]
pub fn song_cover_large(url: String) -> String {
    larger(&url).unwrap_or(url)
}

fn larger(small: &str) -> Option<String> {
    let u = url::Url::parse(small).ok()?;
    let plain = u.scheme() == "https" && u.port().is_none() && u.username().is_empty() && u.password().is_none() && u.query().is_none() && u.fragment().is_none();
    if !plain || !u.host_str()?.ends_with(".mzstatic.com") {
        return None;
    }
    let (folder, file) = u.as_str().rsplit_once('/')?;
    Some(format!("{folder}/600x600bb.{}", file.strip_prefix("200x200bb.")?))
}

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
    let picture = lookups(id, country).iter().find_map(|(number, url)| picture_in(&song_in(&get(url, MAX_ANSWER)?, *number, song)?, 600))?;
    get(&picture, MAX_IMAGE)
}

/// None when a country did not answer and no other one has the song.
fn store_links(id: &str, country: &str, song: &NowPlayingSong, get: impl Fn(&str, u64) -> Option<Vec<u8>>) -> Option<SongLinks> {
    let mut answered = true;
    for (number, url) in lookups(id, country) {
        let Some(answer) = get(&url, MAX_ANSWER) else {
            answered = false;
            continue;
        };
        if let Some(found) = song_in(&answer, number, song) {
            return Some(SongLinks { page: page_in(&found), picture: picture_in(&found, 200) });
        }
    }
    answered.then(SongLinks::default)
}

/// The song's number and the addresses to ask about it, by country.
fn lookups(id: &str, country: &str) -> Vec<(u64, String)> {
    // "0" or empty: not from the store
    let Some(number) = id.parse::<u64>().ok().filter(|n| *n > 0) else { return vec![] };
    let country = country.to_ascii_lowercase();
    let mut countries = vec![];
    for c in [country.as_str(), "jp", "us"] {
        if c.len() == 2 && c.bytes().all(|b| b.is_ascii_lowercase()) && !countries.contains(&c) {
            countries.push(c);
        }
    }
    countries.iter().map(|c| (number, format!("{LOOKUP}?id={number}&country={c}"))).collect()
}

/// What an answer says about the song `number`.
fn song_in(answer: &[u8], number: u64, song: &NowPlayingSong) -> Option<serde_json::Value> {
    let v: serde_json::Value = serde_json::from_slice(answer).ok()?;
    let found = v["results"].as_array()?.iter().find(|r| r["kind"] == "song" && r["trackId"].as_u64() == Some(number))?;
    // names differ by country ("ジャック・ジョンソン"): one of title and album is enough next to the number
    let same = |field: &str, ours: &str| found[field].as_str().is_some_and(|theirs| !letters(ours).is_empty() && letters(theirs) == letters(ours));
    (same("trackName", &song.title) || same("collectionName", &song.album)).then(|| found.clone())
}

/// The address of the cover, `px` wide.
fn picture_in(found: &serde_json::Value, px: u32) -> Option<String> {
    let small = apple_url(&found["artworkUrl100"], |h| h == "mzstatic.com" || h.ends_with(".mzstatic.com"))?;
    Some(small.replace("/100x100bb.", &format!("/{px}x{px}bb.")))
}

fn page_in(found: &serde_json::Value) -> Option<String> {
    apple_url(&found["trackViewUrl"], |h| h == "music.apple.com")
}

fn apple_url(field: &serde_json::Value, host: impl Fn(&str) -> bool) -> Option<String> {
    let u = url::Url::parse(field.as_str()?).ok()?;
    let plain = u.scheme() == "https" && u.port().is_none() && u.username().is_empty() && u.password().is_none();
    (plain && u.host_str().is_some_and(host)).then(|| u.to_string())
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

    const PAGE: &str = "https://music.apple.com/us/album/better-together/1?i=7&uo=4";

    fn song(title: &str, album: &str) -> NowPlayingSong {
        NowPlayingSong { title: title.into(), artist: "Jack Johnson".into(), album: album.into() }
    }

    fn answer(id: u64, title: &str, picture: &str) -> Vec<u8> {
        serde_json::json!({"resultCount": 1, "results": [{
            "wrapperType": "track", "kind": "song", "trackId": id, "trackName": title, "artistName": "ジャック・ジョンソン",
            "collectionName": "In Between Dreams", "artworkUrl100": picture, "trackViewUrl": PAGE,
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
        let found = |a: &[u8], s: &NowPlayingSong| song_in(a, 7, s).is_some();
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
            assert!(picture_in(&serde_json::json!({"artworkUrl100": bad}), 600).is_none(), "{bad}");
        }
        for bad in ["http://music.apple.com/a", "https://apple.com/a", "https://music.apple.com.evil.example/a", "https://a.music.apple.com/a", "https://music.apple.com:8443/a", "https://u:p@music.apple.com/a", "javascript:alert(1)"] {
            assert_eq!(page_in(&serde_json::json!({"trackViewUrl": bad})), None, "{bad}");
        }
    }

    #[test]
    fn addresses_must_be_https_and_public() {
        for bad in ["http://example.com/a.jpg", "file:///etc/hosts", "https://user:pw@example.com/a.jpg", "https://127.0.0.1/a.jpg", "https://localhost/a.jpg", "a"] {
            assert!(now_playing_cover_at(bad.into()).is_none(), "{bad}");
        }
    }

    #[test]
    fn the_links_are_a_small_cover_and_the_page() {
        let links = store_links("7", "us", &song("Better Together", ""), |url, _| {
            assert!(url.starts_with(LOOKUP), "the picture itself is not fetched");
            Some(answer(7, "Better Together", PICTURE))
        });
        let small = PICTURE.replace("100x100", "200x200");
        assert_eq!(links, Some(SongLinks { page: Some(PAGE.into()), picture: Some(small) }));
        let only_page = store_links("7", "us", &song("Better Together", ""), |_, _| Some(answer(7, "Better Together", "http://a.example/a.jpg")));
        assert_eq!(only_page, Some(SongLinks { page: Some(PAGE.into()), picture: None }));
    }

    #[test]
    fn an_unknown_song_is_told_from_no_answer() {
        let empty = br#"{"resultCount":0,"results":[]}"#;
        assert_eq!(store_links("7", "us", &song("T", ""), |_, _| Some(empty.to_vec())), Some(SongLinks::default()));
        assert_eq!(store_links("7", "us", &song("T", ""), |_, _| None), None);
        assert_eq!(store_links("7", "us", &song("T", ""), |u, _| u.ends_with("us").then(|| empty.to_vec())), None);
        assert_eq!(store_links("0", "us", &song("T", ""), |_, _| panic!("asked")), Some(SongLinks::default()));
        assert!(fetch(LOOKUP, MAX_ANSWER, Instant::now()).is_none(), "no time left: nobody is asked");
    }

    #[test]
    fn addresses_from_others_must_be_https_and_public() {
        for good in ["https://example.com/a.jpg?w=1", "https://open.spotify.com/track/1", "https://8.8.8.8/a.jpg", "https://example.com:8443/a.jpg"] {
            assert_eq!(web_url(good).as_deref(), Some(good));
        }
        let long = format!("https://example.com/{}", "a".repeat(MAX_URL));
        for bad in [
            "", "a", "http://example.com/a.jpg", "data:image/png;base64,AA==", "javascript:alert(1)", "file:///etc/hosts", "https://u@example.com/", "https://u:p@example.com/",
            "https://localhost/", "https://LOCALHOST./", "https://a.localhost/", "https://nas/", "https://nas.local/", "https://nas.local./", "https://router.lan/",
            "https://127.0.0.1/", "https://2130706433/", "https://192.168.1.2/", "https://10.0.0.1/", "https://169.254.1.1/", "https://[::1]/", "https://[fd00::1]/", "https://[::ffff:192.168.1.2]/", &long,
        ] {
            assert_eq!(web_url(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_music_apps_address_is_published_only_without_a_query() {
        let links = |urls: &[&str]| song_links(&SongSource::Pictures { urls: urls.iter().map(|u| u.to_string()).collect() }, &song("T", "")).unwrap();
        let good = "https://i.scdn.co/image/ab";
        assert_eq!(links(&["content://media/1", "https://music.example.com/cover?u=me&t=token", good]), SongLinks { page: None, picture: Some(good.into()) });
        assert_eq!(links(&["http://i.scdn.co/image/ab", "https://192.168.1.2/a.jpg"]), SongLinks::default());
    }

    #[test]
    fn only_the_small_covers_of_apple_have_a_larger_one() {
        let small = PICTURE.replace("100x100", "200x200");
        assert_eq!(song_cover_large(small.clone()), PICTURE.replace("100x100", "600x600"));
        // the folders stay as they are, also when they look like the size or are escaped
        assert_eq!(song_cover_large("https://is1.mzstatic.com/200x200bb./a%2Fb%20c/200x200bb.webp".into()), "https://is1.mzstatic.com/200x200bb./a%2Fb%20c/600x600bb.webp");
        for same in [
            PICTURE, "https://example.com/a/200x200bb.jpg", "https://mzstatic.com.evil.example/a/200x200bb.jpg", "https://evilmzstatic.com/a/200x200bb.jpg", "http://is1.mzstatic.com/a/200x200bb.jpg",
            "https://is1.mzstatic.com:8443/a/200x200bb.jpg", "https://u:p@is1.mzstatic.com/a/200x200bb.jpg", "https://is1.mzstatic.com/a/200x200bb.jpg?w=1", "https://is1.mzstatic.com/200x200bb.jpg/a.jpg",
            "https://is1.mzstatic.com/a/1200x200bb.jpg", "https://is1.mzstatic.com/", "", "a",
        ] {
            assert_eq!(song_cover_large(same.into()), same);
        }
    }
}
