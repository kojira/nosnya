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
/// fetches at the same time
const PARALLEL: usize = 8;
/// disk cache: keep results this long (failures for a shorter time)
const DISK_TTL: u64 = 7 * 86400;
const DISK_TTL_MISS: u64 = 6 * 3600;
/// A card file that cannot be read may still be being written for this long.
const WRITING: std::time::Duration = std::time::Duration::from_secs(60);
/// disk cache size: over 20 MB, the oldest files go until 16 MB remain
const DISK_MAX: u64 = 20 * 1024 * 1024;
const DISK_TARGET: u64 = 16 * 1024 * 1024;
/// check the disk cache size after this many writes
const TRIM_EVERY: u64 = 200;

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
    writes: Arc<std::sync::atomic::AtomicU64>,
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

    /// The disk cache directory, if any.
    pub fn dir(&self) -> Option<&std::path::Path> {
        self.dir.as_deref()
    }

    /// Bytes used by the disk cache.
    pub fn disk_bytes(&self) -> u64 {
        self.dir.as_deref().map(crate::disk_cache::dir_bytes).unwrap_or(0)
    }

    /// Drop expired files (results after 7 days, failures after 6 hours), then
    /// the oldest ones while the cache is over 20 MB (down to 16 MB).
    /// Returns the bytes removed.
    pub fn trim_disk(&self) -> u64 {
        let Some(dir) = self.dir.as_deref() else { return 0 };
        let mut removed = 0;
        if let Ok(rd) = std::fs::read_dir(dir) {
            let t = now();
            for e in rd.flatten() {
                let path = e.path();
                let Ok(bytes) = std::fs::read(&path) else { continue };
                let expired = match serde_json::from_slice::<Disk>(&bytes) {
                    Ok(d) => t.saturating_sub(d.at) > if d.p.is_some() { DISK_TTL } else { DISK_TTL_MISS },
                    // empty or cut short: broken, unless it is being written right now
                    Err(_) => e.metadata().and_then(|m| m.modified()).is_ok_and(|m| m.elapsed().is_ok_and(|age| age > WRITING)),
                };
                if expired && std::fs::remove_file(&path).is_ok() {
                    removed += bytes.len() as u64;
                }
            }
        }
        removed + crate::disk_cache::trim_oldest(dir, DISK_MAX, DISK_TARGET)
    }

    /// Delete the whole disk cache and forget what is in memory.
    pub fn clear_disk(&self) -> u64 {
        self.cache.lock().unwrap().retain(|_, (e, _)| matches!(e, Entry::Loading));
        self.dir.as_deref().map(crate::disk_cache::clear).unwrap_or(0)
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
        if stale_x(url, d.p.as_ref()) {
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
                    if me.writes.fetch_add(1, Ordering::Relaxed) % TRIM_EVERY == TRIM_EVERY - 1 {
                        let o = me.clone();
                        let _ = tokio::task::spawn_blocking(move || o.trim_disk()).await;
                    }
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
/// An X post link saved without its post card (saved while X refused the embed
/// data): fetch it again instead of keeping the plain page card.
fn stale_x(url: &str, p: Option<&LinkPreview>) -> bool {
    p.is_none_or(|p| p.post.is_none()) && x_status_id(url).is_some()
}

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
    // the endpoint answers 403 without the widget's query values and its Origin
    let query = tweet_result_query(id, "ja");
    let mut resp = agent.get(&format!("https://cdn.syndication.twimg.com/tweet-result?{query}"))
        .header("Origin", "https://platform.twitter.com")
        .header("Referer", "https://platform.twitter.com/")
        .call().ok()?;
    use std::io::Read;
    let mut bytes = vec![];
    let _ = resp.body_mut().as_reader().take(MAX_BYTES).read_to_end(&mut bytes);
    parse_x(url, &String::from_utf8_lossy(&bytes))
}

/// Token the X embed widget sends: (id / 1e15 * π) in base 36, zeros and dots removed.
fn embed_token(id: &str) -> String {
    let v = id.parse::<f64>().unwrap_or(f64::NAN) / 1e15 * std::f64::consts::PI;
    js_radix36(v).replace(['0', '.'], "")
}

/// Query of the X embed widget's tweet-result request (embed JS, 2026-12):
/// id, lang, token, then 4 to 10 extra values whose names and values come
/// from a random generator seeded by the id. Same order as the widget sends
/// (a JS object: number-like names first).
fn tweet_result_query(id: &str, lang: &str) -> String {
    let mut rng = EmbedRng(embed_seed(id));
    let id_num = id.parse::<f64>().unwrap_or(f64::NAN);
    let mut extra: Vec<(String, String)> = vec![];
    let mut i = 0.0;
    while i < embed_scale(rng.byte(), 4.0, 10.0) {
        let name: String = js_radix36(rng.next()).chars().skip(2).take(6).collect();
        let value = embed_value(&mut rng, id_num);
        match extra.iter_mut().find(|(n, _)| *n == name) {
            Some(e) => e.1 = value,
            None => extra.push((name, value)),
        }
        i += 1.0;
    }
    // JS objects list array-index names (digits, no leading zero) first, in numeric order
    let is_index = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && (n == "0" || !n.starts_with('0'));
    let mut index: Vec<&(String, String)> = extra.iter().filter(|(n, _)| is_index(n)).collect();
    index.sort_by_key(|(n, _)| n.parse::<u64>().unwrap_or(0));
    let token = embed_token(id);
    let base = [("id", id), ("lang", lang), ("token", token.as_str())];
    index.iter().map(|(n, v)| (n.as_str(), v.as_str()))
        .chain(base)
        .chain(extra.iter().filter(|(n, _)| !is_index(n)).map(|(n, v)| (n.as_str(), v.as_str())))
        .map(|(n, v)| format!("{n}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

/// Seed from the id's characters (FNV-like, 32-bit).
fn embed_seed(id: &str) -> u32 {
    let mut e: u32 = 9;
    for c in id.encode_utf16() {
        e = (e ^ c as u32).wrapping_mul(387_420_489);
    }
    e ^ (e >> 9)
}

/// The widget's generator (mulberry32).
struct EmbedRng(u32);

impl EmbedRng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(1_831_565_813);
        let mut h = self.0;
        h = (h ^ (h >> 15)).wrapping_mul(h | 1);
        h ^= h.wrapping_add((h ^ (h >> 7)).wrapping_mul(h | 61));
        (h ^ (h >> 14)) as f64 / 4_294_967_296.0
    }

    fn byte(&mut self) -> f64 {
        (self.next() * 256.0).floor()
    }
}

/// A byte scaled to lo..hi, rounded to 2 decimals (JS toFixed(2)).
fn embed_scale(byte: f64, lo: f64, hi: f64) -> f64 {
    let d = byte * (hi - lo) / 255.0 + lo;
    format!("{d:.2}").parse().unwrap_or(d)
}

/// One value: the last digits of id × byte, reversed, zeros dropped, × π, in base 36 ('.' → '8').
fn embed_value(rng: &mut EmbedRng, id_num: f64) -> String {
    let product = js_number_string(id_num * rng.byte());
    let keep = embed_scale(rng.byte(), 7.0, 15.0).trunc() as usize;
    let tail = &product[product.len().saturating_sub(keep)..];
    let head = tail.split('e').next().filter(|h| !h.is_empty()).unwrap_or("-1");
    let digits: String = head.chars().rev().filter(|&c| c != '0').collect();
    // JS Number(): "" is 0, anything unparsable is NaN
    let n = if digits.is_empty() { 0.0 } else { digits.parse::<f64>().unwrap_or(f64::NAN) };
    js_radix36(n * std::f64::consts::PI).replacen('.', "8", 1)
}

/// JS String(n) for a whole, non-negative number.
fn js_number_string(n: f64) -> String {
    if n.is_nan() {
        "NaN".into()
    } else if n >= 1e21 {
        format!("{n:e}").replace('e', "e+")
    } else {
        format!("{n}")
    }
}

/// JS n.toString(36) for a non-negative number (V8's DoubleToRadixCString).
fn js_radix36(value: f64) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let digit_of = |c: u8| if c > b'9' { c - b'a' + 10 } else { c - b'0' } as usize;
    let mut integer = value.floor();
    let mut fraction = value - integer;
    // fraction digits only up to the value's precision
    let mut delta = (0.5 * (f64::from_bits(value.to_bits() + 1) - value)).max(f64::from_bits(1));
    let mut frac: Vec<u8> = vec![];
    if fraction >= delta {
        frac.push(b'.');
        loop {
            fraction *= 36.0;
            delta *= 36.0;
            let digit = fraction as usize;
            frac.push(DIGITS[digit]);
            fraction -= digit as f64;
            if (fraction > 0.5 || (fraction == 0.5 && digit & 1 == 1)) && fraction + delta > 1.0 {
                // round up, carrying into earlier digits
                loop {
                    let c = frac.pop().unwrap_or(b'.');
                    if c == b'.' {
                        integer += 1.0;
                        break;
                    }
                    if digit_of(c) + 1 < 36 {
                        frac.push(DIGITS[digit_of(c) + 1]);
                        break;
                    }
                }
                break;
            }
            if fraction < delta {
                break;
            }
        }
    }
    let mut int: Vec<u8> = vec![];
    // digits below a double's precision are zeros
    while integer / 36.0 >= 9_007_199_254_740_992.0 {
        integer /= 36.0;
        int.push(b'0');
    }
    loop {
        let rem = integer % 36.0;
        int.push(DIGITS[rem as usize]);
        integer = (integer - rem) / 36.0;
        if integer <= 0.0 {
            break;
        }
    }
    int.reverse();
    int.extend(frac);
    String::from_utf8(int).unwrap_or_default()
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

/// X's oEmbed: name, text and date only (no avatar, no photo). Used when the
/// embed data can't be read.
fn fetch_x_oembed(url: &str, id: &str) -> Option<LinkPreview> {
    let agent: ureq::Agent = ureq::Agent::config_builder().tls_config(crate::tls::ureq_tls()).timeout_global(Some(Duration::from_secs(8))).build().into();
    let mut resp = agent.get(&format!("https://publish.twitter.com/oembed?url=https%3A%2F%2Fx.com%2Fi%2Fstatus%2F{id}&lang=ja&omit_script=1")).call().ok()?;
    use std::io::Read;
    let mut bytes = vec![];
    let _ = resp.body_mut().as_reader().take(MAX_BYTES).read_to_end(&mut bytes);
    parse_oembed(url, &String::from_utf8_lossy(&bytes))
}

/// Public for tests.
pub fn parse_oembed(url: &str, json: &str) -> Option<LinkPreview> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let name = v.get("author_name")?.as_str()?.to_string();
    let handle = v.get("author_url").and_then(|x| x.as_str()).and_then(|u| u.rsplit('/').next()).unwrap_or_default().to_string();
    let html = v.get("html")?.as_str()?;
    // <blockquote><p …>text</p>&mdash; name (@handle) <a href=…>2006年3月21日</a></blockquote>
    let p_start = html.find("<p")?;
    let p_body = p_start + html[p_start..].find('>')? + 1;
    let p_end = p_body + html[p_body..].find("</p>")?;
    let body = html_text(&html[p_body..p_end]).trim().to_string();
    let after = &html[p_end..];
    let date = after.rfind("</a>").and_then(|e| after[..e].rfind('>').map(|s| html_text(&after[s + 1..e])));
    let created_at = date.as_deref().and_then(ja_date).unwrap_or(0);
    Some(LinkPreview {
        url: url.to_string(),
        title: format!("{name} (@{handle})"),
        description: body.chars().take(300).collect(),
        image: None,
        site: "X".into(),
        post: Some(SocialPost { name, handle, avatar: None, created_at, text: body.chars().take(1000).collect(), photo: None }),
    })
}

/// HTML fragment to text: <br> to a line break, other tags dropped, character references decoded.
fn html_text(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let end = rest[i..].find('>').map(|j| i + j + 1).unwrap_or(rest.len());
        let tag = rest[i + 1..end].trim_start_matches('/').trim_start().to_ascii_lowercase();
        if tag.starts_with("br") && !tag[2..].starts_with(|c: char| c.is_ascii_alphanumeric()) {
            out.push('\n');
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    decode_entities(&out)
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let decoded = rest.find(';').filter(|&e| e <= 10).and_then(|e| {
            let name = &rest[1..e];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some('\u{a0}'),
                "mdash" => Some('—'),
                _ => name.strip_prefix('#').and_then(|n| match n.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok(),
                    None => n.parse().ok(),
                }).and_then(char::from_u32),
            };
            c.map(|c| (c, e))
        });
        match decoded {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// "2006年3月21日" -> unix seconds at noon UTC (the same calendar day in most time zones)
fn ja_date(s: &str) -> Option<u64> {
    let (y, rest) = s.trim().split_once('年')?;
    let (m, rest) = rest.split_once('月')?;
    let d = rest.strip_suffix('日')?;
    let (y, m, d) = (y.parse::<u32>().ok()?, m.parse::<u32>().ok()?, d.parse::<u32>().ok()?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    chrono_like(&format!("{y:04}-{m:02}-{d:02}T12:00:00Z"))
}

fn fetch(url: &str) -> Option<LinkPreview> {
    if let Some(id) = x_status_id(url) {
        if let Some(p) = fetch_x(url, &id).or_else(|| fetch_x_oembed(url, &id)) {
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
    fn x_link_saved_without_post_card_is_fetched_again() {
        let dir = std::env::temp_dir().join(format!("ogp-stale-x-{}", std::process::id()));
        let o = Ogp::with_dir(dir.to_str().unwrap());
        let card = |post: Option<SocialPost>| LinkPreview { url: String::new(), title: "jack (@jack) on X".into(), description: String::new(), image: None, site: "X".into(), post };
        let save = |url: &str, p: Option<LinkPreview>| std::fs::write(key_file(&dir, url), serde_json::to_vec(&Disk { at: now(), p }).unwrap()).unwrap();
        let x = "https://x.com/jack/status/20";
        save(x, Some(card(None)));
        assert_eq!(o.get(x), None);
        save(x, None);
        assert_eq!(o.get(x), None);
        let post = SocialPost { name: "jack".into(), handle: "jack".into(), avatar: None, created_at: 0, text: "t".into(), photo: None };
        save(x, Some(card(Some(post))));
        assert!(o.get(x).unwrap().unwrap().post.is_some());
        let page = "https://example.com/a";
        save(page, Some(card(None)));
        assert!(o.get(page).unwrap().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn disk_trim_drops_expired_then_oldest_over_limit() {
        let dir = crate::disk_cache::tests::temp_dir("ogp-trim");
        let o = Ogp::with_dir(dir.to_str().unwrap());
        let write = |url: &str, at: u64, p: Option<LinkPreview>| std::fs::write(key_file(&dir, url), serde_json::to_vec(&Disk { at, p }).unwrap()).unwrap();
        let card = LinkPreview { url: String::new(), title: "t".into(), description: String::new(), image: None, site: String::new(), post: None };
        write("https://a.example/fresh", now(), Some(card.clone()));
        write("https://a.example/old", now() - DISK_TTL - 10, Some(card.clone()));
        write("https://a.example/miss-fresh", now(), None);
        write("https://a.example/miss-old", now() - DISK_TTL_MISS - 10, None);
        crate::disk_cache::tests::put(&dir, "broken.json", 8, 3600);
        crate::disk_cache::tests::put(&dir, "being-written.json", 0, 0);
        o.trim_disk();
        assert!(key_file(&dir, "https://a.example/fresh").exists());
        assert!(key_file(&dir, "https://a.example/miss-fresh").exists());
        assert!(!key_file(&dir, "https://a.example/old").exists());
        assert!(!key_file(&dir, "https://a.example/miss-old").exists());
        assert!(!dir.join("broken.json").exists());
        assert!(dir.join("being-written.json").exists());
        // over 20 MB: the oldest files go first, down to 16 MB
        let pad = "x".repeat(1024 * 1024);
        for i in 0..22u64 {
            let p = LinkPreview { description: pad.clone(), ..card.clone() };
            let url = format!("https://b.example/{i}");
            write(&url, now(), Some(p));
            let f = std::fs::File::options().write(true).open(key_file(&dir, &url)).unwrap();
            f.set_modified(std::time::SystemTime::now() - Duration::from_secs(1000 - i)).unwrap();
        }
        o.trim_disk();
        assert!(o.disk_bytes() <= DISK_TARGET);
        assert!(!key_file(&dir, "https://b.example/0").exists());
        assert!(key_file(&dir, "https://b.example/21").exists());
        assert!(o.clear_disk() > 0);
        assert_eq!(o.disk_bytes(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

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

    /// Queries Chrome sent when opening platform.twitter.com/embed/Tweet.html?id=… (lang=en).
    #[test]
    fn tweet_result_query_matches_chrome() {
        let chrome = [
            "id=20&lang=en&token=6dq1a2xwd93&ze8mfk=k88uky2gg23&j1ghe1=l489jzjbkh2l&pyx60j=68a70akmheav&cs3zr6=p84s16ahxl7f&fakayn=21k8d1xsh8oz&04bfdv=268jflo5t1gs&vntql1=2f8yq440qrk8",
            "id=21&lang=en&token=6p7jcdvzsb&rf2eiv=p48s16ahxl7f&beu36b=xi8ddkdzwsa&wvxeqj=hof8mv8y3d7&guce10=3583i5ab8p5f&69urmz=kl58jo55u35f&bdkueg=cgq82hz2xogd&xhs75n=3888lnfljxuk&vffnzf=joo8vgmj9x9m",
            "id=1866000000000000000&lang=en&token=4iu7mmiovn&546z9d=0&0yc9cm=0&l6no38=0&i2i4pr=0&6ufgru=0&flqx8e=0&5u9l2i=0&zgvyh8=0",
            "id=1585341984679469056&lang=en&token=3uchycv2wqc&z2ulty=c7aahzi8e8i&kote0d=7ut208aygt5b&ecbpci=fpims8f8kw8l&vz4c2n=1mw908a2t3pq&xagyic=3adrln8xszbp&rlhj3i=1tsym8tstmyp&c5zw33=4d36cf82ytu2",
            "id=1234567890123456789&lang=en&token=2zqic77uqyk&mr2t1d=1598z1fghpagi&gy0nf8=nh836li1zzxh&6w4ydq=cw3ie84uq7kf&97rovq=tt7gv8nfk3qo&lhsc9w=2fol8otjpjc7",
        ];
        for q in chrome {
            let id = q[3..].split('&').next().unwrap();
            assert_eq!(tweet_result_query(id, "en"), q);
        }
    }

    /// Queries from X's embed JS module itself (run in node) for 200 ids, lang=ja.
    #[test]
    fn tweet_result_query_matches_embed_js() {
        let lines = include_str!("../tests/fixtures/x_tweet_result_query.txt");
        for q in lines.lines() {
            let id = q.split('&').find_map(|kv| kv.strip_prefix("id=")).unwrap();
            assert_eq!(tweet_result_query(id, "ja"), q, "id {id}");
        }
        assert_eq!(lines.lines().count(), 200);
    }

    /// Responses from publish.twitter.com/oembed?url=…&lang=ja&omit_script=1.
    #[test]
    fn parses_x_oembed() {
        let j = r#"{"url":"https:\/\/x.com\/jack\/status\/20","author_name":"jack","author_url":"https:\/\/x.com\/jack","html":"\u003Cblockquote class=\"twitter-tweet\" data-lang=\"ja\"\u003E\u003Cp lang=\"en\" dir=\"ltr\"\u003Ejust setting up my twttr\u003C\/p\u003E&mdash; jack (@jack) \u003Ca href=\"https:\/\/x.com\/jack\/status\/20?ref_src=twsrc%5Etfw\"\u003E2006年3月21日\u003C\/a\u003E\u003C\/blockquote\u003E\n\n","width":550,"height":null,"type":"rich","cache_age":"3153600000","provider_name":"X","provider_url":"https:\/\/x.com","version":"1.0"}"#;
        let p = parse_oembed("https://x.com/jack/status/20", j).unwrap();
        assert_eq!(p.title, "jack (@jack)");
        let post = p.post.unwrap();
        assert_eq!((post.name.as_str(), post.handle.as_str(), post.text.as_str()), ("jack", "jack", "just setting up my twttr"));
        assert_eq!((post.avatar, post.photo), (None, None));
        // 2006-03-21 12:00 UTC
        assert_eq!(post.created_at, 1142942400);
        let j = r#"{"author_name":"Elon Musk","author_url":"https:\/\/x.com\/elonmusk","html":"\u003Cblockquote class=\"twitter-tweet\" data-lang=\"ja\"\u003E\u003Cp lang=\"en\" dir=\"ltr\"\u003EEntering Twitter HQ – let that sink in! \u003Ca href=\"https:\/\/t.co\/D68z4K2wq7\"\u003Epic.twitter.com\/D68z4K2wq7\u003C\/a\u003E\u003C\/p\u003E&mdash; Elon Musk (@elonmusk) \u003Ca href=\"https:\/\/x.com\/elonmusk\/status\/1585341984679469056?ref_src=twsrc%5Etfw\"\u003E2022年10月26日\u003C\/a\u003E\u003C\/blockquote\u003E\n\n"}"#;
        let post = parse_oembed("u", j).unwrap().post.unwrap();
        assert_eq!(post.text, "Entering Twitter HQ – let that sink in! pic.twitter.com/D68z4K2wq7");
        assert_eq!(post.handle, "elonmusk");
        assert_eq!(post.created_at, 1666785600);
        assert!(parse_oembed("u", r#"{"error":"x"}"#).is_none());
        assert!(parse_oembed("u", "not json").is_none());
    }

    #[test]
    fn html_text_breaks_and_entities() {
        assert_eq!(html_text("a<br>b<BR/>c &amp; &lt;d&gt; &#39;e&#x27; &quot;f&quot; &bogus; & g<a href=\"x\">h</a>"), "a\nb\nc & <d> 'e' \"f\" &bogus; & gh");
        assert_eq!(html_text("あ<b>い</b><broken"), "あい");
        assert_eq!(ja_date("2026年12月1日"), chrono_like("2026-12-01T12:00:00Z"));
        assert_eq!(ja_date("Mar 21, 2006"), None);
    }

    /// Real posts, both ways (network). cargo test --lib ogp::tests::x_live -- --ignored --nocapture
    #[test]
    #[ignore]
    fn x_live() {
        // first posts; "Entering Twitter HQ" has a video (its poster is the photo), "Four more years." a photo
        let posts = [("jack", "20", false), ("biz", "21", false), ("elonmusk", "1585341984679469056", true), ("BarackObama", "266031293945503744", true)];
        for (user, id, photo) in posts {
            let url = format!("https://x.com/{user}/status/{id}");
            let p = fetch_x(&url, id).expect("embed data").post.unwrap();
            println!("embed  {id}: {} @{} {} {:?} photo={:?}", p.name, p.handle, p.created_at, p.text, p.photo);
            assert!(!p.text.is_empty() && p.created_at > 0 && p.avatar.is_some());
            assert_eq!(p.photo.is_some(), photo);
            let o = fetch_x_oembed(&url, id).expect("oembed").post.unwrap();
            println!("oembed {id}: {} @{} {} {:?}", o.name, o.handle, o.created_at, o.text);
            assert!(!o.text.is_empty() && o.created_at > 0);
        }
    }

    #[test]
    fn js_radix36_like_v8() {
        assert_eq!(js_radix36(0.0), "0");
        assert_eq!(js_radix36(35.0), "z");
        assert_eq!(js_radix36(36.5), "10.i");
        // node: (0.123).toString(36), (1e30).toString(36)
        assert_eq!(js_radix36(0.123), "0.4feornbt361");
        assert_eq!(js_radix36(1e30), "2oy99wnkl1a000000000");
        assert_eq!(js_number_string(16794000000000000000.0), "16794000000000000000");
        assert_eq!(js_number_string(4e21), "4e+21");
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

