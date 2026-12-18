//! Link previews (Open Graph). Fetches at most the first 256 KB of a page,
//! extracts og:title / og:description / og:image (falling back to <title>
//! and twitter:image), and caches results in a small bounded map.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record, serde::Serialize, serde::Deserialize)]
pub struct LinkPreview {
    pub url: String,
    pub title: String,
    pub description: String,
    pub image: Option<String>,
    pub site: String,
    /// set for posts on X / Twitter: shown as a post card instead of the page image
    pub post: Option<SocialPost>,
}

/// A post on X (from its public embed data): who wrote it, when, the text.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record, serde::Serialize, serde::Deserialize)]
pub struct SocialPost {
    pub name: String,
    pub handle: String,
    pub avatar: Option<String>,
    /// unix seconds
    pub created_at: u64,
    pub text: String,
    /// first photo, if any
    pub photo: Option<String>,
}

const MAX_BYTES: u64 = 256 * 1024;
const CACHE_MAX: usize = 1500;
/// fetches at the same time. Android checks revocation of each HTTPS certificate
/// in Java (the platform verifier downloads and parses CRLs, megabytes of native
/// memory per handshake until the GC runs), so it fetches fewer at once.
#[cfg(target_os = "android")]
const PARALLEL: usize = 2;
#[cfg(not(target_os = "android"))]
const PARALLEL: usize = 8;
/// disk cache: keep results this long (failures for a shorter time)
const DISK_TTL: u64 = 7 * 86400;
const DISK_TTL_MISS: u64 = 6 * 3600;

#[derive(Clone)]
enum Entry {
    Loading,
    // boxed: a preview is much bigger than the Loading marker
    Done(Option<Box<LinkPreview>>),
}

type Done = Arc<dyn Fn() + Send + Sync>;

#[derive(serde::Serialize, serde::Deserialize)]
struct Disk {
    at: u64,
    p: Option<LinkPreview>,
}

/// Link previews: memory cache (most recent kept), disk cache (survives app
/// restarts), and a fetch queue where the newest request goes first (when you
/// scroll fast, the rows on screen now win over rows already scrolled past).
#[derive(Clone, Default)]
pub struct Ogp {
    cache: Arc<Mutex<HashMap<String, (Entry, u64)>>>,
    queue: Arc<Mutex<Vec<(String, Done)>>>,
    running: Arc<std::sync::atomic::AtomicUsize>,
    tick: Arc<std::sync::atomic::AtomicU64>,
    dir: Option<std::path::PathBuf>,
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn key_file(dir: &std::path::Path, url: &str) -> std::path::PathBuf {
    use sha2::Digest;
    let h = hex::encode(&sha2::Sha256::digest(url.as_bytes())[..12]);
    dir.join(format!("{h}.json"))
}

impl Ogp {
    pub fn new() -> Self {
        Self::default()
    }

    /// With a disk cache in `dir` (created when missing).
    pub fn with_dir(dir: &str) -> Self {
        let d = std::path::PathBuf::from(dir);
        let _ = std::fs::create_dir_all(&d);
        Self { dir: Some(d), ..Self::default() }
    }

    fn touch(&self) -> u64 {
        self.tick.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }

    /// Cached result, if any. `None` = not fetched yet (or still loading).
    pub fn get(&self, url: &str) -> Option<Option<LinkPreview>> {
        let t = self.touch();
        {
            let mut c = self.cache.lock().unwrap();
            if let Some((e, used)) = c.get_mut(url) {
                *used = t;
                return match e {
                    Entry::Done(p) => Some(p.as_deref().cloned()),
                    Entry::Loading => None,
                };
            }
        }
        // disk (fast: one small file)
        let dir = self.dir.as_ref()?;
        let d: Disk = serde_json::from_slice(&std::fs::read(key_file(dir, url)).ok()?).ok()?;
        let age = now().saturating_sub(d.at);
        if age > if d.p.is_some() { DISK_TTL } else { DISK_TTL_MISS } {
            return None;
        }
        self.insert(url, Entry::Done(d.p.clone().map(Box::new)));
        Some(d.p)
    }

