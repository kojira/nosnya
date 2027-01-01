//! The addresses of the cover and page of the song being listened to, for a music status
//! or a post: from Apple by the song's number in its store, else by its title and artist
//! (both must be the same), or the address a music app on Android names. The picture
//! itself is never fetched or uploaded here.

use std::time::{Duration, Instant};

use unicode_normalization::UnicodeNormalization;

use crate::content::{parse, Segment};
use crate::now_playing::NowPlayingSong;

const LOOKUP: &str = "https://itunes.apple.com/lookup";
const SEARCH: &str = "https://itunes.apple.com/search";
/// for all questions together: the song goes without the addresses rather than late
const LINKS_TIMEOUT: Duration = Duration::from_secs(10);
/// for one question to the store: one that hangs leaves time for the others
const ANSWER_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_ANSWER: u64 = 256 * 1024;
const MAX_URL: usize = 2048;

/// What the device knows about where the cover of a song is.
#[derive(uniffi::Enum, Clone, Debug, PartialEq)]
pub enum SongSource {
    /// the song's number in Apple's store, and the region of the device
    Store { id: String, country: String },
    /// the addresses of the cover that a music app names
    Pictures { urls: Vec<String> },
}

/// Why a song of ours has no cover.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq)]
pub enum CoverMissing {
    /// Apple does not have the song
    NotFound,
    /// Apple could not be asked, or did not answer in time
    NoAnswer,
}

/// Addresses for everyone: the page of a song and its cover.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SongLinks {
    pub page: Option<String>,
    pub picture: Option<String>,
    /// only for the user of this device: never in an event
    pub missing: Option<CoverMissing>,
}

impl SongLinks {
    pub(crate) fn none(why: CoverMissing) -> Self {
        Self { missing: Some(why), ..Default::default() }
    }
}

/// The links of a song; None when Apple did not answer in time. Blocks for the store.
pub(crate) fn song_links(source: &SongSource, song: &NowPlayingSong) -> Option<SongLinks> {
    match source {
        SongSource::Store { id, country } => {
            let end = Instant::now() + LINKS_TIMEOUT;
            store_links(id, country, song, |url| fetch(url, end.min(Instant::now() + ANSWER_TIMEOUT)))
        }
        SongSource::Pictures { urls } => Some(SongLinks { picture: urls.iter().find_map(|u| shareable(u)), ..Default::default() }),
    }
}

/// The addresses a post may carry for its song.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct PostLinks {
    /// its page at Apple Music
    pub page: Option<String>,
    /// its cover, which apps show as a picture
    pub cover: Option<String>,
    /// false when Apple could not be asked, or did not answer in time
    pub answered: bool,
}

/// The addresses to put into a post, both from one search. Blocks for the store.
#[uniffi::export]
pub fn now_playing_post_links(source: SongSource, song: NowPlayingSong) -> PostLinks {
    post_links(song_links(&source, &song))
}

fn post_links(links: Option<SongLinks>) -> PostLinks {
    let Some(links) = links else { return PostLinks { page: None, cover: None, answered: false } };
    // apps tell a picture from a link by the end of its address. The type in an `imeta` tag
    // would not do: it is unknown without a download, and not every app (nor ours) reads it.
    let cover = links.picture.map(song_cover_large).filter(|url| parse(url, &[]) == [Segment::Image { url: url.clone() }]);
    let page = links.page.and_then(|url| song_page(&url)).filter(|url| parse(url, &[]) == [Segment::Link { url: url.clone() }]);
    PostLinks { page, cover, answered: true }
}

