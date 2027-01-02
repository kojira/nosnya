//! Badges (NIP-58) someone chose to show on their profile: reading and checking
//! (`badge_edit` changes our own list).
//! The list is kind 10008, or the older kind 30008 with d = "profile_badges".
//! Each entry is shown only when the issuer really awarded it to that person.
use super::*;
use crate::store::FeedNote;
use futures_util::{SinkExt, StreamExt};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tokio_tungstenite::tungstenite::Message;

pub(super) const KIND_AWARD: u32 = 8;
pub(super) const KIND_LIST: u32 = 10008;
pub(super) const KIND_SET: u32 = 30008;
pub(super) const KIND_DEFINITION: u32 = 30009;
/// `d` of the older list; every other kind 30008 is a badge set
pub(super) const LEGACY_D: &str = "profile_badges";
/// entries read from the top of a list
const MAX_BADGES: usize = 100;
/// the person's own write relays asked (those we are not connected to)
const PERSON_RELAYS: usize = 4;
/// hinted relays and issuers' write relays asked per opening
pub(super) const OTHER_RELAYS: usize = 8;
/// relays one missing badge is looked for on, at most
const RELAYS_PER_BADGE: usize = 2;
const CONNECTIONS_AT_ONCE: usize = 6;
pub(super) const POOL_TIMEOUT: Duration = Duration::from_secs(5);
const RELAY_TIMEOUT: Duration = Duration::from_secs(6);
const OUTSIDE_TIMEOUT: Duration = Duration::from_secs(12);
/// seconds before badges nobody had are looked for again
pub(super) const RETRY: u64 = 600;
/// size of one definition filter, and messages read per relay
const FILTER_BYTES: usize = 32 * 1024;
const MESSAGES_MAX: usize = 1000;
pub(super) const NAME_MAX: usize = 80;
pub(super) const DESCRIPTION_MAX: usize = 1000;

/// One badge of a profile, in the order its owner chose.
#[derive(uniffi::Record, Clone, PartialEq, Debug)]
pub struct ProfileBadge {
    /// stable within one profile
    pub id: String,
    /// false: still being looked for (only its place is known)
    pub ready: bool,
    /// one line, may be empty
    pub name: String,
    pub description: String,
    /// picture for the size asked for
    pub thumb: Option<String>,
    /// the large picture
    pub image: Option<String>,
    pub issuer: String,
    pub issuer_name: String,
    pub issuer_picture: Option<String>,
}

/// The stored lists as they were signed, tags and content untouched, so that
/// an edit can start from them.
pub(super) struct BadgeLists {
    pub current: Option<FeedNote>,
    pub legacy: Option<FeedNote>,
}

impl BadgeLists {
    pub(super) fn load(store: &Store, pubkey: &str) -> Self {
        let newest = |f: serde_json::Value| store.feed(&f, 1, None).ok().and_then(|v| v.into_iter().last());
        Self {
            current: newest(serde_json::json!({"kinds": [KIND_LIST], "authors": [pubkey]})),
            legacy: newest(serde_json::json!({"kinds": [KIND_SET], "authors": [pubkey], "#d": [LEGACY_D]})),
        }
    }

    /// NIP-58 calls the two forms equivalent, so the one written last is what
    /// the person wants now; the new form wins a tie.
    pub(super) fn shown(&self) -> Option<&FeedNote> {
        match (&self.current, &self.legacy) {
            (Some(c), Some(l)) if l.created_at > c.created_at => Some(l),
            (Some(c), _) => Some(c),
            (None, l) => l.as_ref(),
        }
    }
}

/// An `a` tag directly followed by its `e` tag.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct BadgeRef {
    /// index of the `a` tag in the list's tags (the `e` tag is the next one)
    pub at: usize,
    pub issuer: String,
    pub d: String,
    pub award: String,
    pub hints: Vec<String>,
}

pub(super) fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `30009:<issuer>:<d>`; `d` may be empty or contain colons.
pub(super) fn definition_address(a: &str) -> Option<(String, String)> {
    let mut parts = a.splitn(3, ':');
    let (kind, issuer, d) = (parts.next()?, parts.next()?, parts.next()?);
    (kind == "30009" && is_hex64(issuer)).then(|| (issuer.to_lowercase(), d.to_string()))
}

pub(super) fn named<'a>(t: &'a [String], name: &str) -> Option<&'a str> {
    (t.first().map(String::as_str) == Some(name)).then(|| t.get(1).map(String::as_str)).flatten()
}

/// Every complete pair in the list, in order. Repeats of the same pair count once.
pub(super) fn badge_refs(tags: &[Vec<String>]) -> Vec<BadgeRef> {
    let mut out = vec![];
    let mut seen = HashSet::new();
    for (at, w) in tags.windows(2).enumerate() {
        let (Some(a), Some(e)) = (named(&w[0], "a"), named(&w[1], "e")) else { continue };
        let Some((issuer, d)) = definition_address(a) else { continue };
        if !is_hex64(e) || !seen.insert((a, e)) {
            continue;
        }
        let hints = [&w[1], &w[0]].into_iter().filter_map(|t| t.get(2).cloned()).collect();
        out.push(BadgeRef { at, issuer, d, award: e.to_lowercase(), hints });
    }
    out
}