    fn insert(&self, url: &str, e: Entry) {
        let t = self.touch();
        let mut c = self.cache.lock().unwrap();
        if c.len() >= CACHE_MAX {
            // drop the least recently used half (never the ones loading)
            let mut used: Vec<u64> = c.values().filter(|(e, _)| matches!(e, Entry::Done(_))).map(|(_, u)| *u).collect();
            used.sort_unstable();
            let cut = used.get(used.len() / 2).copied().unwrap_or(0);
            c.retain(|_, (e, u)| matches!(e, Entry::Loading) || *u > cut);
        }
        c.insert(url.to_string(), (e, t));
    }

    /// Start fetching in the background; `done` is called when it finishes.
    pub fn request(&self, rt: &tokio::runtime::Handle, url: &str, done: impl Fn() + Send + Sync + 'static) {
        if self.get(url).is_some() {
            done();
            return;
        }
        {
            let c = self.cache.lock().unwrap();
            if c.contains_key(url) {
                // already queued: move it to the front (it is on screen again)
                drop(c);
                let mut q = self.queue.lock().unwrap();
                if let Some(i) = q.iter().position(|(u, _)| u == url) {
                    let item = q.remove(i);
                    q.push(item);
                }
                return;
            }
        }
        self.insert(url, Entry::Loading);
        {
            let mut q = self.queue.lock().unwrap();
            q.push((url.to_string(), Arc::new(done)));
            // a long backlog of rows scrolled past: forget the oldest
            if q.len() > 60 {
                let n = q.len() - 60;
                let old: Vec<String> = q.drain(..n).map(|(u, _)| u).collect();
                let mut c = self.cache.lock().unwrap();
                for u in old {
                    c.remove(&u);
                }
            }
        }
        self.pump(rt);
    }

