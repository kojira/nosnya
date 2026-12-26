//! Studio scores are sfx-song v1 songs (JP-03). A fork carries only the tracks it
//! adds and pins the version it builds on by event id (JP-04), so replacing a
//! coordinate cannot change an existing mix.
use super::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

const KIND: u16 = 30078;
/// Whole signed event of a fork (JP-04).
const LIMIT: usize = 100_000;
/// Songs are found by either marker; only `d` starting with `sfx-song/` is a song (JP-03).
const MARKERS: [&str; 2] = ["sfx-song", "nokakoi-sfx"];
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
    /// normalized `t` tags of this version, without the song markers
    pub tags: Vec<String>,
    /// A fork whose parent versions could not be fetched or verified: it plays
    /// only its own tracks, as a plain song (JP-04).
    pub detached: bool,
    /// hex pubkey and name of whoever wrote the lyrics in `score` (JP-08);
    /// empty when there are none
    pub lyricist: String,
    pub lyricist_name: String,
}
fn identifier(e: &Event) -> Option<String> {
    let d = event_d(e)?;
    (e.kind.as_u16() == KIND && d.starts_with("sfx-song/") && !d.chars().any(char::is_control))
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
/// A version a reader can play (JP-03's lenient reading), or a fork that adds
/// only lyrics (JP-08).
fn readable(content: &str) -> bool {
    let info = crate::song::parse(content, "", String::new(), false);
    info.audio.is_some() || (!info.withdrawn && lyrics_only(content))
}
/// No tracks, but lyrics (JP-08).
fn lyrics_only(content: &str) -> bool {
    let v: Value = serde_json::from_str(content).unwrap_or_default();
    v["tracks"].as_array().is_some_and(Vec::is_empty) && !crate::song::lyrics(&v, f64::INFINITY).is_empty()
}
/// Strict JP-03 limits for a score about to be published. A fork's bpm is the
/// root's value copied as written (JP-04), so it is not re-checked.
fn publishable(v: &Value, fork: bool) -> bool {
    let Some(ts) = v["tracks"].as_array() else {
        return false;
    };
    v["version"] == 1
        && v["title"].as_str().is_some_and(|s| {
            !s.trim().is_empty() && s.chars().count() <= 64 && !s.chars().any(char::is_control)
        })
        && (fork || v["bpm"].as_f64().is_some_and(|n| (40.0..=300.0).contains(&n)))
        // a fork may add only lyrics (JP-08)
        && ((1..=4).contains(&ts.len()) || (fork && ts.is_empty() && v["lyrics"].as_array().is_some_and(|l| !l.is_empty())))
        && ts.iter().all(publishable_track)
}
fn publishable_track(t: &Value) -> bool {
    let noise = t["wave"] == "noise";
    let mut beats = 0.0;
    matches!(
        t["wave"].as_str(),
        Some("square" | "sawtooth" | "sine" | "triangle" | "noise")
    ) && t["volume"]
        .as_f64()
        .is_some_and(|x| (0.01..=0.3).contains(&x))
        && t["steps"].as_array().is_some_and(|s| {
            (1..=8192).contains(&s.len())
                && s.iter().all(|p| {
                    let (Some(hz), Some(b)) = (p[0].as_f64(), p[1].as_f64()) else {
                        return false;
                    };
                    beats += b;
                    p.as_array().is_some_and(|a| a.len() == 2)
                        && (0.01..=32.0).contains(&b)
                        && beats <= 4800.0
                        && (hz == 0.0 || if noise { hz == 1.0 } else { (20.0..=8000.0).contains(&hz) })
                })
        })
}
/// Studio note names become equal-temperament Hz (0.01 Hz) that name the same
/// note again; noise hits become `1`. Numbers are left for publishable() to check.
fn to_hz(track: &mut Value) -> Option<()> {
    let noise = track["wave"] == "noise";
    for p in track["steps"].as_array_mut()? {
        let Some(name) = p[0].as_str() else { continue };
        let midi = crate::song::midi(name)?;
        let hz = crate::song::tempered(midi);
        if crate::song::tempered_midi(hz) != Some(midi) {
            return None;
        }
        p[0] = if noise { json!(1) } else { json!(hz) };
    }
    Some(())
}
/// Whole bars covered by the longest track, from its (fractional) beats.
fn bars(v: &Value) -> u32 {
    (crate::song::longest_beats(v) / 4.0 - 1e-9).ceil().max(0.0) as u32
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
/// The same JSON value as written; numbers compare by value (`1` and `1.0`), unrounded.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}
/// A fork keeps the parent's written `bpm` and `tracks` first and adds tracks (JP-04).
fn extends(parent: &Value, child: &Value) -> bool {
    let (Some(p), Some(c)) = (parent["tracks"].as_array(), child["tracks"].as_array()) else {
        return false;
    };
    same(&parent["bpm"], &child["bpm"])
        && c.len() > p.len()
        && p.iter().zip(c).all(|(p, c)| same(p, c))
}
/// The earlier fork form: the signed parent is embedded as `parent` and every
/// version repeats the tracks below it. Still read; never published (JP-04).
fn embedded_chain(e: Event) -> Option<Vec<(Event, Value)>> {
    let mut out = vec![];
    let mut next = Some(e);
    while let Some(ev) = next.take() {
        if out.len() >= 4 {
            return None;
        }
        ev.verify().ok()?;
        identifier(&ev)?;
        let body: Value = serde_json::from_str(&ev.content).ok()?;
        let forked = !out.is_empty() || body.get("parent").is_some();
        if (forked && ev.as_json().len() > LIMIT)
            || !readable(&ev.content)
            || out.last().is_some_and(|(_, c)| !extends(&body, c))
        {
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
/// `["e", <id>, <relay>, "parent"]` of a fork (JP-04).
fn parent_id(e: &Event) -> Option<String> {
    e.tags.iter().map(|t| t.as_slice()).find_map(|a| {
        (a.len() >= 4 && a[0] == "e" && a[3] == "parent" && EventId::from_hex(&a[1]).is_ok())
            .then(|| a[1].clone())
    })
}
/// A song others may build on: `collab: true` and not itself a fork.
fn is_root(e: &Event, body: &Value) -> bool {
    body["collab"] == true && body.get("parent").is_none() && parent_id(e).is_none() && body["tracks"].as_array().is_some_and(|t| !t.is_empty())
}
/// Tracks a version plays as written, up to the reader's limit per song.
fn own_tracks(body: &Value) -> Vec<Value> {
    body["tracks"].as_array().into_iter().flatten().take(crate::song::MAX_TRACKS).cloned().collect()
}
/// Reader limits for a layered fork (JP-04).
const MAX_LAYERS: usize = 16;
pub(crate) const MAX_LAYERED_TRACKS: usize = 32;
/// Verified versions from the root, each with the tracks it plays (its own
/// plus everything below it), in the root's bpm and loop.
struct Lineage {
    parts: Vec<(Event, Value, Vec<Value>)>,
    bpm: Value,
    looping: bool,
    /// A fork whose parents could not all be verified; it plays alone.
    detached: bool,
}
impl Lineage {
    fn alone(e: Event, body: Value, detached: bool) -> Self {
        let tracks = own_tracks(&body);
        Lineage { bpm: body["bpm"].clone(), looping: body["loop"] == true, parts: vec![(e, body, tracks)], detached }
    }
}
/// Songs by either marker (JP-03); the `d` prefix then picks songs out of other data.
fn songs_filter() -> Value {
    json!({"kinds":[KIND],"#t":MARKERS})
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
        // A song's content may be up to 128 KiB (JP-03), escaped inside the message.
        if s.len() > 512 * 1024 {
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
    /// Resolve a song to the versions it plays on top of (JP-04). A fork whose
    /// parents cannot all be fetched and verified by event id plays alone.
    fn lineage(&self, e: Event) -> Option<Lineage> {
        e.verify().ok()?;
        identifier(&e)?;
        if !readable(&e.content) {
            return None;
        }
        let body: Value = serde_json::from_str(&e.content).ok()?;
        // lyrics alone are only a fork (JP-08)
        if lyrics_only(&e.content) && parent_id(&e).is_none() {
            return None;
        }
        if body.get("parent").is_some() {
            return Some(match embedded_chain(e.clone()) {
                Some(parts) => Lineage {
                    bpm: parts[0].1["bpm"].clone(),
                    looping: parts[0].1["loop"] == true,
                    parts: parts.into_iter().map(|(e, v)| { let t = own_tracks(&v); (e, v, t) }).collect(),
                    detached: false,
                },
                None => Lineage::alone(e, body, true),
            });
        }
        let Some(mut next) = parent_id(&e) else {
            return Some(Lineage::alone(e, body, false));
        };
        let mut seen = std::collections::HashSet::from([e.id.to_hex()]);
        let mut above = vec![(e.clone(), body.clone())];
        let below = loop {
            let ev = match self.pinned_event(&next) {
                Some(ev) if above.len() < MAX_LAYERS && seen.insert(next.clone()) => ev,
                found => {
                    if found.is_none() {
                        self.request_song_parent(&next);
                    }
                    return Some(Lineage::alone(e, body, true));
                }
            };
            let parsed = identifier(&ev)
                .filter(|_| readable(&ev.content))
                .and_then(|_| serde_json::from_str::<Value>(&ev.content).ok());
            let Some(v) = parsed else {
                return Some(Lineage::alone(e, body, true));
            };
            if v.get("parent").is_some() {
                let Some(parts) = embedded_chain(ev) else {
                    return Some(Lineage::alone(e, body, true));
                };
                break parts;
            }
            match parent_id(&ev) {
                Some(id) => {
                    next = id;
                    above.push((ev, v));
                }
                None if is_root(&ev, &v) => break vec![(ev, v)],
                None => return Some(Lineage::alone(e, body, true)),
            }
        };
        let root = &below[0].1;
        let (bpm, looping) = (root["bpm"].clone(), root["loop"] == true);
        if above.iter().any(|(_, v)| !same(&v["bpm"], &bpm)) {
            return Some(Lineage::alone(e, body, true));
        }
        let mut parts: Vec<(Event, Value, Vec<Value>)> =
            below.into_iter().map(|(e, v)| { let t = own_tracks(&v); (e, v, t) }).collect();
        for (ev, v) in above.into_iter().rev() {
            let mut tracks = parts.last().map(|p| p.2.clone()).unwrap_or_default();
            tracks.extend(own_tracks(&v));
            tracks.truncate(MAX_LAYERED_TRACKS);
            parts.push((ev, v, tracks));
        }
        Some(Lineage { parts, bpm, looping, detached: false })
    }
    fn request_song_parent(&self, id: &str) {
        let mut asked = self.asked_notes.lock().unwrap();
        if asked.len() > 20_000 {
            asked.clear();
        }
        if asked.insert(id.to_string()) {
            self.pool.request_once("fork-parents", &[json!({"ids":[id],"kinds":[KIND]}).to_string()]);
        }
    }
    /// `score` is what the version plays: its title with the root's bpm and loop
    /// over every track from the root up to it.
    fn version(&self, lineage: &Lineage, i: usize) -> Option<StudioVersion> {
        let (e, v, tracks) = lineage.parts.get(i)?;
        let pk = e.pubkey.to_hex();
        let d = identifier(e)?;
        let title = crate::song::display_title(v, d.strip_prefix("sfx-song/")?);
        let title = title.as_str();
        if self.is_deleted(&e.id.to_hex(), &pk) || self.mutes().hides(&pk, title) {
            return None;
        }
        let coord = Coordinate::new(Kind::Custom(KIND), e.pubkey).identifier(d.clone());
        let address = Nip19Coordinate::new(coord, Vec::<RelayUrl>::new())
            .to_bech32()
            .ok()?;
        let mut body = v.clone();
        body.as_object_mut()?.remove("parent");
        body["bpm"] = lineage.bpm.clone();
        body["loop"] = json!(lineage.looping);
        body["tracks"] = json!(tracks);
        // the lyrics of the nearest version from this one down to the root (JP-08)
        let mut lyricist = String::new();
        body.as_object_mut()?.remove("lyrics");
        if let Some((e, v, _)) = lineage.parts[..=i].iter().rev().find(|(_, v, _)| !crate::song::lyrics(v, f64::INFINITY).is_empty()) {
            body["lyrics"] = v["lyrics"].clone();
            lyricist = e.pubkey.to_hex();
        }
        let lyricist_name = if lyricist.is_empty() { String::new() } else { self.name_of(&lyricist) };
        Some(StudioVersion {
            id: e.id.to_hex(),
            author: self.name_of(&pk),
            created_at: e.created_at.as_secs(),
            owner: pk,
            identifier: d,
            title: title.into(),
            score: body.to_string(),
            signed: e.as_json(),
            count: tracks.len() as u32,
            allowed: i == 0 && v["collab"] == true && !lineage.detached,
            address,
            tags: work_tags(&e.tags.iter().map(|t| t.as_slice().to_vec()).collect::<Vec<_>>(), &MARKERS),
            detached: lineage.detached,
            lyricist,
            lyricist_name,
        })
    }
}
#[uniffi::export]
impl Engine {
    pub fn request_scores(&self) {
        let mut all = songs_filter();
        all["limit"] = json!(100);
        let mut filters = vec![all.to_string()];
        if let Some(pk) = self.my_pubkey() {
            filters.push(json!({"kinds":[KIND],"authors":[pk],"limit":100}).to_string())
        }
        self.pool.request_once("studio", &filters);
    }
    pub fn score_ids(&self) -> Vec<String> {
        let mut seen = std::collections::HashSet::new();
        let mut rows = self
            .store
            .feed(&songs_filter(), 100, None)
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
    /// Versions from the root up to `id`; a detached fork is a history of one.
    pub fn score_history(&self, id: String) -> Vec<StudioVersion> {
        let Some(lineage) = self
            .store
            .event_json(&id)
            .and_then(|s| Event::from_json(s).ok())
            .and_then(|e| self.lineage(e))
        else {
            return vec![];
        };
        (0..lineage.parts.len())
            .map(|i| self.version(&lineage, i))
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default()
    }
    pub fn score_open(&self, owner: String, identifier: String) -> bool {
        self.cached_score(&owner, &identifier).is_some_and(|e| {
            let body: Value = serde_json::from_str(&e.content).unwrap_or_default();
            readable(&e.content) && is_root(&e, &body) && !self.is_deleted(&e.id.to_hex(), &owner)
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
        self.publish_score_with_scenes(owner, d, previous, score, parent, scenes, vec![], false)
    }
    /// Each scene pins one drawing version. The first one is also written as the
    /// single-art `mix` tag so earlier app versions still show it. `tags` become
    /// normalized `t` tags next to both song markers.
    /// `protected`: only we may publish it (NIP-70); some relays refuse such posts.
    #[uniffi::method(default(protected = false))]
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
        protected: bool,
    ) -> Result<String, NosnyaError> {
        let words = creative_tags(tags.iter().map(String::as_str).filter(|w| {
            !MARKERS.iter().any(|m| w.trim_start_matches('#').eq_ignore_ascii_case(m))
        }));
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
        if body.get("parent").is_some() || !body["tracks"].is_array() {
            return Err(invalid());
        }
        // A fork (JP-04) names the version it builds on by event id and carries only
        // the tracks it adds, in the root's bpm and loop as written there.
        let below = match &parent {
            Some(raw) if raw.len() <= LIMIT => {
                let ev = Event::from_json(raw).map_err(|_| invalid())?;
                let lineage = self.lineage(ev).filter(|l| !l.detached).ok_or_else(invalid)?;
                let (root, base) = (&lineage.parts[0].0, &lineage.parts[0].1);
                if !is_root(root, base)
                    || lineage.parts.iter().any(|(e, _, _)| {
                        e.pubkey.to_hex() == owner && identifier(e).as_ref() == Some(&d)
                    })
                {
                    return Err(invalid());
                }
                Some(lineage)
            }
            Some(_) => return Err(invalid()),
            None => None,
        };
        let body_has_lyrics = body["lyrics"].as_array().is_some_and(|l| !l.is_empty());
        if body.get("lyrics").is_some() && !body_has_lyrics {
            body.as_object_mut().ok_or_else(invalid)?.remove("lyrics");
        }
        if let Some(lineage) = &below {
            let layered = &lineage.parts.last().ok_or_else(invalid)?.2;
            let tempo = same(&body["bpm"], &lineage.bpm);
            let tracks = body["tracks"].as_array_mut().ok_or_else(invalid)?;
            if !tempo
                || tracks.len() < layered.len()
                || (tracks.len() == layered.len() && !body_has_lyrics)
                || !layered.iter().zip(tracks.iter()).all(|(p, c)| same(p, c))
            {
                return Err(invalid());
            }
            tracks.drain(..layered.len());
            body["bpm"] = lineage.bpm.clone();
            body["loop"] = json!(lineage.looping);
            body["collab"] = json!(false);
        }
        for track in body["tracks"].as_array_mut().ok_or_else(invalid)? {
            to_hz(track).ok_or_else(invalid)?;
        }
        let layered = below.as_ref().map_or(0, |l| l.parts.last().map_or(0, |p| p.2.len()));
        let mut whole = body.clone();
        if let Some(l) = &below {
            whole["tracks"] = json!(l.parts.last().map(|p| p.2.clone()).unwrap_or_default().into_iter().chain(body["tracks"].as_array().cloned().unwrap_or_default()).collect::<Vec<_>>());
        }
        let whole_beats = crate::song::tracks_beats(whole["tracks"].as_array().into_iter().flatten());
        if !publishable(&body, below.is_some())
            || !crate::song::publishable_lyrics(&body, whole_beats)
            || layered + body["tracks"].as_array().map_or(0, Vec::len) > MAX_LAYERED_TRACKS
            || scenes.last().is_some_and(|s| s.bar >= bars(&whole))
        {
            return Err(invalid());
        }
        let parent_ev = below.as_ref().and_then(|l| l.parts.last()).map(|p| p.0.clone());
        if let Some(old) = previous {
            // A version every relay refused (protected) is on none of them to confirm.
            let ev = self
                .confirmed_score(&owner, &d)
                .or_else(|| self.cached_score(&owner, &d).filter(|e| self.pool.gave_up(&e.id.to_hex())))
                .ok_or_else(invalid)?;
            if ev.id.to_hex() != old || self.lineage(ev.clone()).is_none() {
                return Err(invalid());
            }
            // A fork keeps the version it builds on, in either form.
            let prior: Value = serde_json::from_str(&ev.content).map_err(|_| invalid())?;
            let prior_parent = parent_id(&ev).or_else(|| {
                Some(Event::from_json(prior["parent"].as_str()?).ok()?.id.to_hex())
            });
            if prior_parent != parent_ev.as_ref().map(|e| e.id.to_hex()) {
                return Err(invalid());
            }
        } else if self.cached_score(&owner, &d).is_some() {
            return Err(invalid());
        }
        let mut links = vec![];
        if let (Some(lineage), Some(up)) = (&below, &parent_ev) {
            let root = &lineage.parts[0].0;
            let pk = root.pubkey.to_hex();
            let root_d = identifier(root).ok_or_else(invalid)?;
            let now = self.confirmed_score(&pk, &root_d).ok_or_else(invalid)?;
            let current: Value = serde_json::from_str(&now.content).map_err(|_| invalid())?;
            if !is_root(&now, &current) {
                return Err(invalid());
            }
            let hint = |id: &EventId| self.store.seen_on(&id.to_hex()).into_iter().next().unwrap_or_default();
            links.push(vec!["e".into(), root.id.to_hex(), hint(&root.id), "root".into()]);
            links.push(vec!["e".into(), up.id.to_hex(), hint(&up.id), "parent".into()]);
            let up_d = identifier(up).ok_or_else(invalid)?;
            links.push(vec!["a".into(), format!("{KIND}:{}:{up_d}", up.pubkey.to_hex()), hint(&up.id)]);
            links.push(vec!["p".into(), up.pubkey.to_hex()]);
            if root.pubkey != up.pubkey {
                links.push(vec!["p".into(), pk]);
            }
        }
        let text = body.to_string();
        if json!(text).to_string().len() > LIMIT - 1500 || self.my_pubkey().as_ref() != Some(&owner)
        {
            return Err(invalid());
        }
        let mut tags = vec![Tag::parse(["d", &d])?];
        for marker in MARKERS {
            tags.push(Tag::parse(["t", marker])?);
        }
        for word in words {
            tags.push(Tag::hashtag(word));
        }
        for link in links {
            tags.push(Tag::parse(link)?);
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
        tags.extend(super::protected_tag(protected));
        let b = EventBuilder::new(Kind::Custom(KIND), text)
            .custom_created_at(self.next_replaceable_at(KIND.into()))
            .tags(tags);
        self.sign_publish_now(b, &signer)
    }
}
/// Lyrics of a score as a reader shows them (JP-08), for the song screen.
#[uniffi::export]
pub fn score_lyrics(score: String) -> Vec<crate::song::LyricLine> {
    let v: Value = serde_json::from_str(&score).unwrap_or_default();
    crate::song::lyrics(&v, crate::song::tracks_beats(v["tracks"].as_array().into_iter().flatten()))
}
#[uniffi::export]
pub fn audition_score(score: String) -> Option<Arc<crate::song::SongAudio>> {
    crate::song::parse_tracks(&score, "", String::new(), false, MAX_LAYERED_TRACKS).audio
}
/// Studio note name (`C#4`) of a published equal-temperament frequency, if it is one.
#[uniffi::export]
pub fn studio_pitch_name(hz: f64) -> Option<String> {
    crate::song::tempered_midi(hz).map(crate::song::studio_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_pitches_are_tempered_hz_that_name_the_same_note() {
        let mut t = json!({"wave":"square","volume":0.15,"steps":[["A4",1],[0,0.5],["C#5",0.25],["C1",1],["B8",1]]});
        to_hz(&mut t).unwrap();
        assert_eq!(t["steps"], json!([[440.0,1],[0,0.5],[554.37,0.25],[32.7,1],[7902.13,1]]));
        for midi in 0..128 {
            assert_eq!(crate::song::tempered_midi(crate::song::tempered(midi)), Some(midi));
        }
        assert_eq!(studio_pitch_name(554.37).as_deref(), Some("C#5"));
        assert_eq!(studio_pitch_name(165.0), None);
        let mut noise = json!({"wave":"noise","volume":0.2,"steps":[["C4",0.5],[0,0.5]]});
        to_hz(&mut noise).unwrap();
        assert_eq!(noise["steps"], json!([[1,0.5],[0,0.5]]));
        let score = json!({"version":1,"title":"t","bpm":97.5,"tracks":[t, noise]});
        assert!(publishable(&score, false));
    }

    #[test]
    fn creative_tags_are_normalized_and_capped() {
        assert_eq!(normalize_creative_tags("#Cat  cat\u{3000}#ネコ ## Dog".into()), ["cat", "ネコ", "dog"]);
        let many = (0..12).map(|i| format!("t{i}")).collect::<Vec<_>>().join(" ");
        assert_eq!(normalize_creative_tags(many).len(), 10);
        assert!(normalize_creative_tags("x".repeat(65)).is_empty());
        let tags = vec![vec!["t".into(), "sfx-song".into()], vec!["t".into(), "Piano".into()], vec!["d".into(), "x".into()]];
        assert_eq!(work_tags(&tags, &MARKERS), ["piano"]);
        let both = vec![vec!["t".into(), "nokakoi-sfx".into()], vec!["t".into(), "SFX-SONG".into()]];
        assert_eq!(work_tags(&both, &MARKERS), Vec::<String>::new());
        assert_eq!(work_tags(&[], &MARKERS), Vec::<String>::new());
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
        // Off-grid lengths count by beats, not by studio ticks.
        let fine = json!({"bpm":120,"tracks":[{"steps":[[440,3.99]]},{"steps":[[440,0.01],[0,4.0]]}]});
        assert_eq!(bars(&fine), 2);
        assert_eq!(bars(&json!({"tracks":[{"steps":[[440,4.0]]}]})), 1);
    }

    #[test]
    fn publishing_is_strict_while_reading_is_lenient() {
        let voice = json!({"wave":"square","volume":0.15,"steps":[[261.63,0.25],[0,3.75]]});
        let mut score = json!({"version":1,"title":"test","bpm":120,"tracks":[voice.clone()]});
        assert!(publishable(&score, false));
        for bad in [json!(0), json!(0.001), json!(33), json!(-1)] {
            score["tracks"][0]["steps"][0][1] = bad;
            assert!(!publishable(&score, false));
        }
        score["tracks"] = json!(vec![voice.clone(); 5]);
        assert!(!publishable(&score, false));
        assert!(readable(&score.to_string()), "5 tracks still play");
        score["tracks"] = json!([{"wave":"square","volume":0.15,"steps":vec![[0,32];151]}]);
        assert!(!publishable(&score, false), "over 4800 beats");
        score["tracks"] = json!([{"wave":"square","volume":0.15,"steps":[[9000,1]]}]);
        assert!(!publishable(&score, false));
        assert!(!readable(&score.to_string()), "nothing playable");
        score["tracks"] = json!([voice]);
        score["bpm"] = json!(301);
        assert!(!publishable(&score, false) && publishable(&score, true));
        score["title"] = json!("");
        assert!(!publishable(&score, false));
    }

    fn local_engine() -> Arc<Engine> {
        let dir = std::env::temp_dir().join(format!("nosnya-studio-{}", Keys::generate().public_key()));
        let engine = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
        engine.configure_cluster(false);
        engine.set_fallback_relays(vec!["ws://localhost:1/".into()]);
        engine
    }
    fn song(engine: &Engine, keys: &Keys, d: &str, content: Value, tags: &[&[&str]]) -> Event {
        let mut b = EventBuilder::new(Kind::Custom(KIND), content.to_string()).tag(Tag::parse(["d", d]).unwrap());
        for t in tags {
            b = b.tag(Tag::parse(t.iter().copied()).unwrap());
        }
        let e = b.finalize(keys).unwrap();
        engine.store.ingest_own_event(&e.as_json()).unwrap();
        e
    }
    fn voice(hz: Value) -> Value {
        json!({"wave":"square","volume":0.15,"steps":[[hz,1]]})
    }

    /// "It may go through with it off" has to work for a song too: the refused
    /// version is on no relay, yet it can be replaced.
    #[test]
    fn a_song_every_relay_refused_can_be_published_unprotected() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let url = format!("ws://{}/", listener.local_addr().unwrap());
        rt.spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
                    while let Some(Ok(m)) = ws.next().await {
                        let Message::Text(t) = m else { continue };
                        let v: Value = serde_json::from_str(&t).unwrap();
                        let answer = match v[0].as_str() {
                            Some("REQ") => json!(["EOSE", v[1]]),
                            Some("EVENT") if v[1]["tags"].as_array().unwrap().contains(&json!(["-"])) => json!(["OK", v[1]["id"], false, "blocked: protected"]),
                            Some("EVENT") => json!(["OK", v[1]["id"], true, ""]),
                            _ => continue,
                        };
                        let _ = ws.send(Message::text(answer.to_string())).await;
                    }
                });
            }
        });
        let engine = local_engine();
        engine.set_fallback_relays(vec![url.clone()]);
        engine.pool.set_relays(&[url]);
        let me = Keys::generate();
        *engine.keys.lock().unwrap() = Some(Signer::Local(me.clone()));
        let score = json!({"version":1,"title":"t","bpm":120,"loop":false,"collab":false,"tracks":[voice(json!("A4"))]}).to_string();
        let publish = |previous: Option<String>, protected| engine.publish_score_with_scenes(me.public_key().to_hex(), "sfx-song/refused".into(), previous, score.clone(), None, vec![], vec![], protected);
        let first = publish(None, true).unwrap();
        assert!(publish(Some(first.clone()), false).is_err(), "not known to be refused yet");
        let start = std::time::Instant::now();
        while engine.take_undelivered_protected() == 0 {
            assert!(start.elapsed() < Duration::from_secs(20), "told in time");
            std::thread::sleep(Duration::from_millis(10));
        }
        let second = publish(Some(first), false).unwrap();
        let start = std::time::Instant::now();
        while engine.pool.accepted_by(&second).is_empty() {
            assert!(start.elapsed() < Duration::from_secs(20), "accepted in time");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn songs_are_requested_by_both_markers() {
        assert_eq!(songs_filter(), json!({"kinds":[30078],"#t":["sfx-song","nokakoi-sfx"]}));
        let engine = local_engine();
        let keys = Keys::generate();
        let only_nokakoi = song(&engine, &keys, "sfx-song/a", json!({"bpm":120,"tracks":[voice(json!(440))]}), &[&["t", "nokakoi-sfx"]]);
        let only_old = song(&engine, &keys, "sfx-song/b", json!({"version":1,"title":"b","bpm":120,"tracks":[voice(json!("A4"))]}), &[&["t", "sfx-song"]]);
        let pack = song(&engine, &keys, "sfx-pack/c", json!({"sounds":[]}), &[&["t", "nokakoi-sfx"]]);
        let short = song(&engine, &keys, "sfx-song/", json!({"bpm":120,"tracks":[voice(json!(440))]}), &[&["t", "sfx-song"]]);
        let ids = engine.score_ids();
        for id in [&only_nokakoi.id, &only_old.id, &short.id] {
            assert!(ids.contains(&id.to_hex()));
        }
        assert!(!ids.contains(&pack.id.to_hex()));
    }

    #[test]
    fn nokakoi_and_old_songs_read_and_play() {
        let engine = local_engine();
        let keys = Keys::generate();
        let nokakoi = song(&engine, &keys, "sfx-song/test-drive",
            json!({"bpm":97.5,"loop":true,"tracks":[voice(json!(659.25)), {"wave":"noise","volume":0.2,"steps":[[1,0.5],[0,0.5]]}]}),
            &[&["t", "nokakoi-sfx"]]);
        let v = engine.score_history(nokakoi.id.to_hex()).pop().unwrap();
        assert_eq!((v.title.as_str(), v.count, v.detached), ("test-drive", 2, false));
        assert!(audition_score(v.score.clone()).is_some());
        let info = engine.song_info(nokakoi.id.to_hex()).unwrap();
        assert_eq!((info.bpm, info.tracks, info.looping), (97.5, 2, true));
        let old = song(&engine, &keys, "sfx-song/old",
            json!({"version":1,"title":"古い曲","bpm":120,"collab":true,"tracks":[voice(json!("C4"))]}), &[&["t", "sfx-song"]]);
        let v = engine.score_history(old.id.to_hex()).pop().unwrap();
        assert_eq!((v.title.as_str(), v.allowed), ("古い曲", true));
        assert!(engine.song_info(old.id.to_hex()).unwrap().audio.is_some());
    }

    #[test]
    fn lyrics_come_from_the_nearest_version_down_to_the_root() {
        let engine = local_engine();
        let (a, b, c) = (Keys::generate(), Keys::generate(), Keys::generate());
        let root = song(&engine, &a, "sfx-song/root",
            json!({"version":1,"title":"root","bpm":120,"collab":true,"tracks":[{"wave":"square","volume":0.1,"steps":[[440,16]]}],"lyrics":[[0,"root"]]}), &[]);
        let rid = root.id.to_hex();
        let fork = |keys: &Keys, d: &str, up: &Event, body: Value| {
            let up = up.id.to_hex();
            song(&engine, keys, d, body, &[&["e", &rid, "", "root"], &["e", &up, "", "parent"]])
        };
        // lyrics only: no tracks, not withdrawn, plays the root's tracks with B's lyrics
        let words = fork(&b, "sfx-song/words", &root, json!({"version":1,"bpm":120,"tracks":[],"lyrics":[[0,"hello"],[12,"again"],[20,"too late"]]}));
        let h = engine.score_history(words.id.to_hex());
        assert_eq!((h.len(), h[1].count, h[1].lyricist.as_str()), (2, 1, b.public_key().to_hex().as_str()));
        assert_eq!(h[0].lyricist, a.public_key().to_hex(), "the root shows its own lyrics");
        let info = engine.song_info(words.id.to_hex()).unwrap();
        assert!(!info.withdrawn && info.audio.is_some());
        assert_eq!(info.lyrics.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["hello", "again"], "lines past the song are dropped");
        assert_eq!(info.lyricist, b.public_key().to_hex());
        // a track fork without lyrics shows the nearest lyrics below it
        let more = fork(&c, "sfx-song/more", &words, json!({"version":1,"bpm":120,"tracks":[{"wave":"sine","volume":0.1,"steps":[[220,16]]}]}));
        let info = engine.song_info(more.id.to_hex()).unwrap();
        assert_eq!((info.lyrics[0].text.as_str(), info.lyricist.as_str(), info.tracks), ("hello", b.public_key().to_hex().as_str(), 2));
        // lyrics alone without a parent are not a song
        let lone = song(&engine, &c, "sfx-song/lone", json!({"version":1,"bpm":120,"tracks":[],"lyrics":[[0,"x"]]}), &[]);
        assert!(engine.score_history(lone.id.to_hex()).is_empty());
        let plain = engine.song_info(root.id.to_hex()).unwrap();
        assert_eq!(plain.lyricist, a.public_key().to_hex());
    }

    #[test]
    fn publishing_lyrics_only_forks() {
        let tracks = json!([{"wave":"square","volume":0.1,"steps":[[440,8]]}]);
        let score = |t: Value, l: Value| json!({"version":1,"title":"t","bpm":120,"tracks":t,"lyrics":l});
        assert!(publishable(&score(json!([]), json!([[0, "a"]])), true), "a fork may add lyrics only");
        assert!(!publishable(&score(json!([]), json!([[0, "a"]])), false), "a song needs tracks");
        assert!(!publishable(&score(json!([]), json!([])), true), "nothing added");
        assert!(publishable(&score(tracks, json!([[0, "a"]])), false));
    }

    #[test]
    fn forks_layer_over_parents_by_event_id() {
        let engine = local_engine();
        let (a, b, c) = (Keys::generate(), Keys::generate(), Keys::generate());
        let root = song(&engine, &a, "sfx-song/root",
            json!({"version":1,"title":"root","bpm":97.5,"loop":true,"collab":true,"tracks":[voice(json!("A4"))]}), &[]);
        let rid = root.id.to_hex();
        let links = |up: &Event| vec![
            vec!["e".to_string(), rid.clone(), String::new(), "root".into()],
            vec!["e".to_string(), up.id.to_hex(), String::new(), "parent".into()],
        ];
        let fork = |keys: &Keys, d: &str, up: &Event, body: Value| {
            let tags = links(up);
            let tags: Vec<Vec<&str>> = tags.iter().map(|t| t.iter().map(String::as_str).collect()).collect();
            let tags: Vec<&[&str]> = tags.iter().map(Vec::as_slice).collect();
            song(&engine, keys, d, body, &tags)
        };
        // The fork's loop is ignored when it is layered; the root's bpm and loop play.
        let first = fork(&b, "sfx-song/b", &root, json!({"bpm":97.5,"loop":false,"tracks":vec![voice(json!(220)); 4]}));
        let second = fork(&c, "sfx-song/c", &first, json!({"bpm":97.5,"tracks":[voice(json!(110))]}));
        let h = engine.score_history(second.id.to_hex());
        assert_eq!(h.iter().map(|v| v.count).collect::<Vec<_>>(), [1, 5, 6]);
        assert!(h[0].allowed && !h[2].detached);
        let top: Value = serde_json::from_str(&h[2].score).unwrap();
        assert_eq!((top["bpm"].clone(), top["loop"].clone()), (json!(97.5), json!(true)));
        assert_eq!(top["tracks"][0]["steps"][0][0], "A4", "the root's values play as written");
        let info = engine.song_info(second.id.to_hex()).unwrap();
        assert_eq!((info.tracks, info.looping, info.bpm), (6, true, 97.5), "5+ layered tracks still play");
        // A different bpm, a missing parent or a deleted parent: the fork plays alone with its own values.
        let off = fork(&c, "sfx-song/off", &root, json!({"bpm":120,"loop":false,"tracks":[voice(json!(110))]}));
        let alone = engine.score_history(off.id.to_hex());
        assert_eq!((alone.len(), alone[0].count, alone[0].detached), (1, 1, true));
        assert!(!engine.song_info(off.id.to_hex()).unwrap().looping);
        let ghost = EventBuilder::new(Kind::Custom(KIND), "{}").finalize(&a).unwrap();
        let lost = fork(&c, "sfx-song/lost", &ghost, json!({"bpm":97.5,"tracks":[voice(json!(110))]}));
        assert!(engine.score_history(lost.id.to_hex())[0].detached);
        let delete = EventBuilder::new(Kind::EventDeletion, "").tag(Tag::event(first.id)).finalize(&b).unwrap();
        engine.store.ingest_own_event(&delete.as_json()).unwrap();
        let after = engine.score_history(second.id.to_hex());
        assert_eq!((after.len(), after[0].count, after[0].detached), (1, 1, true));
        // A cycle stops instead of looping forever.
        let x = EventBuilder::new(Kind::Custom(KIND), json!({"bpm":97.5,"tracks":[voice(json!(110))]}).to_string())
            .tags([Tag::parse(["d", "sfx-song/x"]).unwrap(), Tag::parse(["e", &"0".repeat(64), "", "parent"]).unwrap()])
            .finalize(&c).unwrap();
        engine.store.ingest_own_event(&x.as_json()).unwrap();
        assert!(engine.score_history(x.id.to_hex())[0].detached);
    }

    #[test]
    fn layered_values_compare_as_written() {
        assert!(same(&json!([440, 1]), &json!([440.0, 1.0])));
        assert!(!same(&json!([440, 1]), &json!([440.001, 1])));
        assert!(!same(&json!(["A4", 1]), &json!([440, 1])));
        let parent = json!({"bpm":97.5,"tracks":[{"wave":"sine","volume":0.1,"steps":[["A4",1]]}]});
        let mut child = parent.clone();
        child["tracks"].as_array_mut().unwrap().push(json!({"wave":"sine","volume":0.1,"steps":[[440,1]]}));
        assert!(extends(&parent, &child));
        child["tracks"][0]["steps"][0][0] = json!(440);
        assert!(!extends(&parent, &child), "a parent's note name must not become Hz");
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
            .ok_or_else(invalid)?;
        let current: Value = serde_json::from_str(&now.content).map_err(|_| invalid())?;
        if !readable(&now.content) || !is_root(&now, &current) {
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
