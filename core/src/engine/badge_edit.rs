//! Choosing which received badges (NIP-58) to wear on our own profile. A save
//! puts only our own changes onto the newest lists the write relays have, and
//! nothing is written when those could not be read for certain.
use super::badges::*;
use super::*;
use crate::store::FeedNote;
use futures_util::{stream::FuturesUnordered, SinkExt, StreamExt};
use std::collections::HashSet;
use std::sync::atomic::Ordering;
use tokio_tungstenite::tungstenite::Message;

type Tags = Vec<Vec<String>>;
/// (key, its `a` and `e` tags)
type Pair = (String, [Vec<String>; 2]);

const NOT_READ: &str = "今付けているバッジをリレーで確かめられませんでした。変更は保存していません。もう一度試してください";
const CHANGED: &str = "保存している間に、別の端末でバッジが変わりました。もう一度保存してください";
const TOO_BIG: &str = "バッジの一覧が大きすぎて保存できません";
/// awards read at a time
const PAGE: usize = 100;
/// a relay that sent this many may have more
const PAGE_FULL: usize = 20;
/// worn badges whose missing parts are looked for
const WORN_MAX: usize = 300;
const READ_TIMEOUT: Duration = Duration::from_secs(12);
/// once enough relays answered, the others get this long
const READ_GRACE: Duration = Duration::from_secs(3);

/// One of our badges on the choosing screen.
#[derive(uniffi::Record, Clone, PartialEq, Debug)]
pub struct OwnBadge {
    /// names this award of this badge in `BadgeEdit`
    pub key: String,
    /// shown on the profile when worn (false: something is missing, or muted)
    pub shown: bool,
    pub badge: ProfileBadge,
}

