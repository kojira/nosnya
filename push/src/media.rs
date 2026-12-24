//! Metadata is requested on the three existing sockets, never from URLs supplied
//! by posters. The bounded in-memory cache contains no post or profile bodies.
use super::*;
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Profiles {
    clock: clock::Clock,
    entries: HashMap<String, Profile>,
    pending: HashMap<String, u64>,
}
const TTL: u64 = 24 * 60 * 60;
const CAPACITY: usize = 2048;
struct Profile {
    id: String,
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
            .filter(|p| p.until > profiles.clock.now());
        let avatar = profile.and_then(|p| p.picture.as_deref());
        if self.image.is_none() && avatar.is_none() {
            return;
        }
        let mut rich = payload.clone();
        // Reactions already have a sender title and an emoji-only body. Preserve
        // both if the extension times out and reuse that title as INPerson.name.
        if payload["aps"]["alert"].is_string() {
            rich["aps"]["alert"] = json!({"title":"のすにゃ","body":payload["aps"]["alert"]});
        }
        rich["aps"]["mutable-content"] = json!(1);
        rich["media"] = json!({"author":self.author,"name":payload["aps"]["alert"]["title"].as_str().or_else(|| profile.and_then(|p|p.name.as_deref())),"avatar":avatar,"image":self.image});
        if rich.to_string().len() <= 4096 {
            *payload = rich;
        }
    }
}
impl Profiles {
    pub fn new(clock: clock::Clock) -> Self {
        Self {
            clock,
            ..Default::default()
        }
    }
    pub fn name(&self, author: &str) -> Option<String> {
        self.entries
            .get(author)
            .filter(|p| p.until > self.clock.now())?
            .name
            .clone()
    }
    pub fn request(&mut self, pk: &str) -> bool {
        let time = self.clock.now();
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
        let time = self.clock.now();
        if !watched && !self.cached(&pk) && self.pending.get(&pk).is_none_or(|t| *t <= time) {
            return;
        }
        let id = event.id.to_hex();
        // NIP-01 replaceable tie-break: lowest event ID wins. Repeated
        // deliveries do not extend the cache lifetime.
        if self
            .entries
            .get(&pk)
            .is_some_and(|p| p.until > time && (p.at > at || (p.at == at && p.id <= id)))
        {
            return;
        }
        let Ok(meta) = serde_json::from_str::<Value>(&event.content) else {
            return;
        };
        if !meta.is_object() {
            return;
        }
        let name = ["display_name", "name"]
            .iter()
            .filter_map(|k| meta[*k].as_str())
            .map(|s| {
                s.trim()
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(50)
                    .collect::<String>()
            })
            .find(|s| !s.trim().is_empty());
        let picture = meta["picture"].as_str().and_then(https);
        if !self.entries.contains_key(&pk) && self.entries.len() >= CAPACITY {
            self.expire(time);
            if self.entries.len() >= CAPACITY {
                if let Some(key) = self
                    .entries
                    .iter()
                    .min_by_key(|(_, p)| p.until)
                    .map(|(key, _)| key.clone())
                {
                    self.entries.remove(&key);
                }
            }
        }
        self.entries.insert(
            pk,
            Profile {
                at,
                id,
                until: time + TTL,
                name,
                picture,
            },
        );
    }
    pub fn expire(&mut self, time: u64) {
        self.entries.retain(|_, p| p.until > time);
        self.pending.retain(|_, until| *until > time);
    }
    pub fn cached(&self, pk: &str) -> bool {
        self.entries
            .get(pk)
            .is_some_and(|p| p.until > self.clock.now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nostr::prelude::{EventBuilder, FinalizeEvent, Kind, Timestamp};
    fn now() -> u64 {
        Timestamp::now().as_secs()
    }
    #[test]
    fn signed_profiles_refresh_without_extending_stale_entries() {
        let (tx, _) = mpsc::channel(1);
        let app = App::new(Connection::open_in_memory().unwrap(), Keys::generate(), tx).unwrap();
        let actor = Keys::generate();
        let pk = actor.public_key().to_hex();
        let at = now() - 30;
        let event = |name: &str, ts| {
            EventBuilder::new(
                Kind::Metadata,
                json!({"name":name,"picture":format!("https://example.invalid/{name}.png")})
                    .to_string(),
            )
            .custom_created_at(Timestamp::from(ts))
            .finalize(&actor)
            .unwrap()
        };
        assert!(app.profiles.lock().unwrap().request(&pk));
        let first = event("first", at);
        let start = now();
        app.receive(first.clone()).unwrap();
        {
            let mut cache = app.profiles.lock().unwrap();
            cache.pending.clear();
            let until = cache.entries[&pk].until;
            assert!((start + 86400..=now() + 86400).contains(&until));
            assert!(!cache.request(&pk));
        }
        app.receive(event("new", at + 1)).unwrap();
        app.receive(first).unwrap();
        let mut tampered = event("forged", at + 2);
        tampered.content = "{}".into();
        app.receive(tampered).unwrap();
        let mut cache = app.profiles.lock().unwrap();
        assert_eq!(cache.name(&pk).as_deref(), Some("new"));
        assert_eq!(
            cache.entries[&pk].picture.as_deref(),
            Some("https://example.invalid/new.png")
        );
        let end = cache.entries[&pk].until;
        cache.expire(end - 1);
        assert!(cache.cached(&pk));
        cache.expire(end);
        assert!(cache.request(&pk));
    }

    #[test]
    fn full_cache_removes_expired_then_nearest_deadline_only() {
        let mut p = Profiles::default();
        let time = now();
        for i in 0..CAPACITY {
            p.entries.insert(
                i.to_string(),
                Profile {
                    id: String::new(),
                    at: time,
                    until: time + i as u64 * 60,
                    name: None,
                    picture: None,
                },
            );
        }
        let actor = Keys::generate();
        let insert = |who: &Keys, t| {
            EventBuilder::new(Kind::Metadata, "{}")
                .custom_created_at(Timestamp::from(t))
                .finalize(who)
                .unwrap()
        };
        p.accept(&insert(&actor, time), true);
        assert_eq!(p.entries.len(), 2048);
        assert!(!p.entries.contains_key("0"));
        assert!(p.entries.contains_key("1"));
        p.accept(&insert(&actor, time + 1), true);
        assert_eq!(p.entries.len(), 2048);
        p.accept(&insert(&Keys::generate(), time), true);
        assert_eq!(p.entries.len(), 2048);
        assert!(!p.entries.contains_key("1"));
        assert!(p.entries.contains_key("2"));
    }
}