/// The award is by the badge's issuer, for this badge, to this person.
pub(super) fn award_ok(award: &FeedNote, r: &BadgeRef, owner: &str) -> bool {
    award.kind == KIND_AWARD
        && award.pubkey == r.issuer
        && award.tags.iter().filter_map(|t| named(t, "a")).any(|a| definition_address(a).is_some_and(|(p, d)| p == r.issuer && d == r.d))
        && award.tags.iter().filter_map(|t| named(t, "p")).any(|p| p.eq_ignore_ascii_case(owner))
}

pub(super) fn d_of(n: &FeedNote) -> &str {
    n.tags.iter().find(|t| t.first().is_some_and(|k| k == "d")).and_then(|t| t.get(1)).map(String::as_str).unwrap_or("")
}

pub(super) fn definition(store: &Store, issuer: &str, d: &str) -> Option<FeedNote> {
    addressed(store, KIND_DEFINITION, issuer, d)
}

/// The newest stored version of an addressable event.
pub(super) fn addressed(store: &Store, kind: u32, author: &str, d: &str) -> Option<FeedNote> {
    let mut f = serde_json::json!({"kinds": [kind], "authors": [author]});
    // the tag index has no empty values, and keeps 64-digit hex another way
    let scan = d.is_empty() || is_hex64(d);
    if !scan {
        f["#d"] = serde_json::json!([d]);
    }
    let found = store.feed(&f, if scan { 500 } else { 1 }, None).ok()?;
    found.into_iter().rev().find(|n| d_of(n) == d)
}

pub(super) fn picture_url(s: &str) -> Option<String> {
    let s = s.trim();
    let u = url::Url::parse(s).ok()?;
    (matches!(u.scheme(), "http" | "https") && s.len() <= 2000).then(|| s.to_string())
}

/// (picture for `px` pixels, large picture).
pub(super) fn pictures(tags: &[Vec<String>], px: u32) -> (Option<String>, Option<String>) {
    let image = tags.iter().filter_map(|t| named(t, "image")).find_map(picture_url);
    // (shorter side, url); the size is optional
    let thumbs: Vec<(Option<u32>, String)> = tags
        .iter()
        .filter_map(|t| {
            let url = picture_url(named(t, "thumb")?)?;
            let size = t.get(2).and_then(|s| {
                let (w, h) = s.split_once(['x', 'X'])?;
                Some(w.trim().parse::<u32>().ok()?.min(h.trim().parse().ok()?))
            });
            Some((size, url))
        })
        .collect();
    let sized = || thumbs.iter().filter_map(|(s, u)| Some((s.as_ref()?, u)));
    let thumb = sized()
        .filter(|(s, _)| **s >= px)
        .min_by_key(|(s, _)| **s)
        .map(|(_, u)| u)
        .or_else(|| thumbs.iter().find(|(s, _)| s.is_none()).map(|(_, u)| u))
        .or(image.as_ref())
        .or_else(|| sized().max_by_key(|(s, _)| **s).map(|(_, u)| u))
        .cloned();
    let image = image.or_else(|| thumb.clone());
    (thumb, image)
}