#[derive(uniffi::Record, Clone, PartialEq, Debug)]
pub struct OwnBadges {
    /// in the order worn; those the profile does not show come last
    pub worn: Vec<OwnBadge>,
    /// received and not worn, newest first
    pub received: Vec<OwnBadge>,
    pub loading: bool,
    /// `more_received_badges` may find older ones
    pub more: bool,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct BadgeEdit {
    /// keys to take off
    pub remove: Vec<String>,
    /// keys to put on, after the others
    pub add: Vec<String>,
}

#[derive(Default)]
pub(super) struct EditState {
    received: Mutex<Received>,
    /// one save at a time
    pub(super) saving: Mutex<()>,
}

#[derive(Default)]
struct Received {
    owner: String,
    pages: usize,
    /// where the next page starts, when there is one
    next: Option<u64>,
}

fn key_of(award: &str, issuer: &str, d: &str) -> String {
    format!("{award}:{KIND_DEFINITION}:{issuer}:{d}")
}

fn parse_key(key: &str) -> Option<BadgeRef> {
    let (award, a) = key.split_once(':')?;
    let (issuer, d) = definition_address(a)?;
    is_hex64(award).then(|| BadgeRef { at: 0, issuer, d, award: award.to_lowercase(), hints: vec![] })
}

/// The key of the pair starting at `i`, if there is one.
fn pair_at(tags: &[Vec<String>], i: usize) -> Option<String> {
    let r = badge_refs(tags.get(i..i + 2)?).pop()?;
    Some(key_of(&r.award, &r.issuer, &r.d))
}

/// (pairs with their keys, everything else), each in order.
fn split(tags: &[Vec<String>]) -> (Vec<Pair>, Tags) {
    let (mut pairs, mut rest) = (vec![], vec![]);
    let mut i = 0;
    while i < tags.len() {
        if let Some(k) = pair_at(tags, i) {
            pairs.push((k, [tags[i].clone(), tags[i + 1].clone()]));
            i += 2;
        } else {
            rest.push(tags[i].clone());
            i += 1;
        }
    }
    (pairs, rest)
}

/// Takes off and appends pairs; every other tag stays where it is.
fn apply(tags: &[Vec<String>], remove: &HashSet<String>, add: &[Pair]) -> Tags {
    let mut out: Tags = vec![];
    let mut present = HashSet::new();
    let mut i = 0;
    while i < tags.len() {
        match pair_at(tags, i) {
            Some(k) => {
                if !remove.contains(&k) {
                    out.extend_from_slice(&tags[i..i + 2]);
                    present.insert(k);
                }
                i += 2;
            }
            None => {
                out.push(tags[i].clone());
                i += 1;
            }
        }
    }
    for (k, pair) in add {
        if !remove.contains(k) && present.insert(k.clone()) {
            out.extend_from_slice(pair);
        }
    }
    out
}

fn is_d(t: &[String]) -> bool {
    t.first().is_some_and(|k| k == "d")
}

/// The other form of the list with the same badges as `made`: its own other
/// tags stay, and those only `made` has are added.
fn same_badges(made: &[Vec<String>], other: &[Vec<String>]) -> Tags {
    let ((pairs, rest), (_, mut out)) = (split(made), split(other));
    for t in rest.into_iter().filter(|t| !is_d(t)) {
        if !out.contains(&t) {
            out.push(t);
        }
    }
    out.extend(pairs.into_iter().flat_map(|p| p.1));
    out
}

fn keys(tags: &[Vec<String>]) -> Vec<String> {
    split(tags).0.into_iter().map(|p| p.0).collect()
}

/// (tags, content) for kind 10008, and for the older form when there is one.
/// None: that form already is as wanted.
type Next = (Option<(Tags, String)>, Option<(Tags, String)>);

fn next_lists(lists: &BadgeLists, remove: &HashSet<String>, add: &[Pair]) -> Next {
    let none = (vec![], String::new());
    let of = |n: &FeedNote| (n.tags.clone(), n.content.clone());
    let base = lists.shown().map(of).unwrap_or(none);
    let made = apply(&base.0, remove, add);
    let form = |own: Option<&FeedNote>| -> Option<(Tags, String)> {
        let n = own?;
        let tags = if keys(&n.tags) == keys(&base.0) { apply(&n.tags, remove, add) } else { same_badges(&made, &n.tags) };
        (tags != n.tags).then(|| (tags, n.content.clone()))
    };
    let current = match &lists.current {
        Some(n) => form(Some(n)),
        // first save in the new form: all of the older one but its `d`
        None if made != base.0 => Some((made.iter().filter(|t| !is_d(t)).cloned().collect(), base.1.clone())),
        None => None,
    };
    (current, form(lists.legacy.as_ref()))
}

pub(super) fn note_of(ev: &Event) -> FeedNote {
    FeedNote {
        id: ev.id.to_hex(),
        pubkey: ev.pubkey.to_hex(),
        created_at: ev.created_at.as_secs(),
        kind: ev.kind.as_u16() as u32,
        content: ev.content.clone(),
        tags: ev.tags.iter().map(|t| t.as_slice().to_vec()).collect(),
    }
}

/// The newer of two versions; relays keep the smaller id of the same second.
pub(super) fn newer(a: Option<FeedNote>, b: Option<FeedNote>) -> Option<FeedNote> {
    match (a, b) {
        (Some(a), Some(b)) => Some(if (b.created_at, &a.id) > (a.created_at, &b.id) { b } else { a }),
        (a, b) => a.or(b),
    }
}

/// The complete answer of a relay we are not connected to.
async fn read_outside(url: &str, filters: &str, max: usize) -> Option<Vec<String>> {
    let (mut ws, _) = crate::tls::connect_ws(url).await.ok()?;
    ws.send(Message::text(format!("[\"REQ\",\"own\",{filters}]"))).await.ok()?;
    let mut out = vec![];
    loop {
        let Message::Text(t) = ws.next().await?.ok()? else { continue };
        if t.starts_with("[\"EVENT\"") && out.len() < max {
            out.push(t.to_string());
        } else if t.starts_with("[\"EOSE\"") {
            let _ = ws.close(None).await;
            return Some(out);
        } else if t.starts_with("[\"EVENT\"") || t.starts_with("[\"CLOSED\"") {
            return None;
        }
    }
}

/// The next version of one of our lists, signed: newer than `prev`, and
/// exactly as asked for.
pub(super) fn sign_list(
    me: &str,
    kind: u32,
    tags: &[Vec<String>],
    content: &str,
    prev: u64,
    sign: &impl Fn(EventBuilder) -> Result<Event, NosnyaError>,
    too_big: &str,
) -> Result<(Event, String), NosnyaError> {
    let parsed = tags.iter().map(|t| Tag::parse(t.iter().map(String::as_str))).collect::<Result<Vec<_>, _>>()?;
    let at = Timestamp::from(Timestamp::now().as_secs().max(prev + 1));
    let ev = sign(EventBuilder::new(Kind::from(kind as u16), content).tags(parsed).custom_created_at(at))?;
    // nothing may be lost on the way through a signer
    let signed = note_of(&ev);
    if signed.tags != tags || signed.content != content || signed.kind != kind || signed.pubkey != me {
        return Err(NosnyaError::Msg("署名アプリが内容を変えたため、保存していません".into()));
    }
    let json = ev.as_json();
    if json.len() > 127_000 {
        return Err(NosnyaError::Msg(too_big.into()));
    }
    Ok((ev, json))
}

impl Engine {
    /// Our events matching `filters` (comma-joined) as the write relays have
    /// them now. None unless more than half of those relays answered in full.
    pub(super) fn read_own(&self, me: &str, filters: &str, max: usize) -> Option<Vec<FeedNote>> {
        self.rt.block_on(async {
            if self.store.relay_metadata(me).is_none() {
                self.pool.query(&[serde_json::json!({"kinds": [10002], "authors": [me]}).to_string()], POOL_TIMEOUT).await;
                settle().await;
            }
            let relays = self.pool.write_relays(me);
            let connected: HashSet<String> = self.pool.statuses().into_iter().filter(|s| s.state == ConnState::Connected).map(|s| s.url).collect();
            let ours = self.pool.urls();
            let mut open: FuturesUnordered<_> = relays
                .iter()
                .map(|u| {
                    let (inside, allowed) = (connected.contains(u), ours.contains(u) || stranger_relay(u).is_some());
                    async move {
                        if inside {
                            self.pool.snapshot_of(u, filters, max).await
                        } else if allowed {
                            read_outside(u, filters, max).await
                        } else {
                            None
                        }
                    }
                })
                .collect();
            let mut stop = tokio::time::Instant::now() + READ_TIMEOUT;
            let (mut answers, mut out) = (0, vec![]);
            while let Ok(Some(answer)) = tokio::time::timeout_at(stop, open.next()).await {
                let Some(raw) = answer else { continue };
                answers += 1;
                for t in raw {
                    let (_, _, ev): (String, String, Event) = serde_json::from_str(&t).ok()?;
                    if ev.pubkey.to_hex() == me && ev.verify().is_ok() {
                        out.push(note_of(&ev));
                    }
                }
                if answers * 2 > relays.len() {
                    stop = stop.min(tokio::time::Instant::now() + READ_GRACE);
                }
            }
            (answers * 2 > relays.len()).then_some(out)
        })
    }