    fn pump(&self, rt: &tokio::runtime::Handle) {
        use std::sync::atomic::Ordering;
        loop {
            if self.running.load(Ordering::Acquire) >= PARALLEL {
                return;
            }
            // newest first
            let Some((url, done)) = self.queue.lock().unwrap().pop() else { return };
            self.running.fetch_add(1, Ordering::AcqRel);
            let me = self.clone();
            let h = rt.clone();
            rt.spawn(async move {
                let u = url.clone();
                let r = tokio::task::spawn_blocking(move || fetch(&u)).await.ok().flatten();
                if let Some(dir) = &me.dir {
                    let _ = std::fs::write(key_file(dir, &url), serde_json::to_vec(&Disk { at: now(), p: r.clone() }).unwrap_or_default());
                }
                me.insert(&url, Entry::Done(r.map(Box::new)));
                me.running.fetch_sub(1, Ordering::AcqRel);
                done();
                me.pump(&h);
            });
        }
    }
}

/// Status id of an x.com / twitter.com post URL.
pub fn x_status_id(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    let host = u.host_str()?.trim_start_matches("www.").trim_start_matches("mobile.");
    if !["x.com", "twitter.com", "fxtwitter.com", "vxtwitter.com", "fixupx.com"].contains(&host) {
        return None;
    }
    let mut segs = u.path_segments()?;
    let (_user, status, id) = (segs.next()?, segs.next()?, segs.next()?);
    (status == "status" && !id.is_empty() && id.len() <= 25 && id.bytes().all(|b| b.is_ascii_digit())).then(|| id.to_string())
}

/// X's page carries no post text (and an almost empty picture), so read the
/// public embed data the X embed widget uses.
fn fetch_x(url: &str, id: &str) -> Option<LinkPreview> {
    let agent: ureq::Agent = ureq::Agent::config_builder().tls_config(crate::tls::ureq_tls()).timeout_global(Some(Duration::from_secs(8))).build().into();
    // the token is any short value; the endpoint only checks that one is given
    let token = embed_token(id);
    let mut resp = agent.get(&format!("https://cdn.syndication.twimg.com/tweet-result?id={id}&token={token}&lang=ja")).call().ok()?;
    use std::io::Read;
    let mut bytes = vec![];
    let _ = resp.body_mut().as_reader().take(MAX_BYTES).read_to_end(&mut bytes);
    parse_x(url, &String::from_utf8_lossy(&bytes))
}

/// Token the X embed widget sends: (id / 1e15 * π) in base 36, zeros and dots removed.
fn embed_token(id: &str) -> String {
    let v = id.parse::<f64>().unwrap_or(0.0) / 1e15 * std::f64::consts::PI;
    let mut int = v.trunc() as u64;
    let mut frac = v.fract();
    let digits = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut s = String::new();
    loop {
        s.insert(0, digits[(int % 36) as usize] as char);
        int /= 36;
        if int == 0 {
            break;
        }
    }
    for _ in 0..10 {
        frac *= 36.0;
        s.push(digits[frac.trunc() as usize % 36] as char);
        frac = frac.fract();
    }
    s.replace(['0', '.'], "")
}

/// Public for tests.
pub fn parse_x(url: &str, json: &str) -> Option<LinkPreview> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    if v.get("__typename").and_then(|t| t.as_str()) == Some("TweetTombstone") {
        return None;
    }
    let text = v.get("text")?.as_str()?;
    let user = v.get("user")?;
    let name = user.get("name").and_then(|x| x.as_str()).unwrap_or_default().to_string();
    let handle = user.get("screen_name").and_then(|x| x.as_str()).unwrap_or_default().to_string();
    // a bigger avatar than the 48px "_normal" one
    let avatar = user.get("profile_image_url_https").and_then(|x| x.as_str()).map(|a| a.replace("_normal.", "_bigger."));
    // display_text_range cuts the trailing t.co link of attached media (in characters)
    let chars: Vec<char> = text.chars().collect();
    let end = v.get("display_text_range").and_then(|r| r.get(1)).and_then(|e| e.as_u64()).map(|e| e as usize).unwrap_or(chars.len()).min(chars.len());
    let mut body: String = chars[..end].iter().collect();
    // links in the text are t.co; show where they go
    for u in v.pointer("/entities/urls").and_then(|x| x.as_array()).into_iter().flatten() {
        if let (Some(short), Some(shown)) = (u.get("url").and_then(|x| x.as_str()), u.get("display_url").and_then(|x| x.as_str())) {
            body = body.replace(short, shown);
        }
    }
    let body = unescape(&body).trim().to_string();
    let photo = v.get("photos").and_then(|p| p.get(0)).and_then(|p| p.get("url")).and_then(|x| x.as_str()).map(str::to_string)
        .or_else(|| v.pointer("/video/poster").and_then(|x| x.as_str()).map(str::to_string));
    let created_at = v.get("created_at").and_then(|x| x.as_str()).and_then(chrono_like).unwrap_or(0);
    Some(LinkPreview {
        url: url.to_string(),
        title: format!("{name} (@{handle})"),
        description: body.chars().take(300).collect(),
        image: None,
        site: "X".into(),
        post: Some(SocialPost { name, handle, avatar, created_at, text: body.chars().take(1000).collect(), photo }),
    })
}

/// "2026-12-11T03:42:08.000Z" -> unix seconds
fn chrono_like(t: &str) -> Option<u64> {
    let (date, time) = t.split_once('T')?;
    let mut d = date.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let mut tm = time.trim_end_matches('Z').split(':');
    let (h, mi) = (tm.next()?.parse::<i64>().ok()?, tm.next()?.parse::<i64>().ok()?);
    let sec = tm.next().and_then(|s| s.split('.').next()?.parse::<i64>().ok()).unwrap_or(0);
    // days from civil (Howard Hinnant)
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = if y2 >= 0 { y2 } else { y2 - 399 } / 400;
    let yoe = y2 - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    u64::try_from(days * 86400 + h * 3600 + mi * 60 + sec).ok()
}