/// Text by strangers on one line, without control characters.
pub(super) fn one_line(s: &str, max: usize) -> String {
    let clean: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    clean.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

pub(super) fn describe(tags: &[Vec<String>], name: &str) -> String {
    tags.iter().find_map(|t| named(t, name)).unwrap_or("").to_string()
}

type CacheKey = (u64, u64, u64, bool);
type Cache = HashMap<(String, u32), (CacheKey, Vec<ProfileBadge>)>;

#[derive(Default)]
pub(super) struct BadgeState {
    /// bumped when lists, awards or definitions arrive
    pub generation: AtomicU64,
    /// people whose badges are being fetched
    pub(super) running: Mutex<HashSet<String>>,
    /// person -> (list, when): everything in it was looked for
    looked: Mutex<HashMap<String, (String, u64)>>,
    cache: Mutex<Cache>,
    pub(super) edit: badge_edit::EditState,
}

/// What the stored data still lacks for these entries.
fn missing(store: &Store, refs: &[BadgeRef], owner: &str) -> Vec<(BadgeRef, bool, bool)> {
    refs.iter()
        .cloned()
        .filter_map(|r| {
            let award = store.note(&r.award);
            if award.as_ref().is_some_and(|a| !award_ok(a, &r, owner)) {
                return None;
            }
            let no_definition = definition(store, &r.issuer, &r.d).is_none();
            (award.is_none() || no_definition).then_some((r, award.is_none(), no_definition))
        })
        .collect()
}

/// Filters for the missing awards and definitions, joined as far as possible.
fn filters(missing: &[(BadgeRef, bool, bool)]) -> Vec<String> {
    let mut out = vec![];
    let ids: std::collections::BTreeSet<&str> = missing.iter().filter(|m| m.1).map(|m| m.0.award.as_str()).collect();
    if !ids.is_empty() {
        out.push(serde_json::json!({"ids": ids}).to_string());
    }
    let mut group: (std::collections::BTreeSet<&str>, std::collections::BTreeSet<&str>, usize) = Default::default();
    let mut unnamed = std::collections::BTreeSet::new();
    let definitions = |g: &(std::collections::BTreeSet<&str>, std::collections::BTreeSet<&str>, usize)| {
        serde_json::json!({"kinds": [KIND_DEFINITION], "authors": g.0, "#d": g.1}).to_string()
    };
    for (r, _, _) in missing.iter().filter(|m| m.2) {
        if r.d.is_empty() {
            unnamed.insert(r.issuer.as_str());
            continue;
        }
        let size = serde_json::Value::from(r.d.as_str()).to_string().len() + 70;
        if size > FILTER_BYTES {
            continue;
        }
        if group.2 + size > FILTER_BYTES {
            out.push(definitions(&group));
            group = Default::default();
        }
        group.0.insert(&r.issuer);
        group.1.insert(&r.d);
        group.2 += size;
    }
    if !group.0.is_empty() {
        out.push(definitions(&group));
    }
    // many relays do not index empty tag values
    if !unnamed.is_empty() {
        out.push(serde_json::json!({"kinds": [KIND_DEFINITION], "authors": unnamed, "limit": 300}).to_string());
    }
    out
}

/// A relay address written by a stranger: only encrypted ones with a host name.
pub(super) fn stranger_relay(url: &str) -> Option<String> {
    let url = cluster::normalize_relay_url(url)?;
    let u = url::Url::parse(&url).ok()?;
    let local_test = cfg!(test) && u.host_str() == Some("127.0.0.1");
    let named_host = matches!(u.host(), Some(url::Host::Domain(h)) if h.contains('.') && !h.ends_with(".local"));
    (local_test || (u.scheme() == "wss" && named_host && u.username().is_empty() && u.password().is_none())).then_some(url)
}

/// The few relays most likely to have the missing badges: each step takes the
/// one that serves the most badges not yet given `RELAYS_PER_BADGE` relays.
pub(super) fn pick_relays(wanted: &[Vec<String>], skip: &[String], max: usize) -> Vec<String> {
    let mut need = vec![RELAYS_PER_BADGE; wanted.len()];
    let mut all: Vec<&String> = vec![];
    for u in wanted.iter().flatten() {
        if !skip.contains(u) && !all.contains(&u) {
            all.push(u);
        }
    }
    let mut out: Vec<String> = vec![];
    while out.len() < max {
        let score = |u: &String| wanted.iter().zip(&need).filter(|(w, n)| **n > 0 && w.contains(u)).count();
        // the first of equals
        let Some((best, n)) = all.iter().map(|u| (*u, score(u))).rev().max_by_key(|(_, n)| *n) else { break };
        if n == 0 {
            break;
        }
        for (w, n) in wanted.iter().zip(need.iter_mut()) {
            if w.contains(best) {
                *n = n.saturating_sub(1);
            }
        }
        all.retain(|u| *u != best);
        out.push(best.clone());
    }
    out
}

/// Asks one relay we are not connected to and stores what it has.
async fn ask(url: &str, filters: &[String], store: &Store) {
    let work = async {
        let (mut ws, _) = crate::tls::connect_ws(url).await.ok()?;
        let parts = crate::relay::split_req("bd", filters);
        let mut open = parts.len();
        for (id, body) in parts {
            ws.send(Message::text(format!("[\"REQ\",\"{id}\",{body}]"))).await.ok()?;
        }
        let mut read = 0;
        while open > 0 && read < MESSAGES_MAX {
            let Message::Text(t) = ws.next().await?.ok()? else { continue };
            read += 1;
            if t.starts_with("[\"EVENT\"") {
                let _ = store.ingest_from(t.as_str(), url);
            } else if t.starts_with("[\"EOSE\"") || t.starts_with("[\"CLOSED\"") {
                open -= 1;
            }
        }
        let _ = ws.close(None).await;
        Some(())
    };
    let _ = tokio::time::timeout(RELAY_TIMEOUT, work).await;
}

pub(super) async fn ask_all(urls: Vec<String>, filters: &[String], store: &Store) {
    let work = futures_util::stream::iter(urls).for_each_concurrent(CONNECTIONS_AT_ONCE, |u| async move { ask(&u, filters, store).await });
    let _ = tokio::time::timeout(OUTSIDE_TIMEOUT, work).await;
    settle().await;
}

/// nostrdb writes on its own threads, a moment after the answer.
pub(super) async fn settle() {
    tokio::time::sleep(Duration::from_millis(300)).await;
}

/// One opening of a profile.
pub(super) struct Fetch {
    pub owner: String,
    pub store: Arc<Store>,
    pub pool: Arc<RelayPool>,
    pub state: Arc<BadgeState>,
}

impl Fetch {
    fn list(&self) -> Option<FeedNote> {
        BadgeLists::load(&self.store, &self.owner).shown().cloned()
    }

    pub(super) fn person_relays(&self) -> Vec<String> {
        let list: Vec<_> = self.store.relay_list(&self.owner).unwrap_or_default().into_iter().filter(|(u, _, _)| stranger_relay(u).is_some()).collect();
        outside_write_relays(&list, &self.pool.urls(), PERSON_RELAYS)
    }

    /// At launch: waits for the first relays.
    pub(super) async fn connected(&self) {
        for _ in 0..40 {
            let s = self.pool.statuses();
            let waiting = s.iter().any(|s| s.state == ConnState::Connecting);
            if s.iter().any(|s| s.state == ConnState::Connected) || (!s.is_empty() && !waiting) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// Asks our relays and the person's own write relays for lists of theirs.
    pub(super) async fn ask_lists(&self, f: &[String]) {
        let mut ours = f.to_vec();
        let known = self.store.relay_list(&self.owner).is_some();
        if !known {
            ours.push(serde_json::json!({"kinds": [10002], "authors": [self.owner]}).to_string());
        }
        if known {
            tokio::join!(self.pool.query(&ours, POOL_TIMEOUT), ask_all(self.person_relays(), f, &self.store));
        } else {
            self.pool.query(&ours, POOL_TIMEOUT).await;
            settle().await;
            ask_all(self.person_relays(), f, &self.store).await;
        }
    }

    pub(super) async fn run(&self) {
        self.connected().await;
        let asked = AtomicBool::new(false);
        let lists = async {
            let f = [
                serde_json::json!({"kinds": [KIND_LIST], "authors": [self.owner]}).to_string(),
                serde_json::json!({"kinds": [KIND_SET], "authors": [self.owner], "#d": [LEGACY_D]}).to_string(),
            ];
            self.ask_lists(&f).await;
            asked.store(true, Ordering::Release);
        };
        // the first list to arrive is worked on while slower relays still answer
        let first = async {
            loop {
                if let Some(l) = self.list() {
                    self.complete(&l).await;
                    return Some(l.id);
                }
                if asked.load(Ordering::Acquire) {
                    return None;
                }
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
        };
        let (_, first) = tokio::join!(lists, first);
        if let Some(l) = self.list().filter(|l| Some(&l.id) != first.as_ref()) {
            self.complete(&l).await;
        }
    }

    /// Fetches the awards, definitions and issuers a list still lacks: from our
    /// relays, then what they do not have from a few others.
    async fn complete(&self, list: &FeedNote) {
        let now = Timestamp::now().as_secs();
        if self.state.looked.lock().unwrap().get(&self.owner).is_some_and(|(id, at)| *id == list.id && now.abs_diff(*at) < RETRY) {
            return;
        }
        let refs: Vec<BadgeRef> = badge_refs(&list.tags).into_iter().take(MAX_BADGES).collect();
        if self.fill(&refs).await {
            let mut looked = self.state.looked.lock().unwrap();
            if looked.len() >= 500 {
                looked.clear();
            }
            looked.insert(self.owner.clone(), (list.id.clone(), now));
        }
    }

    /// Asks for what these entries lack; true when a relay answered.
    pub(super) async fn fill(&self, refs: &[BadgeRef]) -> bool {
        let lacking = missing(&self.store, refs, &self.owner);
        let mut ask = filters(&lacking);
        let people: std::collections::BTreeSet<&str> = refs.iter().map(|r| r.issuer.as_str()).collect();
        let nameless: Vec<&str> = people.iter().copied().filter(|p| self.store.display_name(p).is_none()).collect();
        if !nameless.is_empty() {
            ask.push(serde_json::json!({"kinds": [0], "authors": nameless}).to_string());
        }
        let unrouted: std::collections::BTreeSet<&str> =
            lacking.iter().map(|m| m.0.issuer.as_str()).filter(|p| self.store.relay_metadata(p).is_none()).collect();
        if !unrouted.is_empty() {
            ask.push(serde_json::json!({"kinds": [10002], "authors": unrouted}).to_string());
        }
        if ask.is_empty() {
            return false;
        }
        let (_, _, answered) = self.pool.query_eose(&ask, POOL_TIMEOUT).await;
        settle().await;
        let lacking = missing(&self.store, refs, &self.owner);
        if !lacking.is_empty() {
            let mut skip = self.pool.urls();
            let mut urls = self.person_relays();
            skip.extend(urls.iter().cloned());
            let wanted: Vec<Vec<String>> = lacking
                .iter()
                .map(|(r, _, _)| {
                    let writes = self.store.relay_list(&r.issuer).unwrap_or_default().into_iter().filter(|l| l.2).map(|l| l.0);
                    r.hints.iter().cloned().chain(writes).filter_map(|u| stranger_relay(&u)).collect()
                })
                .collect();
            urls.extend(pick_relays(&wanted, &skip, OTHER_RELAYS));
            ask_all(urls, &filters(&lacking), &self.store).await;
        }
        answered > 0
    }
}

/// Ends the "being fetched" state however the task ends.
pub(super) struct Running(pub Arc<BadgeState>, pub Arc<AtomicBool>, pub String);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.running.lock().unwrap().remove(&self.2);
        self.1.store(true, Ordering::Release);
    }
}

#[uniffi::export]
impl Engine {
    /// A profile opened: asks for the badges on it that are not stored yet.
    pub fn open_badges(&self, pubkey: String) {
        let Ok(owner) = PublicKey::parse(&pubkey).map(|p| p.to_hex()) else { return };
        if !self.badges.running.lock().unwrap().insert(owner.clone()) {
            return;
        }
        let running = Running(self.badges.clone(), self.dirty.clone(), owner.clone());
        let fetch = Fetch { owner, store: self.store.clone(), pool: self.pool.clone(), state: self.badges.clone() };
        self.rt.spawn(async move {
            let _running = running;
            fetch.run().await;
        });
    }

    /// The badges on a profile, checked, for pictures drawn `px` pixels wide.
    /// While they are fetched, entries not found yet keep their place.
    pub fn profile_badges(&self, pubkey: String, px: u32) -> Vec<ProfileBadge> {
        let Ok(owner) = PublicKey::parse(&pubkey).map(|p| p.to_hex()) else { return vec![] };
        let loading = self.badges.running.lock().unwrap().contains(&owner);
        // read before the data: something arriving meanwhile makes the next call look again
        let key: CacheKey = (
            self.badges.generation.load(Ordering::Acquire),
            self.meta_gen.load(Ordering::Acquire),
            self.cat_gen.load(Ordering::Acquire),
            loading,
        );
        let slot = (owner.clone(), px);
        if let Some((k, v)) = self.badges.cache.lock().unwrap().get(&slot) {
            if *k == key {
                return v.clone();
            }
        }
        let out = self.read_badges(&owner, px, loading);
        let mut cache = self.badges.cache.lock().unwrap();
        if cache.len() >= 16 {
            cache.clear();
        }
        cache.insert(slot, (key, out.clone()));
        out
    }
}

pub(super) enum Checked {
    Shown(ProfileBadge),
    /// the award or the definition was not found
    Unknown(ProfileBadge),
    /// not really awarded, or muted
    Refused,
}

impl Engine {
    pub(super) fn checked_badge(&self, r: &BadgeRef, owner: &str, px: u32, mutes: &Mutes) -> Checked {
        let award = self.store.note(&r.award);
        if mutes.pubkeys.contains(&r.issuer) || award.as_ref().is_some_and(|a| !award_ok(a, r, owner)) {
            return Checked::Refused;
        }
        let mut b = ProfileBadge {
            id: format!("{}:{}", r.award, r.at),
            ready: false,
            name: String::new(),
            description: String::new(),
            thumb: None,
            image: None,
            issuer: r.issuer.clone(),
            issuer_name: String::new(),
            issuer_picture: None,
        };
        let Some(def) = award.and_then(|_| definition(&self.store, &r.issuer, &r.d)) else { return Checked::Unknown(b) };
        b.ready = true;
        let name = one_line(&describe(&def.tags, "name"), NAME_MAX);
        b.name = if name.is_empty() { one_line(&r.d, NAME_MAX) } else { name };
        b.description = describe(&def.tags, "description").trim().chars().take(DESCRIPTION_MAX).collect();
        if mutes.hides(&r.issuer, &format!("{}\n{}", b.name, b.description)) {
            return Checked::Refused;
        }
        (b.thumb, b.image) = pictures(&def.tags, px);
        b.issuer_name = self.name_of(&r.issuer);
        b.issuer_picture = self.picture_of(&r.issuer);
        Checked::Shown(b)
    }

    fn read_badges(&self, owner: &str, px: u32, loading: bool) -> Vec<ProfileBadge> {
        let lists = BadgeLists::load(&self.store, owner);
        let Some(list) = lists.shown() else { return vec![] };
        let mutes = self.mutes();
        let mut out = vec![];
        for r in badge_refs(&list.tags).into_iter().take(MAX_BADGES) {
            let b = match self.checked_badge(&r, owner, px, &mutes) {
                Checked::Shown(b) => b,
                Checked::Unknown(b) if loading => b,
                _ => continue,
            };
            out.push(b);
        }
        out
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::profile_refresh::tests::{relay, until, Shared};
    use super::*;

    pub(in crate::engine) fn event(k: &Keys, kind: u32, tags: &[Vec<String>], at: u64) -> Event {
        let tags: Vec<Tag> = tags.iter().map(|t| Tag::parse(t.iter().map(String::as_str)).unwrap()).collect();
        EventBuilder::new(Kind::from(kind as u16), "").tags(tags).custom_created_at(Timestamp::from(at)).finalize(k).unwrap()
    }

    pub(in crate::engine) fn t(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    pub(in crate::engine) fn hex_of(k: &Keys) -> String {
        k.public_key().to_hex()
    }

    pub(in crate::engine) fn address(k: &Keys, d: &str) -> String {
        format!("30009:{}:{d}", hex_of(k))
    }

    pub(in crate::engine) fn define(k: &Keys, d: &str, name: &str) -> Event {
        event(k, 30009, &[t(&["d", d]), t(&["name", name]), t(&["image", "https://example.com/i.png"])], 100)
    }

    pub(in crate::engine) fn award(k: &Keys, a: &str, to: &str) -> Event {
        event(k, 8, &[t(&["a", a]), t(&["p", to])], 100)
    }

    pub(in crate::engine) fn pair(a: &str, e: &Event) -> [Vec<String>; 2] {
        [t(&["a", a]), t(&["e", &e.id.to_hex()])]
    }

    pub(in crate::engine) fn engine(tag: &str) -> Arc<Engine> {
        let dir = std::env::temp_dir().join(format!("nosnya-badges-{tag}-{}", Keys::generate().public_key()));
        let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
        e.set_fallback_relays(vec!["ws://127.0.0.1:1/".into()]);
        e.configure_cluster(false);
        e
    }

    pub(in crate::engine) fn put(e: &Engine, events: &[&Event]) {
        for ev in events {
            e.store.ingest_own_event(&ev.as_json()).unwrap();
            assert!(e.store.has_note(&ev.id.to_hex()));
        }
        // past the 100 ms ticker, so cached answers are not used
        e.badges.generation.fetch_add(1, Ordering::AcqRel);
    }

    pub(in crate::engine) fn names(e: &Engine, who: &str) -> Vec<String> {
        e.profile_badges(who.into(), 100).into_iter().map(|b| b.name).collect()
    }

    #[test]
    fn only_adjacent_pairs_count_and_keep_their_order() {
        let k = Keys::generate();
        let (a, id) = (address(&k, "x:y:z"), "ab".repeat(32));
        let set = format!("30008:{}:friends", hex_of(&k));
        let tags = vec![
            t(&["d", "profile_badges"]),
            t(&["e", &id]),
            t(&["a", &address(&k, "alone")]),
            t(&["a", &a, "wss://one.example"]),
            t(&["e", &id, "wss://two.example"]),
            t(&["a", &address(&k, "split")]),
            t(&["alt", "?"]),
            t(&["e", &id]),
            t(&["a", &set]),
            t(&["e", &id]),
            t(&["a", &address(&k, "")]),
            t(&["e", &id]),
            t(&["a", &a]),
            t(&["e", &id]),
            t(&["a", &address(&k, "bad id")]),
            t(&["e", "zz"]),
            t(&["a"]),
        ];
        let r = badge_refs(&tags);
        assert_eq!(r.iter().map(|r| (r.at, r.d.as_str())).collect::<Vec<_>>(), [(3, "x:y:z"), (10, "")]);
        assert_eq!(r[0].hints, ["wss://two.example", "wss://one.example"]);
    }

    #[test]
    fn only_badges_really_awarded_to_the_person_are_shown() {
        let e = engine("checks");
        let (owner, issuer, forger) = (Keys::generate(), Keys::generate(), Keys::generate());
        let me = hex_of(&owner);
        let hexd = "0f".repeat(32);
        let mut tags = vec![];
        let mut events = vec![];
        // good ones: plain, empty d, d with colons, d that looks like an id
        for (d, name) in [("plain", "Plain"), ("", "No d"), ("a:b:", "Colons"), (hexd.as_str(), "Hex")] {
            let a = address(&issuer, d);
            let aw = award(&issuer, &a, &me);
            tags.extend(pair(&a, &aw));
            events.extend([define(&issuer, d, name), aw]);
        }
        // awarded by someone else than the issuer
        let a = address(&issuer, "forged");
        let aw = award(&forger, &a, &me);
        tags.extend(pair(&a, &aw));
        events.extend([define(&issuer, "forged", "Forged"), aw]);
        // awarded to someone else
        let a = address(&issuer, "others");
        let aw = award(&issuer, &a, &hex_of(&forger));
        tags.extend(pair(&a, &aw));
        events.extend([define(&issuer, "others", "Others"), aw]);
        // the award is for another badge
        let a = address(&issuer, "gold");
        let aw = award(&issuer, &address(&issuer, "plain"), &me);
        tags.extend(pair(&a, &aw));
        events.extend([define(&issuer, "gold", "Gold"), aw]);
        // the `e` is not an award
        let note = event(&issuer, 1, &[t(&["a", &address(&issuer, "note")]), t(&["p", &me])], 100);
        tags.extend(pair(&address(&issuer, "note"), &note));
        events.extend([define(&issuer, "note", "Note"), note]);
        // no definition, no award
        let a = address(&issuer, "undefined");
        let aw = award(&issuer, &a, &me);
        tags.extend(pair(&a, &aw));
        events.push(aw);
        let lost = award(&issuer, &address(&issuer, "lost"), &me);
        tags.extend(pair(&address(&issuer, "lost"), &lost));
        events.push(define(&issuer, "lost", "Lost"));
        put(&e, &events.iter().collect::<Vec<_>>());
        put(&e, &[&event(&owner, 10008, &tags, 100)]);
        assert_eq!(names(&e, &me), ["Plain", "No d", "Colons", "Hex"]);
        assert_eq!(names(&e, &owner.public_key().to_bech32().unwrap()).len(), 4);

        // an award with a broken signature is never stored
        let mut bad = serde_json::to_value(&lost).unwrap();
        bad["sig"] = "00".repeat(64).into();
        let _ = e.store.ingest_from(&format!("[\"EVENT\",\"x\",{bad}]"), "");
        std::thread::sleep(Duration::from_millis(300));
        put(&e, &[]);
        assert_eq!(names(&e, &me).len(), 4);

        // muted issuer
        e.set_muted_local(hex_of(&issuer), true).unwrap();
        assert!(names(&e, &me).is_empty());
        e.set_muted_local(hex_of(&issuer), false).unwrap();
        e.set_muted_word_local("colons".into(), true).unwrap();
        assert_eq!(names(&e, &me), ["Plain", "No d", "Hex"]);
    }

    #[test]
    fn the_list_written_last_is_shown_and_sets_are_not() {
        let e = engine("forms");
        let (owner, issuer) = (Keys::generate(), Keys::generate());
        let me = hex_of(&owner);
        let mut p = vec![];
        for d in ["old", "new", "set"] {
            let a = address(&issuer, d);
            let aw = award(&issuer, &a, &me);
            put(&e, &[&define(&issuer, d, d), &aw]);
            p.push(pair(&a, &aw));
        }
        let list = |kind: u32, d: Option<&str>, p: &[Vec<String>], at: u64| {
            let mut tags: Vec<Vec<String>> = d.map(|d| t(&["d", d])).into_iter().collect();
            tags.extend_from_slice(p);
            tags.push(t(&["x-unknown", "kept", "as is"]));
            event(&owner, kind, &tags, at)
        };
        put(&e, &[&list(30008, Some("friends"), &p[2], 900)]);
        assert!(names(&e, &me).is_empty());
        let old = list(30008, Some("profile_badges"), &p[0], 100);
        put(&e, &[&old]);
        assert_eq!(names(&e, &me), ["old"]);
        // same second: the new form
        put(&e, &[&list(10008, None, &p[1], 100)]);
        assert_eq!(names(&e, &me), ["new"]);
        put(&e, &[&list(30008, Some("profile_badges"), &p[0], 200)]);
        assert_eq!(names(&e, &me), ["old"]);
        // emptied on purpose
        put(&e, &[&list(10008, None, &[], 300)]);
        assert!(names(&e, &me).is_empty());
        // both forms stay readable as signed
        let l = BadgeLists::load(&e.store, &me);
        assert_eq!(l.current.unwrap().tags, [t(&["x-unknown", "kept", "as is"])]);
        let tags: Vec<Vec<String>> = old.tags.iter().map(|t| t.as_slice().to_vec()).collect();
        assert_eq!(l.legacy.unwrap().tags, tags);
    }

    #[test]
    fn at_most_100_from_the_top() {
        let e = engine("cap");
        let (owner, issuer) = (Keys::generate(), Keys::generate());
        let me = hex_of(&owner);
        let mut tags = vec![];
        for i in 0..105 {
            let d = format!("b{i}");
            let a = address(&issuer, &d);
            let aw = award(&issuer, &a, &me);
            put(&e, &[&define(&issuer, &d, &d), &aw]);
            tags.extend(pair(&a, &aw));
        }
        put(&e, &[&event(&owner, 10008, &tags, 100)]);
        assert_eq!(names(&e, &me), (0..100).map(|i| format!("b{i}")).collect::<Vec<_>>());
    }

    #[test]
    fn pictures_fit_the_size_and_text_is_kept_short() {
        let image = t(&["image", "https://e.com/1024.png", "1024x1024"]);
        let thumb = |n: u32| t(&["thumb", &format!("https://e.com/{n}.png"), &format!("{n}x{n}")]);
        let pick = |tags: &[Vec<String>]| pictures(tags, 108).0.unwrap_or_default();
        assert_eq!(pick(&[image.clone(), thumb(512), thumb(16), thumb(256)]), "https://e.com/256.png");
        assert_eq!(pick(&[image.clone(), thumb(16), t(&["thumb", "https://e.com/t.png"])]), "https://e.com/t.png");
        assert_eq!(pick(&[image.clone(), thumb(16)]), "https://e.com/1024.png");
        assert_eq!(pick(&[image, t(&["thumb", ""])]), "https://e.com/1024.png");
        assert_eq!(pick(&[thumb(16), thumb(32)]), "https://e.com/32.png");
        assert_eq!(pictures(&[t(&["image", "file:///etc/passwd"])], 108), (None, None));
        assert_eq!(one_line(" a\n\tb\u{0} ", 80), "a b");
        assert_eq!(one_line(&"長".repeat(500), NAME_MAX).chars().count(), NAME_MAX);
    }

    #[test]
    fn requests_stay_small_and_relays_few() {
        let k: Vec<Keys> = (0..100).map(|_| Keys::generate()).collect();
        let refs: Vec<(BadgeRef, bool, bool)> = k
            .iter()
            .enumerate()
            .map(|(i, k)| (BadgeRef { at: 0, issuer: hex_of(k), d: format!("{i}{}", "\"".repeat(3000)), award: hex_of(k), hints: vec![] }, true, true))
            .collect();
        let parts = crate::relay::split_req("bd", &filters(&refs));
        assert!(parts.len() > 1);
        assert!(parts.iter().all(|(_, b)| b.len() < 128 * 1024 - 100));

        let w = |v: &[&str]| t(v);
        assert_eq!(pick_relays(&[w(&["a", "b"]), w(&["b", "c"]), w(&["b", "ours"])], &t(&["ours"]), 8), ["b", "a", "c"]);
        let many: Vec<Vec<String>> = (0..100).map(|i| (0..20).map(|j| format!("{i}-{j}")).collect()).collect();
        assert_eq!(pick_relays(&many, &[], OTHER_RELAYS).len(), OTHER_RELAYS);
        assert!(stranger_relay("wss://relay.example.com").is_some());
        for bad in ["ws://relay.example.com", "wss://192.168.0.1", "wss://localhost", "wss://nas.local", "https://example.com"] {
            assert!(stranger_relay(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn missing_parts_come_from_the_hint_and_the_issuers_relay_once() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let (owner, hinted, routed) = (Keys::generate(), Keys::generate(), Keys::generate());
        let me = hex_of(&owner);
        let (a1, a2, a3) = (address(&hinted, "h"), address(&routed, ""), address(&hinted, "gone"));
        let (w1, w2, w3) = (award(&hinted, &a1, &me), award(&routed, &a2, &me), award(&hinted, &a3, &me));
        let store = |v: Vec<Event>| -> Shared<Event> { Arc::new(Mutex::new(v)) };
        let (hint_url, hint_log) = relay(&rt, store(vec![w1.clone(), define(&hinted, "h", "Hinted")]));
        let (write_url, _) = relay(&rt, store(vec![w2.clone(), define(&routed, "", "Routed")]));
        let mut tags = pair(&a1, &w1).to_vec();
        tags[1].push(hint_url.clone());
        tags.extend(pair(&a3, &w3));
        tags.extend(pair(&a2, &w2));
        let main = store(vec![
            event(&owner, 30008, &[vec![t(&["d", "profile_badges"])], tags].concat(), 100),
            event(&routed, 10002, &[t(&["r", &write_url, "write"])], 100),
        ]);
        let (url, log) = relay(&rt, main);
        let e = engine("fetch");
        e.set_fallback_relays(vec![url]);
        e.clone().start();
        e.open_badges(me.clone());
        // the places are known before the badges are
        until("places", || !e.profile_badges(me.clone(), 100).is_empty());
        until("done", || !e.badges.running.lock().unwrap().contains(&me));
        until("both", || names(&e, &me) == ["Hinted", "Routed"]);
        assert!(e.profile_badges(me.clone(), 100).iter().all(|b| b.ready));
        let asked = |l: &Shared<serde_json::Value>, id: &str| l.lock().unwrap().iter().filter(|v| v[0] == "REQ" && v.to_string().contains(id)).count();
        assert_eq!(asked(&log, &w3.id.to_hex()), 1);
        assert_eq!(asked(&hint_log, &w3.id.to_hex()), 1);
        // opened again: only the list is asked for, not what nobody had
        e.open_badges(me.clone());
        until("done again", || !e.badges.running.lock().unwrap().contains(&me));
        assert_eq!(asked(&log, &w3.id.to_hex()), 1);
        assert_eq!(asked(&hint_log, &w3.id.to_hex()), 1);
    }
}