    fn newest_badge_lists(&self, me: &str) -> Result<BadgeLists, NosnyaError> {
        let filters = format!(
            "{},{}",
            serde_json::json!({"kinds": [KIND_LIST], "authors": [me], "limit": 1}),
            serde_json::json!({"kinds": [KIND_SET], "authors": [me], "#d": [LEGACY_D], "limit": 1})
        );
        let read = self.read_own(me, &filters, 8).ok_or_else(|| NosnyaError::Msg(NOT_READ.into()))?;
        let mut lists = BadgeLists::load(&self.store, me);
        for n in read {
            if n.kind == KIND_LIST {
                lists.current = newer(lists.current.take(), Some(n));
            } else if n.kind == KIND_SET && d_of(&n) == LEGACY_D {
                lists.legacy = newer(lists.legacy.take(), Some(n));
            }
        }
        Ok(lists)
    }

    /// `sign` may wait for minutes (a remote signer).
    fn edit_badge_lists(&self, me: &str, edit: &BadgeEdit, sign: impl Fn(EventBuilder) -> Result<Event, NosnyaError>, slow: bool) -> Result<(), NosnyaError> {
        let _one = self.badges.edit.saving.lock().unwrap();
        let remove: HashSet<String> = edit.remove.iter().filter_map(|k| parse_key(k)).map(|r| key_of(&r.award, &r.issuer, &r.d)).collect();
        let mut add = vec![];
        for k in &edit.add {
            // only what was really awarded to us
            let r = parse_key(k).filter(|r| self.store.note(&r.award).is_some_and(|a| award_ok(&a, r, me)));
            let r = r.ok_or_else(|| NosnyaError::Msg("このバッジは付けられません".into()))?;
            let mut e = vec!["e".to_string(), r.award.clone()];
            e.extend(self.store.seen_on(&r.award).into_iter().find(|u| u.starts_with("wss://")));
            add.push((key_of(&r.award, &r.issuer, &r.d), [vec!["a".into(), format!("{KIND_DEFINITION}:{}:{}", r.issuer, r.d)], e]));
        }
        let lists = self.newest_badge_lists(me)?;
        let id = |n: &Option<FeedNote>| n.as_ref().map(|n| n.id.clone());
        let (current, legacy) = next_lists(&lists, &remove, &add);
        let prev = [&lists.current, &lists.legacy].into_iter().flatten().map(|n| n.created_at).max().unwrap_or(0);
        // the new form first: from then on it is the one shown, so a refusal of
        // the second signature leaves the change visible and the save repeatable
        for (kind, next) in [(KIND_LIST, current), (KIND_SET, legacy)] {
            let Some((tags, content)) = next else { continue };
            let (ev, json) = sign_list(me, kind, &tags, &content, prev, &sign, TOO_BIG)?;
            if slow {
                let now = self.newest_badge_lists(me)?;
                let same = if kind == KIND_LIST { id(&now.current) == id(&lists.current) && id(&now.legacy) == id(&lists.legacy) } else { id(&now.legacy) == id(&lists.legacy) };
                if !same {
                    return Err(NosnyaError::Msg(CHANGED.into()));
                }
            }
            self.store.ingest_own_event(&json)?;
            self.pool.publish_signed(&ev, &json);
            self.badges_changed();
        }
        Ok(())
    }

