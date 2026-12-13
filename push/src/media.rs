//! Metadata is requested on the three existing sockets, never from URLs supplied
//! by posters. The bounded in-memory cache contains no post or profile bodies.
use super::*;
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Profiles {
    entries: HashMap<String, Profile>,
    pending: HashMap<String, u64>,
}
struct Profile {
    at: u64,
    until: u64,
    name: Option<String>,
    picture: Option<String>,
}
#[derive(Clone)]
pub(super) struct Media {
    pub author: String,
    image: Option<String>,
}

fn https(s: &str) -> Option<String> {
    if s.len() > 1024 || !s.starts_with("https://") || s.chars().any(char::is_control) {
        return None;
    }
    let parsed = reqwest::Url::parse(s).ok()?;
    if parsed.port().is_some()
        || parsed.password().is_some()
        || !parsed.username().is_empty()
        || parsed.domain().is_none()
    {
        return None;
    }
    Some(parsed.to_string())
}
pub(super) fn is_image(event: &Event, s: &str) -> bool {
    if !(s.starts_with("https://") || s.starts_with("http://")) {
        return false;
    }
    let path = s
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    [".png", ".jpeg", ".jpg", ".webp", ".gif", ".heic"]
        .iter()
        .any(|e| path.ends_with(e))
        || event.tags.iter().any(|t| {
            let fields = t.as_slice();
            fields[0] == "imeta"
                && fields.iter().any(|v| v.strip_prefix("url ") == Some(s))
                && fields.iter().any(|v| v.starts_with("m image/"))
        })
}
impl Media {
    pub fn new(event: &Event) -> Option<Self> {
        if event.tags.iter().any(|t| {
            matches!(t.as_slice()[0].as_str(), "content-warning" | "nsfw")
                || (t.as_slice()[0] == "t"
                    && t.as_slice()
                        .get(1)
                        .is_some_and(|k| k.eq_ignore_ascii_case("nsfw")))
        }) {
            return None;
        }
        let image = matches!(event.kind.as_u16(), 1 | 42)
            .then(|| {
                event
                    .content
                    .split_whitespace()
                    .filter(|s| is_image(event, s))
                    .find_map(https)
            })
            .flatten();
        Some(Self {
            author: event.pubkey.to_hex(),
            image,
        })
    }
    pub fn attach(&self, profiles: &Profiles, payload: &mut Value) {
        let profile = profiles
            .entries
            .get(&self.author)
            .filter(|p| p.until > now());
        let avatar = profile.and_then(|p| p.picture.as_deref());
        if self.image.is_none() && avatar.is_none() {
            return;
        }
        let mut rich = payload.clone();
        rich["aps"]["alert"] = json!({"title":"のすにゃ","body":payload["aps"]["alert"]});
        rich["aps"]["mutable-content"] = json!(1);
        rich["media"] = json!({"author":self.author,"name":profile.and_then(|p|p.name.as_deref()),"avatar":avatar,"image":self.image});
        if rich.to_string().len() <= 4096 {
            *payload = rich;
        }
    }
}
impl Profiles {
    pub fn name(&self, author: &str) -> Option<String> {
        self.entries
            .get(author)
            .filter(|p| p.until > now())?
            .name
            .clone()
    }
    pub fn request(&mut self, pk: &str) -> bool {
        let time = now();
        if self.entries.get(pk).is_some_and(|p| p.until > time)
            || self.pending.get(pk).is_some_and(|t| *t > time)
        {
            return false;
        }
        self.pending.retain(|_, until| *until > time);
        if self.pending.len() >= 512 {
            return false;
        }
        self.pending.insert(pk.to_owned(), time + 15);
        true
    }
    pub fn accept(&mut self, event: &Event, watched: bool) {
        let pk = event.pubkey.to_hex();
        let at = event.created_at.as_secs();
        let time = now();
        if !watched && self.pending.get(&pk).is_none_or(|t| *t <= time) {
            return;
        }
        if self
            .entries
            .get(&pk)
            .is_some_and(|p| p.at >= at && p.until > time)
        {
            return;
        }
        let Ok(meta) = serde_json::from_str::<Value>(&event.content) else {
            return;
        };
        let name = ["display_name", "name"]
            .iter()
            .filter_map(|k| meta[*k].as_str())
            .map(str::trim)
            .find(|s| !s.is_empty())
            .map(|s| s.chars().filter(|c| !c.is_control()).take(50).collect());
        let picture = meta["picture"].as_str().and_then(https);
        if self.entries.len() >= 2048 {
            self.entries.retain(|_, p| p.until > time);
            if self.entries.len() >= 2048 {
                self.entries.clear();
            }
        }
        self.entries.insert(
            pk,
            Profile {
                at,
                until: time + 1800,
                name,
                picture,
            },
        );
    }
    pub fn cached(&self, pk: &str) -> bool {
        self.entries.get(pk).is_some_and(|p| p.until > now())
    }
}
