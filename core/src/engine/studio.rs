//! Studio scores are ordinary sfx-song v1 tracks. A fork pins its signed parent
//! inside the score, so replacing a coordinate cannot change an existing mix.
use super::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

const KIND: u16 = 30078;
const LIMIT: usize = 100_000;
#[derive(uniffi::Record)]
pub struct StudioVersion {
    pub id: String,
    pub owner: String,
    pub author: String,
    pub identifier: String,
    pub title: String,
    pub score: String,
    pub signed: String,
    pub count: u32,
    pub allowed: bool,
    pub address: String,
}
fn identifier(e: &Event) -> Option<String> {
    let d = e.tags.iter().find_map(|t| {
        let a = t.as_slice();
        (a.first()?.as_str() == "d")
            .then(|| a.get(1).cloned())
            .flatten()
    })?;
    (e.kind.as_u16() == KIND
        && d.starts_with("sfx-song/")
        && (10..=128).contains(&d.len())
        && !d.chars().any(char::is_control))
    .then_some(d)
}
fn valid(v: &Value) -> bool {
    let Some(ts) = v["tracks"].as_array() else {
        return false;
    };
    v["version"] == 1
        && v["title"].as_str().is_some_and(|s| {
            !s.trim().is_empty() && s.chars().count() <= 64 && !s.chars().any(char::is_control)
        })
        && v["bpm"].as_u64().is_some_and(|n| (40..=300).contains(&n))
        && (1..=4).contains(&ts.len())
        && ts.iter().all(|t| {
            let mut beats = 0.;
            matches!(
                t["wave"].as_str(),
                Some("square" | "sawtooth" | "sine" | "triangle" | "noise")
            ) && t["volume"]
                .as_f64()
                .is_some_and(|x| (0.01..=0.3).contains(&x))
                && t["steps"].as_array().is_some_and(|s| {
                    !s.is_empty()
                        && s.len() <= 1024
                        && s.iter().all(|p| {
                            let Some(b) = p[1].as_f64() else { return false };
                            beats += b;
                            p.as_array().is_some_and(|a| a.len() == 2)
                                && (0.25..=32.).contains(&b)
                                && (b * 4.).fract() == 0.
                                && beats <= 256.
                                && (p[0] == 0
                                    || p[0].as_str().is_some_and(|s| {
                                        s.len() <= 3
                                            && crate::song::frequency(&p[0])
                                                .is_some_and(|hz| (32.7..=7903.).contains(&hz))
                                    }))
                        })
                })
        })
}
fn extends(parent: &Value, child: &Value) -> bool {
    let (Some(p), Some(c)) = (parent["tracks"].as_array(), child["tracks"].as_array()) else {
        return false;
    };
    parent["bpm"] == child["bpm"] && c.len() > p.len() && c.starts_with(p)
}
fn chain(e: Event) -> Option<Vec<(Event, Value)>> {
    let mut out = vec![];
    let mut next = Some(e);
    while let Some(ev) = next.take() {
        if out.len() >= 4 || ev.as_json().len() > LIMIT {
            return None;
        }
        ev.verify().ok()?;
        identifier(&ev)?;
        let body: Value = serde_json::from_str(&ev.content).ok()?;
        if !valid(&body) || out.last().is_some_and(|(_, c)| !extends(&body, c)) {
            return None;
        }
        if let Some(p) = body.get("parent") {
            next = Some(Event::from_json(p.as_str()?).ok()?)
        } else if !out.is_empty() && body["collab"] != true {
            return None;
        }
        out.push((ev, body));
    }
    out.reverse();
    Some(out)
}
fn filter(pk: &str, d: &str) -> Value {
    json!({"kinds":[KIND],"authors":[pk],"#d":[d],"limit":1})
}
// Require an actual signed result and EOSE, not just completion of a cache request.
async fn latest(url: String, pk: String, d: String) -> Option<Event> {
    let (mut ws, _) = crate::tls::connect_ws(&url).await.ok()?;
    ws.send(Message::text(
        json!(["REQ", "studio", filter(&pk, &d)]).to_string(),
    ))
    .await
    .ok()?;
    let mut events = vec![];
    for _ in 0..8 {
        let Message::Text(s) = ws.next().await?.ok()? else {
            continue;
        };
        if s.len() > 128_000 {
            return None;
        }
        let v: Value = serde_json::from_str(&s).ok()?;
        if v[1] != "studio" {
            continue;
        }
        if v[0] == "EOSE" {
            return newest(events);
        }
        if v[0] == "EVENT" {
            let e = Event::from_json(v[2].to_string()).ok()?;
            if e.pubkey.to_hex() == pk && identifier(&e).as_ref() == Some(&d) && e.verify().is_ok()
            {
                events.push(e)
            }
        }
    }
    None
}
fn newest(events: Vec<Event>) -> Option<Event> {
    events
        .into_iter()
        .max_by_key(|e| (e.created_at, std::cmp::Reverse(e.id)))
}
fn invalid() -> NosnyaError {
    NosnyaError::Msg("Invalid or stale song".into())
}
impl Engine {
    fn cached_score(&self, pk: &str, d: &str) -> Option<Event> {
        let n = self.store.feed(&filter(pk, d), 1, None).ok()?.pop()?;
        let e = Event::from_json(self.store.event_json(&n.id)?).ok()?;
        (e.pubkey.to_hex() == pk && identifier(&e).as_deref() == Some(d) && e.verify().is_ok())
            .then_some(e)
    }
    fn confirmed_score(&self, pk: &str, d: &str) -> Option<Event> {
        let queries = self
            .pool
            .urls()
            .into_iter()
            .take(8)
            .map(|url| latest(url, pk.into(), d.into()))
            .collect::<Vec<_>>();
        let events = self.rt.block_on(async {
            futures_util::future::join_all(
                queries
                    .into_iter()
                    .map(|q| tokio::time::timeout(Duration::from_secs(5), q)),
            )
            .await
            .into_iter()
            .filter_map(|r| r.ok().flatten())
            .collect::<Vec<_>>()
        });
        let confirmed = newest(events)?;
        if self.is_deleted(&confirmed.id.to_hex(), pk)
            || self.cached_score(pk, d).is_some_and(|cached| {
                (cached.created_at, std::cmp::Reverse(cached.id))
                    > (confirmed.created_at, std::cmp::Reverse(confirmed.id))
            })
        {
            return None;
        }
        Some(confirmed)
    }
    fn version(&self, e: &Event, v: &Value) -> Option<StudioVersion> {
        let pk = e.pubkey.to_hex();
        let d = identifier(e)?;
        let title = v["title"].as_str()?;
        if self.is_deleted(&e.id.to_hex(), &pk) || self.mutes().hides(&pk, title) {
            return None;
        }
        let coord = Coordinate::new(Kind::Custom(KIND), e.pubkey).identifier(d.clone());
        let address = Nip19Coordinate::new(coord, Vec::<RelayUrl>::new())
            .to_bech32()
            .ok()?;
        let mut body = v.clone();
        body.as_object_mut()?.remove("parent");
        Some(StudioVersion {
            id: e.id.to_hex(),
            author: self.name_of(&pk),
            owner: pk,
            identifier: d,
            title: title.into(),
            score: body.to_string(),
            signed: e.as_json(),
            count: v["tracks"].as_array()?.len() as u32,
            allowed: v["collab"] == true,
            address,
        })
    }
}
#[uniffi::export]
impl Engine {
    pub fn request_scores(&self) {
        let mut filters = vec![json!({"kinds":[KIND],"#t":["sfx-song"],"limit":100}).to_string()];
        if let Some(pk) = self.my_pubkey() {
            filters.push(json!({"kinds":[KIND],"authors":[pk],"limit":100}).to_string())
        }
        self.pool.request_once("studio", &filters);
    }
    pub fn score_ids(&self) -> Vec<String> {
        let mut seen = std::collections::HashSet::new();
        let mut rows = self
            .store
            .feed(&json!({"kinds":[KIND],"#t":["sfx-song"]}), 100, None)
            .unwrap_or_default();
        if let Some(pk) = self.my_pubkey() {
            rows.extend(
                self.store
                    .feed(&json!({"kinds":[KIND],"authors":[pk]}), 100, None)
                    .unwrap_or_default(),
            )
        }
        rows.sort_by_key(|n| (std::cmp::Reverse(n.created_at), n.id.clone()));
        rows.into_iter()
            .filter_map(|n| {
                let d = song_identifier(&n)?;
                seen.insert((n.pubkey, d)).then_some(n.id)
            })
            .collect()
    }
    pub fn score_history(&self, id: String) -> Vec<StudioVersion> {
        let Some(parts) = self
            .store
            .event_json(&id)
            .and_then(|s| Event::from_json(s).ok())
            .and_then(chain)
        else {
            return vec![];
        };
        parts
            .iter()
            .map(|(e, v)| self.version(e, v))
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default()
    }
    pub fn score_open(&self, owner: String, identifier: String) -> bool {
        self.cached_score(&owner, &identifier)
            .and_then(chain)
            .is_some_and(|p| {
                p.len() == 1
                    && p[0].1["collab"] == true
                    && !self.is_deleted(&p[0].0.id.to_hex(), &owner)
            })
    }
    pub fn publish_score(
        &self,
        owner: String,
        d: String,
        previous: Option<String>,
        score: String,
        parent: Option<String>,
    ) -> Result<String, NosnyaError> {
        let signer = self.keys.lock().unwrap().clone().ok_or_else(invalid)?;
        if signer.pubkey().to_hex() != owner
            || !d.starts_with("sfx-song/")
            || !(10..=128).contains(&d.len())
            || d.chars().any(char::is_control)
            || score.len() > LIMIT
        {
            return Err(invalid());
        }
        let mut body: Value = serde_json::from_str(&score).map_err(|_| invalid())?;
        if !valid(&body) || body.get("parent").is_some() {
            return Err(invalid());
        }
        if let Some(old) = previous {
            let ev = self.confirmed_score(&owner, &d).ok_or_else(invalid)?;
            if ev.id.to_hex() != old || chain(ev.clone()).is_none() {
                return Err(invalid());
            }
            let prior: Value = serde_json::from_str(&ev.content).map_err(|_| invalid())?;
            if prior["parent"].as_str() != parent.as_deref() {
                return Err(invalid());
            }
        } else if self.cached_score(&owner, &d).is_some() {
            return Err(invalid());
        }
        if let Some(raw) = parent {
            if raw.len() > LIMIT {
                return Err(invalid());
            }
            let parts =
                chain(Event::from_json(&raw).map_err(|_| invalid())?).ok_or_else(invalid)?;
            let (root, base) = &parts[0];
            let pk = root.pubkey.to_hex();
            let root_d = identifier(root).ok_or_else(invalid)?;
            if base["collab"] != true
                || !extends(&parts.last().ok_or_else(invalid)?.1, &body)
                || parts.iter().any(|(e, _)| {
                    self.is_deleted(&e.id.to_hex(), &e.pubkey.to_hex())
                        || (e.pubkey.to_hex() == owner && identifier(e).as_ref() == Some(&d))
                })
            {
                return Err(invalid());
            }
            let now = chain(self.confirmed_score(&pk, &root_d).ok_or_else(invalid)?)
                .ok_or_else(invalid)?;
            if now.len() != 1 || now[0].1["collab"] != true {
                return Err(invalid());
            }
            body["parent"] = json!(raw);
            body["collab"] = json!(false);
        }
        let text = body.to_string();
        if json!(text).to_string().len() > LIMIT - 1500 || self.my_pubkey().as_ref() != Some(&owner)
        {
            return Err(invalid());
        }
        let b = EventBuilder::new(Kind::Custom(KIND), text)
            .custom_created_at(self.next_replaceable_at(KIND.into()))
            .tags([Tag::parse(["d", &d])?, Tag::parse(["t", "sfx-song"])?]);
        self.sign_publish_now(b, &signer)
    }
}
#[uniffi::export]
pub fn audition_score(score: String) -> Option<Arc<crate::song::SongAudio>> {
    crate::song::parse(&score, "", String::new(), false).audio
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_rejects_lossy_edits_and_oversized_tracks() {
        let voice = json!({"wave":"square","volume":0.15,"steps":[["C4",0.25],[0,3.75]]});
        let mut score = json!({"version":1,"title":"test","bpm":120,"tracks":[voice.clone()]});
        assert!(valid(&score));
        for invalid in [json!(0), json!(0.125), json!(33), json!(-1)] {
            score["tracks"][0]["steps"][0][1] = invalid;
            assert!(!valid(&score));
        }
        score["tracks"] = json!(vec![voice; 5]);
        assert!(!valid(&score));
        score["tracks"] = json!([{"wave":"square","volume":0.15,"steps":vec![[0,32];9]}]);
        assert!(!valid(&score));
    }
}