    pub(super) fn badges_changed(&self) {
        self.badges.generation.fetch_add(1, Ordering::AcqRel);
        self.dirty.store(true, Ordering::Release);
    }

    fn worn_refs(&self, me: &str) -> Vec<BadgeRef> {
        BadgeLists::load(&self.store, me).shown().map(|l| badge_refs(&l.tags)).unwrap_or_default()
    }

    /// Newest awards to us in the store, one per badge, and whether there are
    /// more than `max` awards.
    fn received_refs(&self, me: &str, max: usize) -> (Vec<BadgeRef>, bool) {
        let mut found = self.store.feed(&serde_json::json!({"kinds": [KIND_AWARD], "#p": [me]}), max as u32 + 1, None).unwrap_or_default();
        found.reverse();
        let more = found.len() > max;
        found.truncate(max);
        let mut seen = HashSet::new();
        let refs = found
            .iter()
            .filter_map(|n| {
                let (issuer, d) = n.tags.iter().filter_map(|t| named(t, "a")).filter_map(definition_address).find(|(p, _)| *p == n.pubkey)?;
                let r = BadgeRef { at: 0, issuer, d, award: n.id.clone(), hints: self.store.seen_on(&n.id) };
                (award_ok(n, &r, me) && seen.insert((r.issuer.clone(), r.d.clone()))).then_some(r)
            })
            .collect();
        (refs, more)
    }

    fn load_received(&self, first: bool) {
        let Some(me) = self.my_pubkey() else { return };
        // apart from the profile's own loading of the same badges
        let slot = format!("own:{me}");
        if !self.badges.running.lock().unwrap().insert(slot.clone()) {
            return;
        }
        let running = Running(self.badges.clone(), self.dirty.clone(), slot);
        let until = {
            let mut r = self.badges.edit.received.lock().unwrap();
            if first {
                *r = Received { owner: me.clone(), pages: 1, next: None };
                None
            } else if r.owner == me {
                r.pages += 1;
                r.next
            } else {
                return;
            }
        };
        self.badges_changed();
        let fetch = Fetch { owner: me.clone(), store: self.store.clone(), pool: self.pool.clone(), state: self.badges.clone() };
        let weak = self.weak_self();
        self.rt.spawn(async move {
            let _running = running;
            fetch.connected().await;
            if first || until.is_some() {
                let mut f = serde_json::json!({"kinds": [KIND_AWARD], "#p": [me], "limit": PAGE});
                if let Some(u) = until {
                    f["until"] = u.into();
                }
                let f = [f.to_string()];
                // our read relays outside the pool, where awards are delivered
                let ours = fetch.pool.urls();
                let reads: Vec<String> = fetch.store.relay_list(&me).unwrap_or_default().into_iter().filter(|(u, r, _)| *r && !ours.contains(u)).filter_map(|(u, _, _)| stranger_relay(&u)).take(4).collect();
                let outside = async {
                    if first && !reads.is_empty() {
                        ask_all(reads, &f, &fetch.store).await;
                    }
                };
                let (pages, _) = tokio::join!(fetch.pool.query_pages(&f, POOL_TIMEOUT), outside);
                settle().await;
                // no relay may be skipped over: go on from the one that got least far
                let next = pages.iter().filter(|p| p.events.len() >= PAGE_FULL).filter_map(|p| p.events.iter().map(|e| e.1).min()).max();
                let next = next.map(|n| if until.is_some_and(|u| n >= u) { n.saturating_sub(1) } else { n });
                if let Some(e) = weak.upgrade() {
                    let mut r = e.badges.edit.received.lock().unwrap();
                    if r.owner == me {
                        r.next = next;
                    }
                }
            }
            let refs = {
                let Some(e) = weak.upgrade() else { return };
                let pages = e.badges.edit.received.lock().unwrap().pages;
                let mut refs = if first { e.worn_refs(&me).into_iter().take(WORN_MAX).collect() } else { vec![] };
                let muted = e.mutes();
                refs.extend(e.received_refs(&me, pages * PAGE).0.into_iter().filter(|r| !muted.pubkeys.contains(&r.issuer)));
                e.badges_changed();
                refs
            };
            fetch.fill(&refs).await;
        });
    }
}

#[uniffi::export]
impl Engine {
    /// The screen for choosing our badges opened: asks for the lists and for
    /// what we were given.
    pub fn open_own_badges(&self) {
        if let Some(me) = self.my_pubkey() {
            self.open_badges(me);
        }
        self.load_received(true);
    }

