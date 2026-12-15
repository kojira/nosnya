//! Our follow list (NIP-02 kind 3): the list screen, batch edits, one-step undo
//! and petnames. Edits are applied as a difference onto the newest stored list,
//! so changes made on another device in the meantime are kept.
use super::*;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;

type Tags = Vec<Vec<String>>;
/// (owner, list generation, pubkey -> petname)
type PetnameCache = Option<(String, u64, Arc<HashMap<String, String>>)>;

/// Returned (as the message) when an edit would remove much more than asked.
pub const LARGE_DROP: &str = "フォローが大きく減ります";
const NOT_LOADED: &str = "フォローリストをまだ読み込めていません。少し待ってからもう一度試してください";
const NO_UNDO: &str = "元に戻せる変更がありません";

/// One person in a follow list.
#[derive(uniffi::Record, Clone, PartialEq)]
pub struct Followee {
    pub pubkey: String,
    pub npub: String,
    /// our own petname for them (from our kind 3 only)
    pub petname: Option<String>,
    /// display name from their kind 0 (empty when unknown)
    pub profile_name: String,
    pub username: String,
    pub picture: Option<String>,
    pub nip05: String,
    /// first line of the about text
    pub about: String,
    /// position in the list: higher = followed later
    pub position: u32,
}

#[derive(uniffi::Record, Clone, PartialEq)]
pub struct FollowList {
    pub items: Vec<Followee>,
    /// the list is known (stored, or the relays answered that there is none)
    pub loaded: bool,
    /// created_at of the list shown (0 when none)
    pub created_at: u64,
}

#[derive(uniffi::Record, Clone)]
pub struct PetnameChange {
    pub pubkey: String,
    /// empty removes the petname
    pub petname: String,
}

#[derive(uniffi::Record, Clone)]
pub struct FollowEdit {
    pub remove: Vec<String>,
    pub add: Vec<String>,
    pub petnames: Vec<PetnameChange>,
    /// send even when the result is much smaller than the newest list
    pub allow_large_drop: bool,
}

#[derive(uniffi::Record, Clone, PartialEq)]
pub struct FollowEditResult {
    pub before: u32,
    pub after: u32,
    pub relays: Vec<String>,
}

/// What "元に戻す" would do.
#[derive(uniffi::Record, Clone, PartialEq, Debug)]
pub struct FollowUndo {
    /// people the undo follows again
    pub refollow: u32,
    /// people the undo unfollows
    pub unfollow: u32,
    pub petnames: u32,
}

#[derive(Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct UndoRecord {
    owner: String,
    before: Tags,
    after: Tags,
    before_content: String,
    after_content: String,
}

#[derive(Default)]
pub(super) struct FollowState {
    /// petnames of our newest kind 3
    petnames: Mutex<PetnameCache>,
    /// bumped when our kind 3 changes
    gen: std::sync::atomic::AtomicU64,
    /// id of our newest kind 3 seen by the change ticker
    last_id: Mutex<Option<String>>,
    /// one edit at a time
    editing: Mutex<()>,
}