/// The address of a page without what only says where the reader came from (`uo=4`):
/// `i` stays, it names the song on the page of its album.
fn song_page(page: &str) -> Option<String> {
    let mut u = url::Url::parse(page).ok()?;
    let song = u.query_pairs().find(|(name, _)| name == "i").map(|(_, id)| id.into_owned());
    u.set_fragment(None);
    u.set_query(None);
    if let Some(id) = song {
        u.query_pairs_mut().append_pair("i", &id);
    }
    Some(u.into())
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

/// None when a question was not answered and no other answer has the song.
fn store_links(id: &str, country: &str, song: &NowPlayingSong, get: impl Fn(&str) -> Option<Vec<u8>>) -> Option<SongLinks> {
    Some(match store_song(id, country, song, get).ok()? {
        Some(found) => SongLinks { page: page_in(&found), picture: picture_in(&found), missing: None },
        None => SongLinks::none(CoverMissing::NotFound),
    })
}

struct Unanswered;

/// What Apple says about the song: by its number, then by its title and artist.
fn store_song(id: &str, country: &str, song: &NowPlayingSong, get: impl Fn(&str) -> Option<Vec<u8>>) -> Result<Option<serde_json::Value>, Unanswered> {
    let mut answered = true;
    let mut ask = |url: &str| {
        let answer = get(url).and_then(|a| serde_json::from_slice::<serde_json::Value>(&a).ok());
        answered &= answer.is_some();
        answer
    };
    let by_number = lookups(id, country).into_iter().find_map(|(number, url)| song_in(&ask(&url)?, number, song));
    let found = by_number.or_else(|| searches(country, song).iter().find_map(|url| named_in(&ask(url)?, song)));
    if found.is_none() && !answered { Err(Unanswered) } else { Ok(found) }
}

/// The song's number and the addresses to ask about it, by country.
fn lookups(id: &str, country: &str) -> Vec<(u64, String)> {
    // "0" or empty: not from the store
    let Some(number) = id.parse::<u64>().ok().filter(|n| *n > 0) else { return vec![] };
    countries(&[country, "jp", "us"]).iter().map(|c| (number, format!("{LOOKUP}?id={number}&country={c}"))).collect()
}

/// The addresses to ask for the song's title and artist, by country.
fn searches(country: &str, song: &NowPlayingSong) -> Vec<String> {
    if letters(&song.title).is_empty() || letters(&song.artist).is_empty() {
        return vec![];
    }
    let term = format!("{} {}", song.title, song.artist);
    let ask = |c: &String| url::Url::parse_with_params(SEARCH, [("term", term.as_str()), ("entity", "song"), ("limit", "50"), ("country", c)]).ok();
    countries(&[country, "jp"]).iter().filter_map(ask).map(String::from).collect()
}

/// Country codes, each once.
fn countries(wanted: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for c in wanted.iter().map(|c| c.to_ascii_lowercase()) {
        if c.len() == 2 && c.bytes().all(|b| b.is_ascii_lowercase()) && !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// What an answer says about the song `number`.
fn song_in(answer: &serde_json::Value, number: u64, song: &NowPlayingSong) -> Option<serde_json::Value> {
    let found = answer["results"].as_array()?.iter().find(|r| r["kind"] == "song" && r["trackId"].as_u64() == Some(number))?;
    // names differ by country ("ジャック・ジョンソン"): one of title and album is enough next to the number
    (same(found, "trackName", &song.title) || same(found, "collectionName", &song.album)).then(|| found.clone())
}

/// The song of this title and artist in an answer, rather the one on the same album.
fn named_in(answer: &serde_json::Value, song: &NowPlayingSong) -> Option<serde_json::Value> {
    let named = |r: &&serde_json::Value| r["kind"] == "song" && same(r, "trackName", &song.title) && same(r, "artistName", &song.artist);
    let all: Vec<_> = answer["results"].as_array()?.iter().filter(named).collect();
    all.iter().find(|r| same(r, "collectionName", &song.album)).or(all.first()).map(|r| (*r).clone())
}

fn same(found: &serde_json::Value, field: &str, ours: &str) -> bool {
    found[field].as_str().is_some_and(|theirs| !letters(ours).is_empty() && letters(theirs) == letters(ours))
}

/// The address of the small cover (200 px).
fn picture_in(found: &serde_json::Value) -> Option<String> {
    let small = apple_url(&found["artworkUrl100"], picture_host)?;
    Some(small.replace("/100x100bb.", "/200x200bb."))
}

fn page_in(found: &serde_json::Value) -> Option<String> {
    apple_url(&found["trackViewUrl"], |h| h == "music.apple.com")
}

fn apple_url(field: &serde_json::Value, host: impl Fn(&str) -> bool) -> Option<String> {
    let u = url::Url::parse(field.as_str()?).ok()?;
    let plain = u.scheme() == "https" && u.port().is_none() && u.username().is_empty() && u.password().is_none();
    (plain && u.host_str().is_some_and(host)).then(|| u.to_string())
}

fn picture_host(host: &str) -> bool {
    host == "mzstatic.com" || host.ends_with(".mzstatic.com")
}

/// A name without what is written differently here and there: case, width, spaces, signs.
fn letters(name: &str) -> String {
    name.nfkc().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// What Apple answers: https only, no redirects, no cookies.
fn fetch(url: &str, end: Instant) -> Option<Vec<u8>> {
    let left = end.checked_duration_since(Instant::now()).filter(|l| !l.is_zero())?;
    let mut resp = crate::tls::cover_agent().get(url).config().timeout_global(Some(left)).build().call().ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.body_mut().with_config().limit(MAX_ANSWER).read_to_vec().ok().filter(|b| !b.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const PICTURE: &str = "https://is1-ssl.mzstatic.com/image/thumb/Music115/v4/a.rgb.jpg/100x100bb.jpg";

    const PAGE: &str = "https://music.apple.com/us/album/better-together/1?i=7&uo=4";

    const NOTHING: &[u8] = br#"{"resultCount":0,"results":[]}"#;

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
        let get = |url: &str| {
            asked.borrow_mut().push(url.to_string());
            match url {
                u if u.ends_with("country=us") => Some(answer(7, "Better Together", PICTURE)),
                _ => Some(NOTHING.to_vec()),
            }
        };
        assert!(store_links("7", "DE", &song("Better Together", ""), get).unwrap().picture.is_some());
        assert_eq!(
            *asked.borrow(),
            [
                "https://itunes.apple.com/lookup?id=7&country=de",
                "https://itunes.apple.com/lookup?id=7&country=jp",
                "https://itunes.apple.com/lookup?id=7&country=us",
            ]
        );
        asked.borrow_mut().clear();
        assert_eq!(store_links("7", "JP", &song("Another", ""), get), Some(SongLinks::none(CoverMissing::NotFound)));
        assert_eq!(
            *asked.borrow(),
            [
                "https://itunes.apple.com/lookup?id=7&country=jp",
                "https://itunes.apple.com/lookup?id=7&country=us",
                "https://itunes.apple.com/search?term=Another+Jack+Johnson&entity=song&limit=50&country=jp",
            ],
            "each country once, then by name"
        );
        asked.borrow_mut().clear();
        assert_eq!(store_links("7", "x&y", &song("Another", ""), get), Some(SongLinks::none(CoverMissing::NotFound)));
        assert_eq!(asked.borrow().len(), 3);
    }

    #[test]
    fn a_song_without_a_store_number_is_asked_by_name() {
        for id in ["", "0", "-1", "i.abc", "7&country=us"] {
            let asked = RefCell::new(vec![]);
            let links = store_links(id, "de", &song("T & Ü", ""), |url| {
                asked.borrow_mut().push(url.to_string());
                Some(NOTHING.to_vec())
            });
            assert_eq!(links, Some(SongLinks::none(CoverMissing::NotFound)));
            let search = "https://itunes.apple.com/search?term=T+%26+%C3%9C+Jack+Johnson&entity=song&limit=50&country=";
            assert_eq!(*asked.borrow(), [format!("{search}de"), format!("{search}jp")], "{id}");
        }
        for (title, artist) in [("♪", "Ado"), ("T", ""), ("T", "♪")] {
            let s = NowPlayingSong { title: title.into(), artist: artist.into(), album: "A".into() };
            assert_eq!(store_links("0", "jp", &s, |_| panic!("asked")), Some(SongLinks::none(CoverMissing::NotFound)));
        }
    }

    /// As Apple answers for 私は最強 in Japan and in the US (shortened).
    fn named(us: bool) -> Vec<u8> {
        let row = |id: u64, title: &str, artist: &str, album: &str| {
            serde_json::json!({"kind": "song", "trackId": id, "trackName": title, "artistName": artist, "collectionName": album,
                "artworkUrl100": PICTURE.replace("a.rgb", &id.to_string()), "trackViewUrl": format!("https://music.apple.com/jp/album/a/1?i={id}")})
        };
        let results = if us {
            vec![row(3, "I’m invincible", "ADO", "UTA'S SONGS ONE PIECE FILM RED")]
        } else {
            vec![
                row(1, "私は最強 (ウタ from ONE PIECE FILM RED)", "Ado", "私は最強 (ウタ from ONE PIECE FILM RED) - Single"),
                row(2, "私は最強", "Mrs. GREEN APPLE", "ANTENNA"),
                row(3, "私は最強", "Ado", "ウタの歌 ONE PIECE FILM RED"),
                row(4, "私は最強", "Ado", "Adoのベストアドバム"),
            ]
        };
        serde_json::json!({ "results": results }).to_string().into_bytes()
    }

    #[test]
    fn a_name_must_be_the_same_in_title_and_artist() {
        let page = |title: &str, artist: &str, album: &str, country: &str| {
            let s = NowPlayingSong { title: title.into(), artist: artist.into(), album: album.into() };
            store_links("", country, &s, |url| Some(named(url.ends_with("country=us")))).unwrap().page.map(|p| p.rsplit_once('=').unwrap().1.to_string())
        };
        assert_eq!(page("私は最強", "Ado", "", "jp").as_deref(), Some("3"), "the first of this name");
        assert_eq!(page("私は最強", "ＡＤＯ", "adoのベストアドバム", "jp").as_deref(), Some("4"), "rather the same album");
        assert_eq!(page("私は最強", "Ado", "another", "jp").as_deref(), Some("3"));
        assert_eq!(page("私は最強", "Ado", "", "us").as_deref(), Some("3"), "translated in the US: then Japan");
        assert_eq!(page("I'm Invincible", "Ado", "", "us").as_deref(), Some("3"));
        for (title, artist) in [("私は", "Ado"), ("私は最強 (Live)", "Ado"), ("私は最強", "Ad"), ("私は最強", "Ado & Mrs. GREEN APPLE"), ("新時代", "Ado")] {
            assert_eq!(page(title, artist, "ウタの歌 ONE PIECE FILM RED", "jp"), None, "{title} {artist}");
        }
    }

    #[test]
    fn the_name_is_asked_when_the_number_did_not_help() {
        let s = NowPlayingSong { title: "私は最強".into(), artist: "Ado".into(), album: String::new() };
        for lookup in [None, Some(NOTHING.to_vec()), Some(b"<html>".to_vec())] {
            let links = store_links("9", "jp", &s, |url| if url.starts_with(LOOKUP) { lookup.clone() } else { Some(named(false)) }).unwrap();
            assert!(links.picture.is_some() && links.page.is_some() && links.missing.is_none());
        }
    }

    #[test]
    fn the_answer_must_be_about_the_song() {
        let found = |a: &[u8], s: &NowPlayingSong| song_in(&serde_json::from_slice(a).unwrap(), 7, s).is_some();
        let a = answer(7, "Better Together", PICTURE);
        assert!(found(&a, &song("ＢＥＴＴＥＲ together!", "")));
        assert!(found(&a, &song("ベター・トゥゲザー", "In between dreams")), "the album is the same");
        assert!(!found(&a, &song("Banana Pancakes", "Another")));
        assert!(!found(&a, &song("♪", "")));
        assert!(!found(&answer(8, "Better Together", PICTURE), &song("Better Together", "")));
        assert!(!found(&answer(7, "♪", PICTURE), &song("♫", "")));
    }

    #[test]
    fn only_pictures_of_apple() {
        for bad in ["http://is1-ssl.mzstatic.com/a/100x100bb.jpg", "https://mzstatic.com.evil.example/a.jpg", "https://evilmzstatic.com/a.jpg", "https://a@is1.mzstatic.com/a.jpg", "https://is1.mzstatic.com:8443/a.jpg", ""] {
            assert!(picture_in(&serde_json::json!({"artworkUrl100": bad})).is_none(), "{bad}");
        }
        for bad in ["http://music.apple.com/a", "https://apple.com/a", "https://music.apple.com.evil.example/a", "https://a.music.apple.com/a", "https://music.apple.com:8443/a", "https://u:p@music.apple.com/a", "javascript:alert(1)"] {
            assert_eq!(page_in(&serde_json::json!({"trackViewUrl": bad})), None, "{bad}");
        }
    }

    #[test]
    fn the_links_are_a_small_cover_and_the_page() {
        let links = store_links("7", "us", &song("Better Together", ""), |url| {
            assert!(url.starts_with(LOOKUP), "the picture itself is not fetched");
            Some(answer(7, "Better Together", PICTURE))
        });
        let small = PICTURE.replace("100x100", "200x200");
        assert_eq!(links, Some(SongLinks { page: Some(PAGE.into()), picture: Some(small), missing: None }));
        let only_page = store_links("7", "us", &song("Better Together", ""), |_| Some(answer(7, "Better Together", "http://a.example/a.jpg")));
        assert_eq!(only_page, Some(SongLinks { page: Some(PAGE.into()), picture: None, missing: None }));
    }

    #[test]
    fn an_unknown_song_is_told_from_no_answer() {
        let unknown = Some(SongLinks::none(CoverMissing::NotFound));
        assert_eq!(store_links("7", "us", &song("T", ""), |_| Some(NOTHING.to_vec())), unknown);
        assert_eq!(store_links("7", "us", &song("T", ""), |_| None), None);
        assert_eq!(store_links("7", "us", &song("T", ""), |_| Some(b"<html>".to_vec())), None);
        assert_eq!(store_links("7", "us", &song("T", ""), |u| (!u.ends_with("country=us")).then(|| NOTHING.to_vec())), None);
        assert_eq!(store_links("0", "us", &song("T", ""), |_| None), None);
        assert!(fetch(LOOKUP, Instant::now()).is_none(), "no time left: nobody is asked");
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
        assert_eq!(links(&["content://media/1", "https://music.example.com/cover?u=me&t=token", good]), SongLinks { page: None, picture: Some(good.into()), missing: None });
        assert_eq!(links(&["http://i.scdn.co/image/ab", "https://192.168.1.2/a.jpg"]), SongLinks::default());
    }

    #[test]
    fn a_post_gets_the_page_and_an_address_that_shows_as_a_picture() {
        let of = |answer: Vec<u8>| post_links(store_links("7", "us", &song("Better Together", ""), |_| Some(answer.clone())));
        let page = Some("https://music.apple.com/us/album/better-together/1?i=7".to_string());
        let cover = Some(PICTURE.replace("100x100", "600x600"));
        assert_eq!(of(answer(7, "Better Together", PICTURE)), PostLinks { page: page.clone(), cover: cover.clone(), answered: true });
        assert_eq!(of(answer(7, "Better Together", "http://a.example/a.jpg")), PostLinks { page, cover: None, answered: true });
        let other_page = String::from_utf8(answer(7, "Better Together", PICTURE)).unwrap().replace("music.apple.com", "a.example");
        assert_eq!(of(other_page.into_bytes()), PostLinks { page: None, cover, answered: true });
        for nothing in [NOTHING.to_vec(), answer(8, "Another", PICTURE)] {
            assert_eq!(of(nothing), PostLinks { page: None, cover: None, answered: true });
        }
        assert_eq!(post_links(None), PostLinks { page: None, cover: None, answered: false });
    }

    #[test]
    fn the_page_in_a_post_has_only_the_number_of_the_song() {
        for (page, want) in [
            ("https://music.apple.com/us/album/a/1?i=7&uo=4", "https://music.apple.com/us/album/a/1?i=7"),
            ("https://music.apple.com/jp/album/%E6%AD%8C/1?uo=4&at=x&i=7&ct=y#z", "https://music.apple.com/jp/album/%E6%AD%8C/1?i=7"),
            ("https://music.apple.com/us/song/a/7?uo=4", "https://music.apple.com/us/song/a/7"),
        ] {
            assert_eq!(song_page(page).as_deref(), Some(want));
        }
    }

    #[test]
    fn a_music_apps_cover_goes_into_a_post_only_when_it_shows_as_a_picture() {
        let named = |urls: &[&str]| now_playing_post_links(SongSource::Pictures { urls: urls.iter().map(|u| u.to_string()).collect() }, song("T", ""));
        let links = |cover: Option<&str>| PostLinks { page: None, cover: cover.map(String::from), answered: true };
        for good in ["https://music.example.com/a/cover.jpg", "https://music.example.com/a.PNG"] {
            assert_eq!(named(&[good]), links(Some(good)));
        }
        for bad in ["content://media/1.jpg", "https://music.example.com/a.jpg?t=token", "https://music.example.com/a.jpg#1", "https://192.168.1.2/a.jpg", "https://music.example.com/image/ab", "https://music.example.com/a.jpg)"] {
            assert_eq!(named(&[bad]), links(None), "{bad}");
        }
        assert_eq!(named(&[]), links(None));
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