    pub fn more_received_badges(&self) {
        self.load_received(false);
    }

    /// Changes when `own_badges` may.
    pub fn own_badges_version(&self) -> String {
        let loading = self.own_badges_loading();
        let g = |a: &std::sync::atomic::AtomicU64| a.load(Ordering::Acquire);
        format!("{}:{}:{}:{loading}", g(&self.badges.generation), g(&self.meta_gen), g(&self.cat_gen))
    }

    /// What we wear and what we were given, for pictures `px` pixels wide.
    pub fn own_badges(&self, px: u32) -> OwnBadges {
        let loading = self.own_badges_loading();
        let Some(me) = self.my_pubkey() else { return OwnBadges { worn: vec![], received: vec![], loading, more: false } };
        let mutes = self.mutes();
        let worn_refs = self.worn_refs(&me);
        let (mut worn, mut hidden) = (vec![], vec![]);
        for r in &worn_refs {
            let key = key_of(&r.award, &r.issuer, &r.d);
            match self.checked_badge(r, &me, px, &mutes) {
                Checked::Shown(b) => worn.push(OwnBadge { key, shown: true, badge: b }),
                _ => {
                    let name = one_line(&r.d, NAME_MAX);
                    let badge = ProfileBadge { id: key.clone(), ready: false, name, description: String::new(), thumb: None, image: None, issuer: r.issuer.clone(), issuer_name: self.name_of(&r.issuer), issuer_picture: None };
                    hidden.push(OwnBadge { key, shown: false, badge });
                }
            }
        }
        worn.append(&mut hidden);
        let (pages, next) = {
            let r = self.badges.edit.received.lock().unwrap();
            if r.owner == me { (r.pages, r.next) } else { (1, None) }
        };
        let (refs, more) = self.received_refs(&me, pages * PAGE);
        let on: HashSet<(&str, &str)> = worn_refs.iter().map(|r| (r.issuer.as_str(), r.d.as_str())).collect();
        let received = refs
            .iter()
            .filter(|r| !on.contains(&(r.issuer.as_str(), r.d.as_str())))
            .filter_map(|r| match self.checked_badge(r, &me, px, &mutes) {
                Checked::Shown(badge) => Some(OwnBadge { key: key_of(&r.award, &r.issuer, &r.d), shown: true, badge }),
                _ => None,
            })
            .collect();
        OwnBadges { worn, received, loading, more: more || next.is_some() }
    }