fn is_p(t: &[String]) -> bool {
    t.first().map(String::as_str) == Some("p") && t.get(1).is_some_and(|p| p.len() == 64 && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn p_of(t: &[String]) -> Option<&str> {
    if is_p(t) { t.get(1).map(String::as_str) } else { None }
}

/// petname of a p tag (4th value), if not empty
fn petname_of(t: &[String]) -> Option<&str> {
    t.get(3).map(String::as_str).map(str::trim).filter(|s| !s.is_empty())
}

/// Sets or clears the petname of a p tag. The relay (3rd value) is kept; a tag
/// with neither goes back to two values.
fn set_petname(t: &mut Vec<String>, petname: &str) {
    let petname = petname.trim();
    if petname.is_empty() {
        t.truncate(3);
        if t.get(2).is_some_and(|r| r.is_empty()) {
            t.truncate(2);
        }
    } else {
        while t.len() < 3 {
            t.push(String::new());
        }
        t.truncate(3);
        t.push(petname.to_string());
    }
}

fn clean_petname(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(64).collect::<String>().trim().to_string()
}

fn p_count(tags: &Tags) -> usize {
    let mut seen = HashSet::new();
    tags.iter().filter_map(|t| p_of(t)).filter(|p| seen.insert(*p)).count()
}

/// Applies an edit to `tags`: removes, appends new people (whole p tags) at
/// the end (newest), and changes petnames. Other tags and their order are kept.
fn apply_edit(mut tags: Tags, remove: &HashSet<String>, add: &[Vec<String>], petnames: &HashMap<String, String>) -> Tags {
    tags.retain(|t| p_of(t).is_none_or(|p| !remove.contains(p)));
    let mut present: HashSet<String> = tags.iter().filter_map(|t| p_of(t)).map(str::to_string).collect();
    for t in add {
        let Some(p) = p_of(t) else { continue };
        if !remove.contains(p) && present.insert(p.to_string()) {
            tags.push(t.clone());
        }
    }
    for t in tags.iter_mut() {
        let Some(p) = p_of(t).map(str::to_string) else { continue };
        if let Some(name) = petnames.get(&p) {
            set_petname(t, name);
        }
    }
    tags
}

/// The edit that turns `from` into `to` (for undo).
fn diff(from: &Tags, to: &Tags) -> (HashSet<String>, Vec<String>, HashMap<String, String>) {
    let pet = |tags: &Tags| -> HashMap<String, String> {
        tags.iter().filter_map(|t| Some((p_of(t)?.to_string(), petname_of(t).unwrap_or("").to_string()))).collect()
    };
    let (a, b) = (pet(from), pet(to));
    let remove: HashSet<String> = a.keys().filter(|p| !b.contains_key(*p)).cloned().collect();
    let add: Vec<String> = to.iter().filter_map(|t| p_of(t)).filter(|p| !a.contains_key(*p)).map(str::to_string).collect();
    let names: HashMap<String, String> = b.iter().filter(|(p, n)| a.get(*p).is_none_or(|o| o != *n)).map(|(p, n)| (p.clone(), n.clone())).collect();
    (remove, add, names)
}

impl UndoRecord {
    fn load(path: &str) -> Option<Self> {
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok())
    }
    fn save(&self, path: &str) {
        if let Ok(j) = serde_json::to_string(self) {
            let tmp = format!("{path}.tmp");
            if std::fs::write(&tmp, j).is_ok() {
                let _ = std::fs::rename(&tmp, path);
            }
        }
    }
}

/// `name@domain` (or `domain`, meaning `_@domain`) -> the NIP-05 lookup URL.
fn nip05_url(addr: &str) -> Option<(String, String)> {
    let addr = addr.trim().trim_start_matches("nostr:");
    let (name, domain) = addr.split_once('@').unwrap_or(("_", addr));
    let ok = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    if !ok(name) || !ok(domain) || !domain.contains('.') || domain.starts_with('.') || domain.ends_with('.') {
        return None;
    }
    let name = name.to_lowercase();
    let scheme = if domain.starts_with("127.0.0.1") || domain.starts_with("localhost") { "http" } else { "https" };
    Some((format!("{scheme}://{domain}/.well-known/nostr.json?name={name}"), name))
}

/// The pubkey for a NIP-05 address (one bounded HTTPS lookup).
fn resolve_nip05(addr: &str) -> Option<String> {
    let (url, name) = nip05_url(addr)?;
    let agent: ureq::Agent = ureq::Agent::config_builder().tls_config(crate::tls::ureq_tls()).timeout_global(Some(Duration::from_secs(8))).max_redirects(0).build().into();
    let body = agent.get(&url).call().ok()?.body_mut().with_config().limit(512 * 1024).read_to_string().ok()?;
    let v: serde_json::Value = serde_json::from_str(&body).ok()?;
    let pk = v.get("names")?.get(&name)?.as_str()?;
    PublicKey::from_hex(pk).ok().map(|p| p.to_hex())
}

impl Engine {
    /// People search: a `name@domain` query is also looked up as NIP-05.
    pub(super) fn resolve_nip05_search(&self, token: u64, query: &str) {
        if !query.contains('@') || nip05_url(query).is_none() {
            return;
        }
        let (q, searches, store, pool, dirty) = (query.to_string(), self.searches.clone(), self.store.clone(), self.pool.clone(), self.dirty.clone());
        self.rt.spawn(async move {
            let found = tokio::task::spawn_blocking(move || resolve_nip05(&q)).await.ok().flatten();
            let Some(pk) = found else { return };
            if store.profile(&pk).is_none() {
                pool.request_once("nip05", &[serde_json::json!({"kinds": [0], "authors": [pk], "limit": 1}).to_string()]);
            }
            if let Some(s) = searches.lock().unwrap().get_mut(&token) {
                s.nip05.push(pk);
            }
            dirty.store(true, Ordering::Release);
        });
    }

    /// Our petnames (pubkey -> petname), cached until our kind 3 changes.
    pub(super) fn petnames(&self) -> Arc<HashMap<String, String>> {
        let Some(me) = self.my_pubkey() else { return Arc::default() };
        let gen = self.follows.gen.load(Ordering::Acquire);
        if let Some((o, g, m)) = self.follows.petnames.lock().unwrap().as_ref() {
            if *o == me && *g == gen {
                return m.clone();
            }
        }
        let map: HashMap<String, String> = self
            .store
            .contact_list(&me)
            .map(|(tags, _, _)| tags.iter().filter_map(|t| Some((p_of(t)?.to_string(), clean_petname(petname_of(t)?)))).filter(|(_, n)| !n.is_empty()).collect())
            .unwrap_or_default();
        let map = Arc::new(map);
        *self.follows.petnames.lock().unwrap() = Some((me, gen, map.clone()));
        map
    }

    pub(super) fn petname(&self, pubkey: &str) -> Option<String> {
        self.petnames().get(pubkey).cloned()
    }

    /// Called by the change ticker when kind 3 events arrive (or the account
    /// changes): names shown everywhere follow our petnames.
    pub(super) fn contacts_maybe_changed(&self) -> bool {
        let id = self.my_pubkey().and_then(|me| self.store.feed(&serde_json::json!({"kinds": [3], "authors": [me]}), 1, None).ok()).and_then(|v| v.into_iter().last()).map(|n| n.id);
        let mut last = self.follows.last_id.lock().unwrap();
        if *last == id {
            return false;
        }
        *last = id;
        drop(last);
        self.my_contacts_changed();
        true
    }

    fn my_contacts_changed(&self) {
        self.follows.gen.fetch_add(1, Ordering::AcqRel);
        self.names.lock().unwrap().clear();
        self.meta_gen.fetch_add(1, Ordering::AcqRel);
        self.dirty.store(true, Ordering::Release);
    }

    fn undo_path(&self) -> String {
        self.follow_undo_path.clone()
    }

    /// Signs and publishes a new version of our list. Waits for a remote signer.
    fn publish_contacts(&self, signer: &Signer, tags: &Tags, content: &str, prev_at: u64) -> Result<Vec<String>, NosnyaError> {
        let parsed: Vec<Tag> = tags.iter().filter_map(|t| Tag::parse(t.iter().map(String::as_str)).ok()).collect();
        // kind 3 stays a plain list (no cluster / client tags), strictly newer than the one it replaces
        let at = Timestamp::now().as_secs().max(prev_at + 1);
        let ev = self.sign_now(EventBuilder::new(Kind::ContactList, content).tags(parsed).custom_created_at(Timestamp::from(at)), signer)?;
        let json = ev.as_json();
        self.store.ingest_own_event(&json)?;
        let sent = self.pool.publish_signed(&ev, &json);
        self.my_contacts_changed();
        Ok(sent)
    }

    /// The newest list: asks the relays first (bounded), then reads the store.
    fn newest_contacts(&self, me: &str) -> Result<(Tags, String, u64), NosnyaError> {
        let f = serde_json::json!({"kinds": [3], "authors": [me], "limit": 1}).to_string();
        let pool = self.pool.clone();
        let connected = pool.statuses().iter().any(|s| s.state == ConnState::Connected);
        if connected {
            self.rt.block_on(async move { pool.query(&[f], Duration::from_secs(4)).await });
        }
        match self.store.contact_list(me) {
            Some(l) => Ok(l),
            None if self.contacts_checked.load(Ordering::Acquire) => Ok((vec![], String::new(), 0)),
            None => Err(NosnyaError::Msg(NOT_LOADED.into())),
        }
    }

    fn edit_contacts(&self, remove: HashSet<String>, add: Vec<Vec<String>>, petnames: HashMap<String, String>, allow_large_drop: bool, keep_content: Option<(String, String)>) -> Result<FollowEditResult, NosnyaError> {
        let _one = self.follows.editing.lock().unwrap();
        let signer = self.keys.lock().unwrap().clone().ok_or_else(|| NosnyaError::Msg("鍵を設定してください".into()))?;
        if matches!(signer, Signer::ReadOnly(_)) {
            return Err(NosnyaError::Msg("閲覧専用のため投稿できません".into()));
        }
        let me = signer.pubkey().to_hex();
        let (tags, content, prev_at) = self.newest_contacts(&me)?;
        let before = p_count(&tags);
        let next = apply_edit(tags.clone(), &remove, &add, &petnames);
        let after = p_count(&next);
        // the newest list has people the edit did not mean to drop: never shrink silently
        let asked = remove.len();
        if !allow_large_drop && before > after && before - after > asked {
            return Err(NosnyaError::Msg(LARGE_DROP.into()));
        }
        if !allow_large_drop && before >= 20 && after * 2 < before {
            return Err(NosnyaError::Msg(LARGE_DROP.into()));
        }
        let content_next = match keep_content {
            // undo: restore the content only when nothing else changed it since
            Some((was, now)) if content == now => was,
            _ => content.clone(),
        };
        if next == tags && content_next == content {
            return Ok(FollowEditResult { before: before as u32, after: after as u32, relays: vec![] });
        }
        let relays = self.publish_contacts(&signer, &next, &content_next, prev_at)?;
        UndoRecord { owner: me, before: tags, after: next, before_content: content, after_content: content_next }.save(&self.undo_path());
        Ok(FollowEditResult { before: before as u32, after: after as u32, relays })
    }
}

#[uniffi::export]
impl Engine {
    /// The follow list of `pubkey` (ours or anyone's), in list order.
    /// Petnames are ours only.
    pub fn follow_list(&self, pubkey: String) -> FollowList {
        let pk = PublicKey::parse(&pubkey).map(|p| p.to_hex()).unwrap_or(pubkey);
        let mine = self.my_pubkey().as_deref() == Some(pk.as_str());
        let Some((tags, _, at)) = self.store.contact_list(&pk) else {
            return FollowList { items: vec![], loaded: mine && self.contacts_checked.load(Ordering::Acquire), created_at: 0 };
        };
        let pets = self.petnames();
        let mut seen = HashSet::new();
        let items = tags
            .iter()
            .filter_map(|t| p_of(t))
            .filter(|p| seen.insert(p.to_string()))
            .enumerate()
            .map(|(i, p)| {
                let info = self.store.profile(p).unwrap_or_default();
                let profile_name = if info.display_name.trim().is_empty() { info.name.clone() } else { info.display_name.clone() };
                Followee {
                    npub: PublicKey::from_hex(p).ok().and_then(|k| k.to_bech32().ok()).unwrap_or_default(),
                    petname: pets.get(p).cloned(),
                    profile_name,
                    username: info.name,
                    picture: if info.picture.is_empty() { None } else { Some(info.picture) },
                    nip05: info.nip05,
                    about: info.about.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").chars().take(120).collect(),
                    position: i as u32,
                    pubkey: p.to_string(),
                }
            })
            .collect();
        FollowList { items, loaded: true, created_at: at }
    }

    /// Changes when the list or the profiles in it change.
    pub fn follow_list_version(&self, pubkey: String) -> String {
        let pk = PublicKey::parse(&pubkey).map(|p| p.to_hex()).unwrap_or(pubkey);
        let at = self.store.contact_list(&pk).map(|l| l.2).unwrap_or(0);
        format!("{at}:{}:{}:{}", self.meta_gen.load(Ordering::Acquire), self.follows.gen.load(Ordering::Acquire), self.contacts_checked.load(Ordering::Acquire))
    }

    /// Asks relays for the profiles of these people (the rows on screen) once.
    pub fn request_profiles(&self, pubkeys: Vec<String>) {
        self.fetch_profiles(pubkeys.iter().take(500).map(String::as_str));
    }

    /// Our own list: asks the relays for its newest version (the list screen).
    pub fn refresh_my_follows(&self) {
        if let Some(me) = self.my_pubkey() {
            self.pool.request_once("follows", &[serde_json::json!({"kinds": [3], "authors": [me], "limit": 1}).to_string()]);
        }
    }

    /// Applies an edit to our newest list and publishes it once (waits for a
    /// remote signer: call off the main thread). Fails with `LARGE_DROP` when
    /// the result would be much smaller and `allow_large_drop` is not set.
    pub fn edit_follows(&self, edit: FollowEdit) -> Result<FollowEditResult, NosnyaError> {
        let parse = |s: &String| PublicKey::parse(s.trim()).map(|p| p.to_hex()).map_err(|e| NosnyaError::Msg(e.to_string()));
        let remove = edit.remove.iter().map(parse).collect::<Result<HashSet<_>, _>>()?;
        let add = edit.add.iter().map(|p| parse(p).map(|p| vec!["p".to_string(), p])).collect::<Result<Vec<_>, _>>()?;
        let mut petnames = HashMap::new();
        for c in &edit.petnames {
            petnames.insert(parse(&c.pubkey)?, clean_petname(&c.petname));
        }
        self.edit_contacts(remove, add, petnames, edit.allow_large_drop, None)
    }

    /// Sets (or clears, with "") our petname for someone we follow.
    pub fn set_petname(&self, pubkey: String, petname: String) -> Result<FollowEditResult, NosnyaError> {
        let pk = PublicKey::parse(pubkey.trim()).map(|p| p.to_hex()).map_err(|e| NosnyaError::Msg(e.to_string()))?;
        let me = self.my_pubkey().unwrap_or_default();
        if !self.store.follows(&me).contains(&pk) {
            return Err(NosnyaError::Msg("フォローしている人にだけ呼び名を付けられます".into()));
        }
        self.edit_contacts(HashSet::new(), vec![], HashMap::from([(pk, clean_petname(&petname))]), false, None)
    }

    /// Our petname for someone (None when not set).
    pub fn my_petname(&self, pubkey: String) -> Option<String> {
        self.petname(&pubkey)
    }

    /// What undoing the last edit made on this device would change.
    pub fn follow_undo(&self) -> Option<FollowUndo> {
        let me = self.my_pubkey()?;
        let r = UndoRecord::load(&self.undo_path()).filter(|r| r.owner == me)?;
        let (remove, add, names) = diff(&r.after, &r.before);
        let changed_names = names.keys().filter(|p| !remove.contains(*p) && !add.contains(p)).count();
        if remove.is_empty() && add.is_empty() && changed_names == 0 {
            return None;
        }
        Some(FollowUndo { refollow: add.len() as u32, unfollow: remove.len() as u32, petnames: changed_names as u32 })
    }

    /// Undoes the last edit made on this device: the reverse difference is
    /// applied to the newest list, so later changes elsewhere are kept.
    pub fn undo_follow_edit(&self) -> Result<FollowEditResult, NosnyaError> {
        let me = self.my_pubkey().ok_or_else(|| NosnyaError::Msg("鍵を設定してください".into()))?;
        let r = UndoRecord::load(&self.undo_path()).filter(|r| r.owner == me).ok_or_else(|| NosnyaError::Msg(NO_UNDO.into()))?;
        let (remove, add, names) = diff(&r.after, &r.before);
        // restored people come back with their old relay / petname
        let restored: HashMap<&str, &Vec<String>> = r.before.iter().filter_map(|t| Some((p_of(t)?, t))).collect();
        let add: Vec<Vec<String>> = add.iter().filter_map(|p| restored.get(p.as_str()).map(|t| (*t).clone())).collect();
        self.edit_contacts(remove, add, names, true, Some((r.before_content.clone(), r.after_content.clone())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine(tag: &str, me: &Keys) -> Arc<Engine> {
        let dir = std::env::temp_dir().join(format!("nosnya-follows-{tag}-{}", me.public_key()));
        let _ = std::fs::remove_dir_all(&dir);
        let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
        e.set_fallback_relays(vec!["ws://localhost:1/".into()]);
        e.configure_cluster(false);
        *e.keys.lock().unwrap() = Some(Signer::Local(me.clone()));
        e
    }

    fn pk() -> String {
        Keys::generate().public_key().to_hex()
    }

    fn store_list(e: &Engine, me: &Keys, tags: &[Vec<&str>], content: &str, at: u64) {
        let parsed: Vec<Tag> = tags.iter().map(|t| Tag::parse(t.iter().copied()).unwrap()).collect();
        let ev = EventBuilder::new(Kind::ContactList, content).tags(parsed).custom_created_at(Timestamp::from(at)).finalize(me).unwrap();
        e.store.ingest_own_event(&ev.as_json()).unwrap();
        e.contacts_maybe_changed();
    }

    fn newest(e: &Engine, me: &Keys) -> (Tags, String, u64) {
        e.store.contact_list(&me.public_key().to_hex()).unwrap()
    }

    #[test]
    fn edit_applies_a_difference_and_keeps_other_tags_content_and_relays() {
        let me = Keys::generate();
        let e = engine("diff", &me);
        let (a, b, c, d) = (pk(), pk(), pk(), pk());
        let at = Timestamp::now().as_secs() - 100;
        store_list(&e, &me, &[vec!["p", &a, "wss://r.example/", "alice"], vec!["t", "nostr"], vec!["p", &b], vec!["p", &c, "wss://c.example/"]], "{\"wss://r.example/\":{}}", at);
        let res = e
            .edit_follows(FollowEdit { remove: vec![b.clone()], add: vec![d.clone()], petnames: vec![PetnameChange { pubkey: c.clone(), petname: "しー".into() }], allow_large_drop: false })
            .unwrap();
        assert_eq!((res.before, res.after), (3, 3));
        let (tags, content, created) = newest(&e, &me);
        assert!(created > at);
        assert_eq!(content, "{\"wss://r.example/\":{}}");
        assert_eq!(
            tags,
            vec![
                vec!["p".to_string(), a.clone(), "wss://r.example/".into(), "alice".into()],
                vec!["t".into(), "nostr".into()],
                vec!["p".into(), c.clone(), "wss://c.example/".into(), "しー".into()],
                vec!["p".into(), d.clone()],
            ]
        );
        let list = e.follow_list(me.public_key().to_hex());
        assert!(list.loaded);
        assert_eq!(list.items.iter().map(|f| f.pubkey.clone()).collect::<Vec<_>>(), vec![a.clone(), c.clone(), d.clone()]);
        assert_eq!(list.items[0].petname.as_deref(), Some("alice"));
        assert_eq!(list.items[2].position, 2);
    }

    #[test]
    fn edit_keeps_changes_made_on_another_device() {
        let me = Keys::generate();
        let e = engine("other", &me);
        let (a, b, other) = (pk(), pk(), pk());
        let at = Timestamp::now().as_secs() - 100;
        store_list(&e, &me, &[vec!["p", &a], vec!["p", &b]], "", at);
        // the screen was opened on this list; another device then added `other`
        store_list(&e, &me, &[vec!["p", &a], vec!["p", &b], vec!["p", &other]], "", at + 1);
        e.edit_follows(FollowEdit { remove: vec![a.clone()], add: vec![], petnames: vec![], allow_large_drop: false }).unwrap();
        let ps: Vec<String> = newest(&e, &me).0.iter().filter_map(|t| p_of(t).map(str::to_string)).collect();
        assert_eq!(ps, vec![b, other]);
    }

    #[test]
    fn edit_is_refused_before_the_list_is_loaded() {
        let me = Keys::generate();
        let e = engine("unloaded", &me);
        let err = e.edit_follows(FollowEdit { remove: vec![], add: vec![pk()], petnames: vec![], allow_large_drop: false }).err().unwrap();
        assert_eq!(err.to_string(), NOT_LOADED);
        assert!(e.store.contact_list(&me.public_key().to_hex()).is_none());
        assert!(!e.follow_list(me.public_key().to_hex()).loaded);
        // the relays answered that there is no list: starting one is fine
        e.contacts_checked.store(true, Ordering::Release);
        e.edit_follows(FollowEdit { remove: vec![], add: vec![pk()], petnames: vec![], allow_large_drop: false }).unwrap();
        assert_eq!(e.follow_list(me.public_key().to_hex()).items.len(), 1);
    }

    #[test]
    fn large_drop_needs_confirmation() {
        let me = Keys::generate();
        let e = engine("drop", &me);
        let people: Vec<String> = (0..40).map(|_| pk()).collect();
        let tags: Vec<Vec<&str>> = people.iter().map(|p| vec!["p", p.as_str()]).collect();
        store_list(&e, &me, &tags, "", Timestamp::now().as_secs() - 100);
        let remove: Vec<String> = people[..25].to_vec();
        let err = e.edit_follows(FollowEdit { remove: remove.clone(), add: vec![], petnames: vec![], allow_large_drop: false }).err().unwrap();
        assert_eq!(err.to_string(), LARGE_DROP);
        assert_eq!(p_count(&newest(&e, &me).0), 40);
        let res = e.edit_follows(FollowEdit { remove, add: vec![], petnames: vec![], allow_large_drop: true }).unwrap();
        assert_eq!((res.before, res.after), (40, 15));
    }

    #[test]
    fn undo_restores_the_previous_state_and_keeps_later_changes() {
        let me = Keys::generate();
        let e = engine("undo", &me);
        let (a, b, c, later) = (pk(), pk(), pk(), pk());
        let at = Timestamp::now().as_secs() - 100;
        store_list(&e, &me, &[vec!["p", &a, "wss://a.example/", "えー"], vec!["p", &b]], "{\"x\":1}", at);
        assert!(e.follow_undo().is_none());
        e.edit_follows(FollowEdit { remove: vec![a.clone()], add: vec![c.clone()], petnames: vec![PetnameChange { pubkey: b.clone(), petname: "びー".into() }], allow_large_drop: false })
            .unwrap();
        assert_eq!(e.follow_undo(), Some(FollowUndo { refollow: 1, unfollow: 1, petnames: 1 }));
        // another device follows someone after our edit
        let (mut tags, content, created) = newest(&e, &me);
        tags.push(vec!["p".into(), later.clone()]);
        let t: Vec<Vec<&str>> = tags.iter().map(|t| t.iter().map(String::as_str).collect()).collect();
        store_list(&e, &me, &t, &content, created + 1);
        e.undo_follow_edit().unwrap();
        let (tags, content, _) = newest(&e, &me);
        assert_eq!(content, "{\"x\":1}");
        assert_eq!(
            tags,
            vec![
                vec!["p".to_string(), b.clone()],
                vec!["p".into(), later.clone()],
                vec!["p".into(), a.clone(), "wss://a.example/".into(), "えー".into()],
            ]
        );
        // undoing again redoes
        assert_eq!(e.follow_undo(), Some(FollowUndo { refollow: 1, unfollow: 1, petnames: 1 }));
    }

    #[test]
    fn petnames_are_read_written_and_shown_first() {
        let me = Keys::generate();
        let e = engine("pet", &me);
        let friend = Keys::generate();
        let fk = friend.public_key().to_hex();
        let profile = EventBuilder::new(Kind::Metadata, "{\"name\":\"friend\",\"display_name\":\"Friend\"}").finalize(&friend).unwrap();
        e.store.ingest_own_event(&profile.as_json()).unwrap();
        let stranger = pk();
        store_list(&e, &me, &[vec!["p", &fk, "wss://f.example/"]], "", Timestamp::now().as_secs() - 100);
        assert_eq!(e.author_name(fk.clone()), "Friend");
        e.set_petname(fk.clone(), "  ともだち ".into()).unwrap();
        assert_eq!(newest(&e, &me).0, vec![vec!["p".to_string(), fk.clone(), "wss://f.example/".into(), "ともだち".into()]]);
        assert_eq!(e.author_name(fk.clone()), "ともだち");
        let p = e.profile(fk.clone());
        assert_eq!(p.name, "ともだち");
        assert_eq!(p.petname.as_deref(), Some("ともだち"));
        assert_eq!(p.profile_name, "Friend");
        let m = e.mention_candidates("とも".into(), vec![], 8);
        assert_eq!(m.first().map(|c| c.pubkey.clone()), Some(fk.clone()));
        assert_eq!(m[0].name, "ともだち");
        // only people we follow get a petname
        assert!(e.set_petname(stranger, "x".into()).is_err());
        // clearing keeps the relay
        e.set_petname(fk.clone(), "".into()).unwrap();
        assert_eq!(newest(&e, &me).0, vec![vec!["p".to_string(), fk.clone(), "wss://f.example/".into()]]);
        assert_eq!(e.author_name(fk.clone()), "Friend");
    }

    #[test]
    fn someone_elses_petnames_are_ignored() {
        let me = Keys::generate();
        let e = engine("theirs", &me);
        let other = Keys::generate();
        let x = pk();
        let ev = EventBuilder::new(Kind::ContactList, "").tag(Tag::parse(["p", &x, "", "their-name"]).unwrap()).finalize(&other).unwrap();
        e.store.ingest_own_event(&ev.as_json()).unwrap();
        let list = e.follow_list(other.public_key().to_hex());
        assert_eq!(list.items.len(), 1);
        assert_eq!(list.items[0].petname, None);
        assert_ne!(e.author_name(x), "their-name");
    }

    #[test]
    fn nip05_addresses() {
        assert_eq!(nip05_url("Bob@example.com").unwrap(), ("https://example.com/.well-known/nostr.json?name=bob".into(), "bob".into()));
        assert_eq!(nip05_url("example.com").unwrap().1, "_");
        assert!(nip05_url("bob").is_none());
        assert!(nip05_url("a b@example.com").is_none());
        assert!(nip05_url("bob@example.com/x").is_none());
    }

    #[test]
    fn petname_tags_keep_or_drop_values() {
        let mut t = vec!["p".to_string(), "k".into()];
        set_petname(&mut t, "n");
        assert_eq!(t, vec!["p", "k", "", "n"]);
        set_petname(&mut t, "");
        assert_eq!(t, vec!["p", "k"]);
        let mut t = vec!["p".to_string(), "k".into(), "wss://r/".into(), "old".into(), "extra".into()];
        set_petname(&mut t, "new");
        assert_eq!(t, vec!["p", "k", "wss://r/", "new"]);
    }

    #[test]
    fn a_long_list_reads_quickly() {
        let me = Keys::generate();
        let e = engine("long", &me);
        let people: Vec<String> = (0..1100).map(|_| pk()).collect();
        let tags: Vec<Vec<&str>> = people.iter().map(|p| vec!["p", p.as_str()]).collect();
        store_list(&e, &me, &tags, "", Timestamp::now().as_secs() - 100);
        let start = std::time::Instant::now();
        let list = e.follow_list(me.public_key().to_hex());
        assert_eq!(list.items.len(), 1100);
        assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
    }
}
