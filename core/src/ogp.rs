//! Link previews (Open Graph). Fetches at most the first 256 KB of a page,
//! extracts og:title / og:description / og:image (falling back to <title>
//! and twitter:image), and caches results in a small bounded map.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LinkPreview {
    pub url: String,
    pub title: String,
    pub description: String,
    pub image: Option<String>,
    pub site: String,
}

const MAX_BYTES: u64 = 256 * 1024;
const CACHE_MAX: usize = 500;

#[derive(Clone)]
enum Entry {
    Loading,
    Done(Option<LinkPreview>),
}

#[derive(Clone, Default)]
pub struct Ogp {
    cache: Arc<Mutex<HashMap<String, Entry>>>,
    permits: Option<Arc<tokio::sync::Semaphore>>,
}

impl Ogp {
    pub fn new() -> Self {
        Self { cache: Default::default(), permits: Some(Arc::new(tokio::sync::Semaphore::new(4))) }
    }

    /// Cached result, if any. `None` = not fetched yet (or still loading).
    pub fn get(&self, url: &str) -> Option<Option<LinkPreview>> {
        match self.cache.lock().unwrap().get(url) {
            Some(Entry::Done(p)) => Some(p.clone()),
            _ => None,
        }
    }

    /// Start fetching in the background; `done` is called when it finishes.
    pub fn request(&self, rt: &tokio::runtime::Handle, url: &str, done: impl Fn() + Send + 'static) {
        {
            let mut c = self.cache.lock().unwrap();
            if c.contains_key(url) {
                return;
            }
            if c.len() >= CACHE_MAX {
                c.retain(|_, e| matches!(e, Entry::Loading));
            }
            c.insert(url.to_string(), Entry::Loading);
        }
        let cache = self.cache.clone();
        let permits = self.permits.clone();
        let url = url.to_string();
        rt.spawn(async move {
            let _p = match &permits {
                Some(s) => s.clone().acquire_owned().await.ok(),
                None => None,
            };
            let u = url.clone();
            let r = tokio::task::spawn_blocking(move || fetch(&u)).await.ok().flatten();
            cache.lock().unwrap().insert(url, Entry::Done(r));
            done();
        });
    }
}

fn fetch(url: &str) -> Option<LinkPreview> {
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
    let head_end = html.find("</head>").unwrap_or(html.len().min(MAX_BYTES as usize));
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