    /// Saves which badges we wear, once for all changes (waits for a remote
    /// signer: call off the main thread). After an error the same edit can be
    /// sent again.
    pub fn edit_badges(&self, edit: BadgeEdit) -> Result<(), NosnyaError> {
        let signer = self.keys.lock().unwrap().clone().ok_or_else(|| NosnyaError::Msg("鍵を設定してください".into()))?;
        if matches!(signer, Signer::ReadOnly(_)) {
            return Err(NosnyaError::Msg("閲覧専用のため投稿できません".into()));
        }
        let slow = matches!(signer, Signer::Remote(_));
        self.edit_badge_lists(&signer.pubkey().to_hex(), &edit, |b| self.sign_now(b, &signer), slow)
    }
}

impl Engine {
    fn own_badges_loading(&self) -> bool {
        let Some(me) = self.my_pubkey() else { return false };
        let running = self.badges.running.lock().unwrap();
        running.contains(&me) || running.contains(&format!("own:{me}"))
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::badges::tests::*;
    use super::super::profile_refresh::tests::{relay, relay_answering, until, Shared};
    use super::*;
    pub(in crate::engine) use super::note_of;

    pub(in crate::engine) struct World {
        pub e: Arc<Engine>,
        pub me: Keys,
        pub issuer: Keys,
        pub relay: Shared<Event>,
        log: Shared<serde_json::Value>,
        pub rt: tokio::runtime::Runtime,
        /// whether the relay takes what it is sent
        pub takes: Arc<std::sync::atomic::AtomicBool>,
    }

    /// An engine logged in with a throwaway key, on one local relay.
    pub(in crate::engine) fn world(tag: &str) -> World {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let events: Shared<Event> = Arc::default();
        let takes = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let (url, log) = relay_answering(&rt, events.clone(), takes.clone());
        let e = engine(tag);
        let me = Keys::generate();
        *e.keys.lock().unwrap() = Some(Signer::Local(me.clone()));
        e.set_fallback_relays(vec![url]);
        e.clone().start();
        until("connected", || e.pool.statuses().iter().any(|s| s.state == ConnState::Connected));
        World { e, me, issuer: Keys::generate(), relay: events, log, rt, takes }
    }

    impl World {
        fn badge(&self, d: &str) -> [Vec<String>; 2] {
            let a = address(&self.issuer, d);
            let aw = award(&self.issuer, &a, &hex_of(&self.me));
            self.relay.lock().unwrap().extend([define(&self.issuer, d, d), aw.clone()]);
            put(&self.e, &[&define(&self.issuer, d, d), &aw]);
            pair(&a, &aw)
        }
        /// what another client wrote
        pub fn list(&self, kind: u32, tags: &[Vec<String>], content: &str, at: u64) -> Event {
            let tags: Vec<Tag> = tags.iter().map(|t| Tag::parse(t.iter().map(String::as_str)).unwrap()).collect();
            let ev = EventBuilder::new(Kind::from(kind as u16), content).tags(tags).custom_created_at(Timestamp::from(at)).finalize(&self.me).unwrap();
            self.relay.lock().unwrap().push(ev.clone());
            ev
        }
        fn edit(&self, remove: &[&[Vec<String>; 2]], add: &[&[Vec<String>; 2]]) -> Result<(), NosnyaError> {
            self.e.edit_badges(BadgeEdit { remove: remove.iter().map(|p| k(p)).collect(), add: add.iter().map(|p| k(p)).collect() })
        }
        /// events sent to the relay, oldest first
        pub fn sent(&self) -> Vec<FeedNote> {
            std::thread::sleep(Duration::from_millis(200));
            let log = self.log.lock().unwrap();
            log.iter().filter(|v| v[0] == "EVENT").map(|v| note_of(&Event::from_json(v[1].to_string()).unwrap())).collect()
        }
    }

    fn k(p: &[Vec<String>; 2]) -> String {
        format!("{}:{}", p[1][1], p[0][1])
    }

    fn legacy_d() -> Vec<String> {
        t(&["d", "profile_badges"])
    }

    #[test]
    fn taking_off_one_of_28_leaves_everything_else() {
        let w = world("wear28");
        let mut pairs: Vec<[Vec<String>; 2]> = (0..25).map(|i| w.badge(&format!("b{i}"))).collect();
        // three nobody can check any more
        for i in 0..3 {
            let mut p = pair(&address(&w.issuer, &format!("lost{i}")), &award(&w.issuer, &address(&w.issuer, &format!("lost{i}")), &hex_of(&w.me)));
            p[1].push("wss://gone.example".into());
            pairs.push(p);
        }
        let set = t(&["a", &format!("30008:{}:friends", hex_of(&w.me))]);
        let mut tags = vec![legacy_d(), t(&["alt", "my badges", "x"])];
        for (i, p) in pairs.iter().enumerate() {
            tags.extend_from_slice(p);
            if i == 10 {
                tags.push(set.clone());
                tags.push(t(&["e", &"ab".repeat(32)]));
            }
        }
        w.list(30008, &tags, "kept", 100);
        w.edit(&[&pairs[7]], &[]).unwrap();
        let mut want = tags.clone();
        let at = want.iter().position(|t| *t == pairs[7][0]).unwrap();
        want.drain(at..at + 2);
        let sent = w.sent();
        assert_eq!(sent.iter().map(|n| n.kind).collect::<Vec<_>>(), [10008, 30008]);
        assert_eq!(sent[1].tags, want);
        assert_eq!(sent[0].tags, want[1..]);
        assert!(sent.iter().all(|n| n.content == "kept" && n.created_at > 100));
        assert_eq!(keys(&sent[0].tags).len(), 27);

        // the ones that cannot be checked are last, named, and can be taken off
        let own = w.e.own_badges(100);
        assert_eq!(own.worn.len(), 27);
        let last: Vec<_> = own.worn[24..].iter().map(|b| (b.badge.name.as_str(), b.shown)).collect();
        assert_eq!(last, [("lost0", false), ("lost1", false), ("lost2", false)]);
        assert_eq!(own.received.iter().map(|b| b.key.clone()).collect::<Vec<_>>(), [k(&pairs[7])]);
        w.edit(&[&pairs[25]], &[]).unwrap();
        assert_eq!(w.e.own_badges(100).worn.len(), 26);
        // put on again: last
        w.edit(&[], &[&pairs[7]]).unwrap();
        let sent = w.sent();
        assert_eq!(keys(&sent[4].tags).last(), Some(&k(&pairs[7])));
        assert_eq!(keys(&sent[4].tags), keys(&sent[5].tags));
        assert_eq!(keys(&sent[4].tags).len(), 27);
        // nothing to change, nothing signed
        w.edit(&[], &[&pairs[7]]).unwrap();
        assert_eq!(w.sent().len(), 6);
    }

    #[test]
    fn nothing_is_saved_unless_the_lists_were_read() {
        let w = world("unread");
        let a = w.badge("a");
        w.list(10008, &a, "", 100);
        put(&w.e, &[&w.relay.lock().unwrap().last().unwrap().clone()]);
        // two of three write relays are down
        let up = w.e.pool.urls()[0].clone();
        let relays = |urls: &[&str]| {
            let tags: Vec<Vec<String>> = urls.iter().map(|u| t(&["r", u, "write"])).collect();
            event(&w.me, 10002, &tags, Timestamp::now().as_secs() + urls.len() as u64)
        };
        put(&w.e, &[&relays(&[&up, "ws://127.0.0.1:1", "ws://127.0.0.1:2"])]);
        let err = w.edit(&[&a], &[]).unwrap_err();
        assert_eq!(err.to_string(), NOT_READ);
        assert!(w.sent().iter().all(|n| n.kind == 10002));
        assert_eq!(names(&w.e, &hex_of(&w.me)), ["a"]);
        // most of them answer again: the same edit goes through
        let (second, _) = relay(&w.rt, w.relay.clone());
        let list = [t(&["r", &up]), t(&["r", &second]), t(&["r", "ws://127.0.0.1:1"])];
        put(&w.e, &[&event(&w.me, 10002, &list, Timestamp::now().as_secs() + 10)]);
        w.edit(&[&a], &[]).unwrap();
        assert!(names(&w.e, &hex_of(&w.me)).is_empty());
    }

    #[test]
    fn changes_go_onto_what_another_device_saved() {
        let w = world("conflict");
        let (a, b, c) = (w.badge("a"), w.badge("b"), w.badge("c"));
        put(&w.e, &[&w.list(10008, &[a.clone(), b.clone()].concat(), "", 100)]);
        assert_eq!(names(&w.e, &hex_of(&w.me)), ["a", "b"]);
        // not seen here yet
        w.list(10008, &[b.clone(), c.clone()].concat(), "", 200);
        let d = w.badge("d");
        w.edit(&[&b], &[&d]).unwrap();
        assert_eq!(w.sent()[0].tags, [c, d].concat());
    }

    #[test]
    fn each_form_of_the_list() {
        // new only: the older one is not started
        let w = world("newonly");
        let (a, b) = (w.badge("a"), w.badge("b"));
        w.list(10008, &a, "", 100);
        w.edit(&[], &[&b]).unwrap();
        assert_eq!(w.sent().iter().map(|n| n.kind).collect::<Vec<_>>(), [10008]);
        // neither: the first list
        let w = world("none");
        let a = w.badge("a");
        w.edit(&[], &[&a]).unwrap();
        assert_eq!(w.sent().iter().map(|n| (n.kind, n.tags.clone())).collect::<Vec<_>>(), [(10008, a.to_vec())]);
        // both, different: the one written last is what is worn
        let w = world("both");
        let (a, b, c) = (w.badge("a"), w.badge("b"), w.badge("c"));
        let own = t(&["x-old", "1"]);
        w.list(30008, &[vec![legacy_d(), own.clone()], a.to_vec()].concat(), "old", 100);
        w.list(10008, &[vec![t(&["x-new", "2"])], b.to_vec()].concat(), "new", 200);
        w.edit(&[], &[&c]).unwrap();
        let sent = w.sent();
        assert_eq!(sent[0].tags, [vec![t(&["x-new", "2"])], b.to_vec(), c.to_vec()].concat());
        assert_eq!(sent[1].tags, [vec![legacy_d(), own, t(&["x-new", "2"])], b.to_vec(), c.to_vec()].concat());
        assert_eq!((sent[0].content.as_str(), sent[1].content.as_str()), ("new", "old"));
    }

    #[test]
    fn a_refused_signature_can_be_asked_for_again() {
        let w = world("refused");
        let (a, b) = (w.badge("a"), w.badge("b"));
        w.list(30008, &[vec![legacy_d()], a.to_vec(), b.to_vec()].concat(), "", 100);
        let me = hex_of(&w.me);
        let edit = BadgeEdit { remove: vec![k(&a)], add: vec![] };
        let asked = std::cell::Cell::new(0);
        let signer = |allowed: usize| {
            asked.set(0);
            let (asked, keys) = (&asked, w.me.clone());
            move |b: EventBuilder| {
                asked.set(asked.get() + 1);
                if asked.get() > allowed { Err(NosnyaError::Msg("no".into())) } else { Ok(b.finalize(&keys)?) }
            }
        };
        assert!(w.e.edit_badge_lists(&me, &edit, signer(0), true).is_err());
        assert!(w.sent().is_empty());
        // only the first of two
        assert!(w.e.edit_badge_lists(&me, &edit, signer(1), true).is_err());
        assert_eq!(names(&w.e, &me), ["b"]);
        assert_eq!(w.sent().len(), 1);
        // again: only the one still missing is asked for
        w.e.edit_badge_lists(&me, &edit, signer(9), true).unwrap();
        assert_eq!(asked.get(), 1);
        let sent = w.sent();
        assert_eq!(sent.iter().map(|n| n.kind).collect::<Vec<_>>(), [10008, 30008]);
        assert_eq!(sent[1].tags, [vec![legacy_d()], b.to_vec()].concat());
    }

    #[test]
    fn a_change_elsewhere_while_signing_is_not_overwritten() {
        let w = world("whilesigning");
        let (a, b) = (w.badge("a"), w.badge("b"));
        w.list(10008, &a, "", 100);
        let me = hex_of(&w.me);
        let edit = BadgeEdit { remove: vec![k(&a)], add: vec![] };
        let err = w.e.edit_badge_lists(&me, &edit, |x| {
            w.list(10008, &[a.clone(), b.clone()].concat(), "", 200);
            Ok(x.finalize(&w.me)?)
        }, true);
        assert_eq!(err.unwrap_err().to_string(), CHANGED);
        assert!(w.sent().is_empty());
        w.edit(&[&a], &[]).unwrap();
        assert_eq!(w.sent()[0].tags, b);
    }

    #[test]
    fn received_badges_are_checked_and_never_worn_by_themselves() {
        let w = world("received");
        let good = w.badge("good");
        let (me, other) = (hex_of(&w.me), Keys::generate());
        // someone else's badge, no definition, muted issuer
        let forged = award(&other, &address(&w.issuer, "good2"), &me);
        let undefined = award(&w.issuer, &address(&w.issuer, "undefined"), &me);
        let muted = Keys::generate();
        let spam = award(&muted, &address(&muted, "spam"), &me);
        w.relay.lock().unwrap().extend([define(&w.issuer, "good2", "good2"), forged.clone(), undefined, spam, define(&muted, "spam", "spam")]);
        w.e.set_muted_local(hex_of(&muted), true).unwrap();
        w.e.open_own_badges();
        until("loaded", || !w.e.own_badges(100).loading);
        let own = w.e.own_badges(100);
        assert!(own.worn.is_empty() && !own.more);
        assert_eq!(own.received.iter().map(|b| b.key.clone()).collect::<Vec<_>>(), [k(&good)]);
        assert!(w.sent().is_empty());
        let bad = format!("{}:{}", forged.id.to_hex(), address(&w.issuer, "good2"));
        assert!(w.e.edit_badges(BadgeEdit { remove: vec![], add: vec![bad] }).is_err());
        // read-only: nothing can be changed
        *w.e.keys.lock().unwrap() = Some(Signer::ReadOnly(w.me.public_key()));
        assert!(w.edit(&[], &[&good]).is_err());
        assert!(w.sent().is_empty());
    }

    #[test]
    fn older_received_badges_load_on_request() {
        let w = world("pages");
        let me = hex_of(&w.me);
        for i in 0..130u64 {
            let (d, a) = (format!("b{i}"), address(&w.issuer, &format!("b{i}")));
            w.relay.lock().unwrap().extend([define(&w.issuer, &d, &d), event(&w.issuer, 8, &[t(&["a", &a]), t(&["p", &me])], 1000 + i)]);
        }
        w.e.open_own_badges();
        until("first", || !w.e.own_badges(100).loading);
        let own = w.e.own_badges(100);
        assert_eq!((own.received.len(), own.more), (100, true));
        assert_eq!(own.received[0].badge.name, "b129");
        w.e.more_received_badges();
        until("second", || !w.e.own_badges(100).loading);
        assert_eq!(w.e.own_badges(100).received.len(), 130);
    }
}