fn fetch(url: &str) -> Option<LinkPreview> {
    if let Some(id) = x_status_id(url) {
        if let Some(p) = fetch_x(url, &id) {
            return Some(p);
        }
    }
    let agent: ureq::Agent = ureq::Agent::config_builder().tls_config(crate::tls::ureq_tls())
        .timeout_global(Some(Duration::from_secs(8)))
        // many sites (YouTube, X) only put OG tags in the page for link-preview crawlers
        .user_agent("facebookexternalhit/1.1 (compatible; nosnya)")
        .build()
        .into();
    let mut resp = agent.get(url).header("Accept", "text/html,application/xhtml+xml").call().ok()?;
    let ct = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    if !ct.is_empty() && !ct.contains("html") {
        return None;
    }
    // read at most MAX_BYTES; OG tags are near the top even when <head> is huge
    use std::io::Read;
    let mut bytes = Vec::with_capacity(64 * 1024);
    let _ = resp.body_mut().as_reader().take(MAX_BYTES).read_to_end(&mut bytes);
    if bytes.is_empty() {
        return None;
    }
    let html = String::from_utf8_lossy(&bytes);
    parse(url, &html)
}

/// Extract the preview from HTML. Public for tests.
pub fn parse(url: &str, html: &str) -> Option<LinkPreview> {
    // byte limit rounded down to a char boundary (slicing inside a multi-byte
    // character panics, and from_utf8_lossy can make the text longer than the bytes)
    let mut head_end = html.find("</head>").unwrap_or(html.len().min(MAX_BYTES as usize));
    while !html.is_char_boundary(head_end) {
        head_end -= 1;
    }
    let head = &html[..head_end];
    let mut meta: HashMap<String, String> = HashMap::new();
    let mut rest = head;
    while let Some(i) = rest.find("<meta") {
        let tag_end = rest[i..].find('>').map(|j| i + j).unwrap_or(rest.len());
        let tag = &rest[i..tag_end];
        let key = attr(tag, "property").or_else(|| attr(tag, "name")).map(|k| k.to_ascii_lowercase());
        if let (Some(k), Some(v)) = (key, attr(tag, "content")) {
            meta.entry(k).or_insert(v);
        }
        rest = &rest[tag_end..];
    }
    let title_tag = head.find("<title").and_then(|i| {
        let s = i + head[i..].find('>')? + 1;
        let e = s + head[s..].find("</title>")?;
        Some(unescape(head[s..e].trim()))
    });
    let get = |ks: &[&str]| ks.iter().find_map(|k| meta.get(*k).cloned()).filter(|s| !s.trim().is_empty());
    let title = get(&["og:title", "twitter:title"]).or(title_tag).unwrap_or_default();
    let description = get(&["og:description", "twitter:description", "description"]).unwrap_or_default();
    let image = get(&["og:image", "og:image:url", "twitter:image", "twitter:image:src"]).map(|i| absolutize(url, &i));
    let site = get(&["og:site_name"]).unwrap_or_else(|| url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default());
    if title.is_empty() && image.is_none() {
        return None;
    }
    Some(LinkPreview {
        url: url.to_string(),
        title: title.chars().take(200).collect(),
        description: description.chars().take(300).collect(),
        image,
        site,
        post: None,
    })
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let i = from + i;
        let before_ok = i == 0 || lower.as_bytes()[i - 1].is_ascii_whitespace();
        let after = lower[i + name.len()..].trim_start();
        if before_ok && after.starts_with('=') {
            let start = tag.len() - after.len() + 1;
            let v = tag[start..].trim_start();
            let (q, body) = match v.chars().next()? {
                '"' => ('"', &v[1..]),
                '\'' => ('\'', &v[1..]),
                _ => (' ', v),
            };
            let end = body.find(|c: char| c == q || (q == ' ' && (c == '>' || c == '/'))).unwrap_or(body.len());
            return Some(unescape(&body[..end]));
        }
        from = i + name.len();
    }
    None
}

fn unescape(s: &str) -> String {
    s.replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'").replace("&#x27;", "'").replace("&lt;", "<").replace("&gt;", ">")
}

