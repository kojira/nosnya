//! Studio scores are ordinary sfx-song v1 tracks. A fork pins its signed parent
//! inside the score, so replacing a coordinate cannot change an existing mix.
use super::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

const KIND: u16 = 30078;
const LIMIT: usize = 100_000;
const MAX_SCENES: usize = 8;
/// A drawing shown from the start of `bar` (0-based) until the next scene.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct SceneLink {
    pub art: String,
    pub bar: u32,
}
/// A scene of a published song. `available` is false when the pinned drawing
/// version cannot be shown; another version is never substituted.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct SongScene {
    pub art: String,
    pub bar: u32,
    pub available: bool,
}
#[derive(uniffi::Record)]
pub struct StudioVersion {
    pub id: String,
    pub owner: String,
    pub author: String,
    pub created_at: u64,
    pub identifier: String,
    pub title: String,
    pub score: String,
    pub signed: String,
    pub count: u32,
    pub allowed: bool,
    pub address: String,
    /// normalized `t` tags of this version, without the `sfx-song` marker
    pub tags: Vec<String>,
}
fn identifier(e: &Event) -> Option<String> {
    let d = event_d(e)?;
    (e.kind.as_u16() == KIND
        && d.starts_with("sfx-song/")
        && (10..=128).contains(&d.len())
        && !d.chars().any(char::is_control))
    .then_some(d)
}
fn event_d(e: &Event) -> Option<String> {
    e.tags.iter().find_map(|t| {
        let a = t.as_slice();
        (a.first()?.as_str() == "d")
            .then(|| a.get(1).cloned())
            .flatten()
    })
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
            // Both four and three subdivisions must land on integer ticks.
            let mut ticks = 0_u32;
            matches!(
                t["wave"].as_str(),
                Some("square" | "sawtooth" | "sine" | "triangle" | "noise")
            ) && t["volume"]
                .as_f64()
                .is_some_and(|x| (0.01..=0.3).contains(&x))
                && t["steps"].as_array().is_some_and(|s| {
                    !s.is_empty()
                        && s.len() <= 3072
                        && s.iter().all(|p| {
                            let Some(b) = p[1].as_f64() else { return false };
                            let scaled = b * 12.;
                            let n = scaled.round();
                            if !(1.0..=384.).contains(&n) || (scaled - n).abs() > 1e-9 {
                                return false;
                            }
                            ticks += n as u32;
                            p.as_array().is_some_and(|a| a.len() == 2)
                                && ticks <= 3072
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
/// Whole bars covered by the longest track (valid() guarantees integer ticks).
fn bars(v: &Value) -> u32 {
    let ticks = v["tracks"].as_array().into_iter().flatten().map(|t| {
        t["steps"].as_array().into_iter().flatten().map(|p| (p[1].as_f64().unwrap_or(0.) * 12.).round() as u32).sum::<u32>()
    });
    ticks.max().unwrap_or(0).div_ceil(48)
}
/// `["scene", <drawing event id>, <31892 address>, <bar>]` in strictly increasing bar order.
fn scene_tags(e: &Event, bars: u32) -> Option<Vec<(String, String, u32)>> {
    let mut out: Vec<(String, String, u32)> = vec![];
    for a in e.tags.iter().map(|t| t.as_slice()).filter(|a| a[0] == "scene") {
        let [_, id, address, bar] = a else { return None };
        let n: u32 = bar.parse().ok()?;
        if id.len() != 64
            || EventId::from_hex(id).is_err()
            || n.to_string() != *bar
            || n >= bars
            || out.last().is_some_and(|l| l.2 >= n)
            || out.len() >= MAX_SCENES
        {
            return None;
        }
        out.push((id.clone(), address.clone(), n));
    }
    Some(out)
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
async fn latest(url: String, pk: String, d: String, kind: u16) -> Option<Event> {
    let (mut ws, _) = crate::tls::connect_ws(&url).await.ok()?;
    ws.send(Message::text(
        json!(["REQ", "studio", {"kinds":[kind],"authors":[pk],"#d":[d],"limit":1}]).to_string(),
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
            if e.pubkey.to_hex() == pk
                && e.kind.as_u16() == kind
                && event_d(&e).as_ref() == Some(&d)
                && e.verify().is_ok()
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
        self.confirmed_version(pk, d, KIND)
    }
    fn confirmed_version(&self, pk: &str, d: &str, kind: u16) -> Option<Event> {
        let queries = self
            .pool
            .urls()
            .into_iter()
            .take(8)
            .map(|url| latest(url, pk.into(), d.into(), kind))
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
            || (kind == KIND
                && self.cached_score(pk, d).is_some_and(|cached| {
                    (cached.created_at, std::cmp::Reverse(cached.id))
                        > (confirmed.created_at, std::cmp::Reverse(confirmed.id))
                }))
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
            created_at: e.created_at.as_secs(),
            owner: pk,
            identifier: d,
            title: title.into(),
            score: body.to_string(),
            signed: e.as_json(),
            count: v["tracks"].as_array()?.len() as u32,
            allowed: v["collab"] == true,
            address,
            tags: work_tags(&e.tags.iter().map(|t| t.as_slice().to_vec()).collect::<Vec<_>>(), "sfx-song"),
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
        self.publish_score_with_art(owner, d, previous, score, parent, None)
    }
    pub fn publish_score_with_art(
        &self,
        owner: String,
        d: String,
        previous: Option<String>,
        score: String,
        parent: Option<String>,
        art: Option<String>,
    ) -> Result<String, NosnyaError> {
        let scenes = art.map(|art| SceneLink { art, bar: 0 }).into_iter().collect();
        self.publish_score_with_scenes(owner, d, previous, score, parent, scenes, vec![])
    }
    /// Each scene pins one drawing version. The first one is also written as the
    /// single-art `mix` tag so earlier app versions still show it. `tags` become
    /// normalized `t` tags next to the `sfx-song` marker.
    #[allow(clippy::too_many_arguments)]
    pub fn publish_score_with_scenes(
        &self,
        owner: String,
        d: String,
        previous: Option<String>,
        score: String,
        parent: Option<String>,
        mut scenes: Vec<SceneLink>,
        tags: Vec<String>,
    ) -> Result<String, NosnyaError> {
        let words = creative_tags(tags.iter().map(String::as_str).filter(|w| !w.trim_start_matches('#').eq_ignore_ascii_case("sfx-song")));
        scenes.sort_by_key(|s| s.bar);
        if scenes.len() > MAX_SCENES || scenes.windows(2).any(|w| w[0].bar == w[1].bar) {
            return Err(invalid());
        }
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
        if !valid(&body) || body.get("parent").is_some() || scenes.last().is_some_and(|s| s.bar >= bars(&body)) {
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
        let mut tags = vec![Tag::parse(["d", &d])?, Tag::parse(["t", "sfx-song"])?];
        for word in words {
            tags.push(Tag::hashtag(word));
        }
        for (i, scene) in scenes.into_iter().enumerate() {
            let mut link = self.art_mix_tag(scene.art, &owner)?;
            if i == 0 {
                tags.push(Tag::parse(link.clone())?);
            }
            link[0] = "scene".into();
            link.push(scene.bar.to_string());
            tags.push(Tag::parse(link)?);
        }
        let b = EventBuilder::new(Kind::Custom(KIND), text)
            .custom_created_at(self.next_replaceable_at(KIND.into()))
            .tags(tags);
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
    fn mixed_grids_have_exact_bar_boundaries() {
        let mut v = json!({"version":1,"title":"mix","bpm":120,"tracks":[
            {"wave":"square","volume":0.15,"steps":vec![json!([0, 1. / 3.]); 768]}]});
        assert!(valid(&v));
        v["tracks"][0]["steps"][0][1] = json!(5./12.);
        assert!(!valid(&v));
        v["tracks"][0]["steps"] = json!([["C4",0.25],[0,1./12.],["G4",1./3.],[0,10./3.]]);
        assert!(valid(&v));
        v["tracks"][0]["steps"][1][1] = json!(0.083);
        assert!(!valid(&v));
    }

    #[test]
    fn creative_tags_are_normalized_and_capped() {
        assert_eq!(normalize_creative_tags("#Cat  cat\u{3000}#ネコ ## Dog".into()), ["cat", "ネコ", "dog"]);
        let many = (0..12).map(|i| format!("t{i}")).collect::<Vec<_>>().join(" ");
        assert_eq!(normalize_creative_tags(many).len(), 10);
        assert!(normalize_creative_tags("x".repeat(65)).is_empty());
        let tags = vec![vec!["t".into(), "sfx-song".into()], vec!["t".into(), "Piano".into()], vec!["d".into(), "x".into()]];
        assert_eq!(work_tags(&tags, "sfx-song"), ["piano"]);
        assert_eq!(work_tags(&[], "sfx-song"), Vec::<String>::new());
    }

    #[test]
    fn scene_tags_need_ordered_bars_inside_the_song() {
        let keys = Keys::generate();
        let id = "a".repeat(64);
        let sign = |bars: &[&str]| {
            let tags = bars.iter().map(|b| Tag::parse(["scene", &id, "31892:x:y", b]).unwrap());
            EventBuilder::new(Kind::Custom(KIND), "").tags(tags).finalize(&keys).unwrap()
        };
        assert_eq!(scene_tags(&sign(&["0", "2"]), 3).unwrap().iter().map(|s| s.2).collect::<Vec<_>>(), [0, 2]);
        for bad in [&["2", "0"][..], &["1", "1"], &["3"], &["01"], &["-1"]] {
            assert!(scene_tags(&sign(bad), 3).is_none(), "{bad:?}");
        }
        assert!(scene_tags(&sign(&["0", "1", "2", "3", "4", "5", "6", "7", "8"]), 64).is_none());
        let song = json!({"version":1,"title":"t","bpm":120,"tracks":[{"wave":"sine","volume":0.1,"steps":[["C4",4],[0,1./3.]]}]});
        assert_eq!(bars(&song), 2);
    }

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

// A link pins one exact version. A missing version is never resolved by substituting
// another event at its coordinate. The new side stays a standalone v1 work.
fn link_tag(id: String, address: String) -> Vec<String> {
    vec!["mix".into(), id, address]
}
impl Engine {
    fn pinned_event(&self, id: &str) -> Option<Event> {
        if id.len() != 64 {
            return None;
        }
        let ev = Event::from_json(self.store.event_json(id)?).ok()?;
        if ev.id.to_hex() != id || self.is_deleted(id, &ev.pubkey.to_hex()) {
            return None;
        }
        ev.verify().ok()?;
        Some(ev)
    }
    pub(super) fn song_mix_tag(&self, id: String) -> Result<Vec<String>, NosnyaError> {
        let parts = self.score_history(id.clone());
        let root = parts.first().filter(|r| r.allowed).ok_or_else(invalid)?;
        let song = parts.last().ok_or_else(invalid)?;
        let now = self
            .confirmed_score(&root.owner, &root.identifier)
            .and_then(chain)
            .ok_or_else(invalid)?;
        if now.len() != 1 || now[0].1["collab"] != true {
            return Err(invalid());
        }
        Ok(link_tag(
            id,
            format!("{KIND}:{}:{}", song.owner, song.identifier),
        ))
    }
    /// The pinned drawing is shown and its family allowed the song author when the song was signed.
    fn art_linked(&self, song: &Event, source: &str, address: &str) -> bool {
        let Some(r) = self.pinned_drawing(source.to_string()) else { return false };
        if r.address != address {
            return false;
        }
        let root = if r.root.is_empty() { &r.address } else { &r.root };
        let Some((pk, _)) = split_draw_address(root) else { return false };
        let h = self.collab_history(root);
        h.iter()
            .rev()
            .find(|(at, _)| *at <= song.created_at.as_secs())
            .or(h.first())
            .is_some_and(|(_, setting)| self.permits(setting, &pk, &song.pubkey.to_hex()))
    }
    fn art_mix_tag(&self, id: String, owner: &str) -> Result<Vec<String>, NosnyaError> {
        let r = self.pinned_drawing(id.clone()).ok_or_else(invalid)?;
        let root = if r.root.is_empty() {
            &r.address
        } else {
            &r.root
        };
        let (pk, d) = split_draw_address(root).ok_or_else(invalid)?;
        let current = self
            .confirmed_version(&pk, &d, KIND_DRAW_COLLAB)
            .ok_or_else(invalid)?;
        let setting = current
            .tags
            .iter()
            .map(|t| t.as_slice())
            .find(|a| a[0] == "collab")
            .and_then(|a| a.get(1))
            .ok_or_else(invalid)?;
        if !self.may_add(root, owner)
            || !self.permits(setting, &pk, owner)
            || current.created_at.as_secs() < self.collab_of(root).1
        {
            return Err(invalid());
        }
        Ok(link_tag(id, r.address))
    }
}
#[uniffi::export]
impl Engine {
    pub fn pinned_drawing(&self, id: String) -> Option<DrawingRow> {
        let e = self.pinned_event(&id)?;
        if e.kind.as_u16() != KIND_DRAWING {
            return None;
        }
        let r = self.drawing_at(&format!(
            "{KIND_DRAWING}:{}:{}",
            e.pubkey.to_hex(),
            event_d(&e)?
        ))?;
        if r.id != id {
            return None;
        }
        let path = self.drawing_path(r.address.clone());
        let root = path.first()?;
        if !root.parent.is_empty()
            || !root.root.is_empty()
            || path.iter().any(|p| {
                (!p.parent.is_empty() && p.root != root.address)
                    || !self.addition_allowed(p)
                    || self.pinned_event(&p.id).is_none()
                    || self
                        .mutes()
                        .hides(&p.pubkey, &format!("{} {}", p.title, p.summary))
            })
        {
            return None;
        }
        Some(r)
    }
    pub fn mix_source(&self, id: String) -> Option<String> {
        let ev = self.pinned_event(&id)?;
        let mut tags = ev
            .tags
            .iter()
            .map(|t| t.as_slice())
            .filter(|a| a[0] == "mix");
        let [_, source, address] = tags.next()? else {
            return None;
        };
        if tags.next().is_some() {
            return None;
        }
        match ev.kind.as_u16() {
            KIND_DRAWING => {
                self.pinned_drawing(id)?;
                let history = self.score_history(source.clone());
                let song = history.last()?;
                if !history.first()?.allowed
                    || format!("{KIND}:{}:{}", song.owner, song.identifier) != *address
                {
                    return None;
                }
            }
            KIND => {
                self.score_history(id).last()?;
                if !self.art_linked(&ev, source, address) {
                    return None;
                }
            }
            _ => return None,
        }
        Some(source.clone())
    }
    /// Scenes of a song in bar order. A song with only the earlier single-art
    /// link is one scene from the first bar.
    pub fn score_scenes(&self, id: String) -> Vec<SongScene> {
        let Some(ev) = self.pinned_event(&id).filter(|e| e.kind.as_u16() == KIND) else {
            return vec![];
        };
        let Some(song) = self.score_history(id.clone()).pop() else {
            return vec![];
        };
        let body: Value = serde_json::from_str(&song.score).unwrap_or_default();
        match scene_tags(&ev, bars(&body)) {
            Some(tags) if !tags.is_empty() => tags
                .into_iter()
                .map(|(art, address, bar)| SongScene {
                    available: self.art_linked(&ev, &art, &address),
                    art,
                    bar,
                })
                .collect(),
            Some(_) => self
                .mix_source(id)
                .map(|art| vec![SongScene { art, bar: 0, available: true }])
                .unwrap_or_default(),
            None => vec![],
        }
    }
    pub fn request_mix_sources(&self, ids: Vec<String>) {
        let mut missing = std::collections::BTreeSet::new();
        for id in ids.into_iter().take(320) {
            if let Some(s) = self.store.event_json(&id).filter(|s| s.contains("\"mix\"") || s.contains("\"scene\"")) {
                if let Ok(ev) = Event::from_json(s) {
                    let links = ev.tags.iter().map(|t| t.as_slice()).filter(|a| {
                        (a.len() == 3 && a[0] == "mix") || (a.len() == 4 && a[0] == "scene")
                    });
                    for t in links.take(1 + MAX_SCENES) {
                        if EventId::from_hex(&t[1]).is_ok()
                            && self.store.event_json(&t[1]).is_none()
                        {
                            missing.insert(t[1].clone());
                        }
                    }
                }
            }
        }
        if !missing.is_empty() {
            self.pool.request_once("mix-sources",&[json!({"ids":missing.into_iter().take(300).collect::<Vec<_>>(),"kinds":[KIND,KIND_DRAWING]}).to_string()]);
        }
    }
}