fn absolutize(base: &str, link: &str) -> String {
    url::Url::parse(base).and_then(|b| b.join(link)).map(|u| u.to_string()).unwrap_or_else(|_| link.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x_posts() {
        assert_eq!(x_status_id("https://x.com/fujiyoucat/status/2131233043797160085").as_deref(), Some("2131233043797160085"));
        assert_eq!(x_status_id("https://twitter.com/a/status/20?s=20").as_deref(), Some("20"));
        assert_eq!(x_status_id("https://mobile.twitter.com/a/status/20/photo/1").as_deref(), Some("20"));
        assert!(x_status_id("https://x.com/fujiyoucat").is_none());
        assert!(x_status_id("https://example.com/a/status/1").is_none());
        let j = r#"{"__typename":"Tweet","created_at":"2026-12-11T03:42:08.000Z","display_text_range":[0,11],"entities":{"urls":[{"url":"https://t.co/abc","display_url":"example.com/x"}]},"text":"見て &amp; ね https://t.co/abc https://t.co/media","id_str":"1","user":{"name":"ふじい","screen_name":"fujiyoucat","profile_image_url_https":"https://pbs.twimg.com/p/a_normal.jpg"},"photos":[{"url":"https://pbs.twimg.com/media/x.jpg"}]}"#;
        let p = parse_x("https://x.com/fujiyoucat/status/1", j).unwrap();
        let post = p.post.unwrap();
        assert_eq!(post.name, "ふじい");
        assert_eq!(post.handle, "fujiyoucat");
        assert_eq!(post.avatar.as_deref(), Some("https://pbs.twimg.com/p/a_bigger.jpg"));
        assert_eq!(post.text, "見て & ね");
        assert_eq!(post.photo.as_deref(), Some("https://pbs.twimg.com/media/x.jpg"));
        assert_eq!(post.created_at, 1796960528);
        assert!(parse_x("u", r#"{"__typename":"TweetTombstone"}"#).is_none());
        assert!(parse_x("u", "not json").is_none());
    }

    #[test]
    fn no_head_end_multibyte_at_limit() {
        // no </head>, and a multi-byte character straddles the byte limit
        let mut html = String::from("<html><head><title>テスト</title>");
        while html.len() < MAX_BYTES as usize - 1 {
            html.push('a');
        }
        html.push_str("あいうえお");
        let p = parse("https://example.com/", &html).expect("preview");
        assert_eq!(p.title, "テスト");
        // invalid bytes become U+FFFD (3 bytes each), pushing text past the limit
        let mut bytes = b"<html><head><title>x</title>".to_vec();
        bytes.extend(std::iter::repeat_n(0xffu8, MAX_BYTES as usize));
        let s = String::from_utf8_lossy(&bytes);
        let _ = parse("https://example.com/", &s);
    }

    #[test]
    fn parses_og_tags() {
        let html = r#"<html><head><title>Fallback &amp; title</title>
            <meta property="og:title" content="記事のタイトル">
            <meta name='description' content='desc'>
            <meta content="/img/a.png" property="og:image" />
            <meta property="og:site_name" content="Example"></head><body></body></html>"#;
        let p = parse("https://example.com/post/1", html).unwrap();
        assert_eq!(p.title, "記事のタイトル");
        assert_eq!(p.description, "desc");
        assert_eq!(p.image.as_deref(), Some("https://example.com/img/a.png"));
        assert_eq!(p.site, "Example");
        let p = parse("https://ex.com/", "<head><title>Only &amp; title</title></head>").unwrap();
        assert_eq!((p.title.as_str(), p.site.as_str(), p.image), ("Only & title", "ex.com", None));
        assert!(parse("https://ex.com/", "<head></head>").is_none());
    }
}

#[cfg(test)]
mod fuzz {
    use super::parse;

    /// No input may panic (release builds abort on panic).
    #[test]
    fn never_panics() {
        let pieces = ["<head>", "</head>", "<meta property=\"og:title\" content=\"", "\">", "<title>", "</title>", "あ", "🦀", "é", "'", "\"", "=", " ", "<meta name=", "content='", "&amp;", "\u{fffd}"];
        let mut seed: u64 = 7;
        for _ in 0..3000 {
            let mut s = String::new();
            for _ in 0..(seed % 40) {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                s.push_str(pieces[(seed >> 33) as usize % pieces.len()]);
            }
            let _ = parse("https://e.example/", &s);
        }
    }
}

