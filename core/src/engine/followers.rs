//! Followers of someone: fetched only while the list screen is open, straight
//! from the relays. Each kind 3 is checked for the person and then dropped
//! (never stored: lists can be ~85 KB each). Only each author's newest list
//! counts, so people who unfollowed later are left out.
use super::*;
use futures_util::{SinkExt, StreamExt};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use tokio_tungstenite::tungstenite::Message;

/// kind 3 lists asked for per relay and page.
const PAGE: usize = 200;
/// authors per "newest list" check (REQ well under 128 KB).
const CHECK_CHUNK: usize = 100;
/// how long one relay may take for one page.
const RELAY_TIMEOUT: Duration = Duration::from_secs(12);
/// extra relays from the person's NIP-65 read list.
const EXTRA_RELAYS: usize = 3;

/// One follower row.
#[derive(uniffi::Record, Clone, PartialEq)]
pub struct Follower {
    pub pubkey: String,
    pub npub: String,
    /// our own petname for them (from our kind 3 only)
    pub petname: Option<String>,
    /// display name from their kind 0 (empty when unknown)
    pub profile_name: String,
    pub username: String,
    pub picture: Option<String>,
    pub nip05: String,
    /// result of an earlier check, if any
    pub nip05_state: crate::nip05::Nip05State,
    /// first line of the about text
    pub about: String,
    pub followed_by_me: bool,
}

#[derive(uniffi::Record, Clone, PartialEq)]
pub struct FollowerPage {
    /// newest follow list first
    pub items: Vec<Follower>,
    /// a page is being fetched
    pub loading: bool,
    /// some relay may have older lists (load more at the bottom)
    pub more: bool,
}

#[derive(Default)]
struct SessionState {
    /// author -> (created_at of their newest list seen, it has the person)
    authors: HashMap<String, (u64, bool)>,
    /// relay -> `until` for the next page (None: nothing older there)
    cursors: HashMap<String, Option<u64>>,
    loading: bool,
}

impl SessionState {
    fn note(&mut self, author: &str, at: u64, has: bool) -> bool {
        match self.authors.get_mut(author) {
            Some(e) if at <= e.0 => false,
            Some(e) => {
                *e = (at, has);
                true
            }
            None => {
                self.authors.insert(author.to_string(), (at, has));
                true
            }
        }
    }

    fn more(&self) -> bool {
        self.cursors.values().any(Option::is_some)
    }
}

struct Session {
    target: String,
    relays: Vec<String>,
    state: Mutex<SessionState>,
    gen: AtomicU64,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

#[derive(Default)]
pub(super) struct FollowerSessions {
    map: Mutex<HashMap<u64, Arc<Session>>>,
    seq: AtomicU64,
}

/// A kind 3 (signature checked) from a relay message, else None.
fn kind3_of(text: &str) -> Option<Event> {
    if !text.starts_with("[\"EVENT\"") {
        return None;
    }
    let RelayMessage::Event { event, .. } = RelayMessage::from_json(text).ok()? else { return None };
    let event = event.into_owned();
    (event.kind == Kind::ContactList && event.verify().is_ok()).then_some(event)
}

fn has_p(event: &Event, target: &str) -> bool {
    event.tags.iter().any(|t| {
        let t = t.as_slice();
        t.first().map(String::as_str) == Some("p") && t.get(1).map(String::as_str) == Some(target)
    })
}

/// One connection: sends each filter as its own REQ and waits for all EOSEs
/// (or the timeout). Every kind 3 goes to `seen` and is dropped. Returns the
/// number of events and the oldest created_at, or None when unreachable.
async fn run_reqs(url: &str, filters: &[String], mut seen: impl FnMut(&Event)) -> Option<(usize, Option<u64>)> {
    let deadline = tokio::time::Instant::now() + RELAY_TIMEOUT;
    let (mut ws, _) = tokio::time::timeout_at(deadline, crate::tls::connect_ws(url)).await.ok()?.ok()?;
    for (i, f) in filters.iter().enumerate() {
        ws.send(Message::text(format!("[\"REQ\",\"fw{i}\",{f}]"))).await.ok()?;
    }
    let (mut n, mut oldest, mut open) = (0usize, None::<u64>, filters.len());
    while open > 0 {
        let Ok(Some(Ok(msg))) = tokio::time::timeout_at(deadline, ws.next()).await else { break };
        let Message::Text(t) = msg else { continue };
        if t.starts_with("[\"EOSE\"") || t.starts_with("[\"CLOSED\"") {
            open -= 1;
        } else if let Some(ev) = kind3_of(t.as_str()) {
            n += 1;
            let at = ev.created_at.as_secs();
            oldest = Some(oldest.map_or(at, |o| o.min(at)));
            seen(&ev);
        }
    }
    for i in 0..filters.len() {
        let _ = ws.send(Message::text(format!("[\"CLOSE\",\"fw{i}\"]"))).await;
    }
    let _ = ws.close(None).await;
    Some((n, oldest))
}

/// Fetches one page into the session: lists with the person on each relay
/// (older than its cursor), then the newest list of every author found, so
/// someone who unfollowed later (maybe on another relay) is not counted.
async fn fetch_page(session: Arc<Session>, dirty: Arc<std::sync::atomic::AtomicBool>) {
    let target = session.target.clone();
    let asks: Vec<(String, Option<u64>)> = {
        let st = session.state.lock().unwrap();
        session.relays.iter().filter_map(|u| match st.cursors.get(u) {
            Some(None) => None,
            Some(Some(until)) => Some((u.clone(), Some(*until))),
            None => Some((u.clone(), None)),
        }).collect()
    };
    let found: Mutex<HashSet<String>> = Mutex::default();
    let pages = asks.iter().map(|(url, until)| {
        let mut f = serde_json::json!({"kinds": [3], "#p": [target], "limit": PAGE});
        if let Some(u) = until {
            f["until"] = (*u).into();
        }
        let (session, target, found, dirty) = (&session, &target, &found, &dirty);
        async move {
            let r = run_reqs(url, &[f.to_string()], |ev| {
                let has = has_p(ev, target);
                if session.state.lock().unwrap().note(&ev.pubkey.to_hex(), ev.created_at.as_secs(), has) {
                    session.gen.fetch_add(1, Ordering::AcqRel);
                    dirty.store(true, Ordering::Release);
                }
                found.lock().unwrap().insert(ev.pubkey.to_hex());
            })
            .await;
            let next = match r {
                // nothing (more) here, or unreachable: do not ask this relay again
                None | Some((0, _)) => None,
                Some((_, oldest)) => oldest.map(|o| o.saturating_sub(1)),
            };
            session.state.lock().unwrap().cursors.insert(url.clone(), next);
        }
    });
    futures_util::future::join_all(pages).await;
    // newest list of each author found, from every relay
    let mut authors: Vec<String> = found.into_inner().unwrap().into_iter().filter(|a| *a != target).collect();
    authors.sort();
    let filters: Vec<String> = authors.chunks(CHECK_CHUNK).map(|c| serde_json::json!({"kinds": [3], "authors": c, "limit": c.len()}).to_string()).collect();
    if !filters.is_empty() {
        let checks = session.relays.iter().map(|url| {
            let (session, target, filters, dirty) = (&session, &target, &filters, &dirty);
            async move {
                run_reqs(url, filters, |ev| {
                    let has = has_p(ev, target);
                    if session.state.lock().unwrap().note(&ev.pubkey.to_hex(), ev.created_at.as_secs(), has) {
                        session.gen.fetch_add(1, Ordering::AcqRel);
                        dirty.store(true, Ordering::Release);
                    }
                })
                .await
            }
        });
        futures_util::future::join_all(checks).await;
    }
    session.state.lock().unwrap().loading = false;
    session.gen.fetch_add(1, Ordering::AcqRel);
    dirty.store(true, Ordering::Release);
}

impl Engine {
    fn follower_session(&self, token: u64) -> Option<Arc<Session>> {
        self.followers.map.lock().unwrap().get(&token).cloned()
    }

    /// Relays used for someone's followers: our connected relays and a few
    /// of their NIP-65 read relays.
    fn follower_relays(&self, target: &str) -> Vec<String> {
        let mut urls: Vec<String> = self.pool.statuses().into_iter().filter(|s| s.state == ConnState::Connected).map(|s| s.url).collect();
        if urls.is_empty() {
            urls = self.pool.urls();
        }
        let extra: Vec<String> = self
            .store
            .relay_list(target)
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, read, _)| *read)
            .map(|(u, _, _)| u)
            .filter(|u| !urls.contains(u))
            .take(EXTRA_RELAYS)
            .collect();
        urls.extend(extra);
        urls
    }

    fn open_followers_on(&self, target: String, relays: Vec<String>) -> u64 {
        let token = self.followers.seq.fetch_add(1, Ordering::AcqRel) + 1;
        let session = Arc::new(Session { target, relays, state: Mutex::default(), gen: AtomicU64::new(0), task: Mutex::new(None) });
        self.followers.map.lock().unwrap().insert(token, session);
        self.more_followers(token);
        token
    }
}

#[uniffi::export]
impl Engine {
    /// Starts fetching the followers of `pubkey` (the list screen opened).
    /// Returns a token for `followers` / `more_followers` / `close_followers`.
    pub fn open_followers(&self, pubkey: String) -> u64 {
        let pk = PublicKey::parse(&pubkey).map(|p| p.to_hex()).unwrap_or(pubkey);
        let relays = self.follower_relays(&pk);
        self.open_followers_on(pk, relays)
    }

    /// Fetches the next (older) page, unless one is being fetched.
    pub fn more_followers(&self, token: u64) {
        let Some(session) = self.follower_session(token) else { return };
        {
            let mut st = session.state.lock().unwrap();
            if st.loading || (!st.cursors.is_empty() && !st.more()) {
                return;
            }
            st.loading = true;
        }
        session.gen.fetch_add(1, Ordering::AcqRel);
        let task = self.rt.spawn(fetch_page(session.clone(), self.dirty.clone()));
        *session.task.lock().unwrap() = Some(task);
    }

    /// The followers found so far.
    pub fn followers(&self, token: u64) -> FollowerPage {
        let Some(session) = self.follower_session(token) else { return FollowerPage { items: vec![], loading: false, more: false } };
        let (mut found, loading, more) = {
            let st = session.state.lock().unwrap();
            let found: Vec<(String, u64)> = st.authors.iter().filter(|(a, (_, has))| *has && **a != session.target).map(|(a, (at, _))| (a.clone(), *at)).collect();
            (found, st.loading, st.more())
        };
        found.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let mine: HashSet<String> = self.my_pubkey().map(|me| self.store.follows(&me).into_iter().collect()).unwrap_or_default();
        let pets = self.petnames();
        let items = found
            .into_iter()
            .map(|(p, _)| {
                let info = self.store.profile(&p).unwrap_or_default();
                Follower {
                    npub: PublicKey::from_hex(&p).ok().and_then(|k| k.to_bech32().ok()).unwrap_or_default(),
                    petname: pets.get(&p).cloned(),
                    profile_name: if info.display_name.trim().is_empty() { info.name.clone() } else { info.display_name.clone() },
                    username: info.name,
                    picture: if info.picture.is_empty() { None } else { Some(info.picture) },
                    nip05_state: self.nip05_state(&p, &info.nip05),
                    nip05: info.nip05,
                    about: info.about.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").chars().take(120).collect(),
                    followed_by_me: mine.contains(&p),
                    pubkey: p,
                }
            })
            .collect();
        FollowerPage { items, loading, more }
    }

    /// Changes when followers, profiles or our follow list change.
    pub fn followers_version(&self, token: u64) -> String {
        let g = self.follower_session(token).map(|s| s.gen.load(Ordering::Acquire)).unwrap_or(0);
        let me = self.my_pubkey().and_then(|me| self.store.contact_list(&me)).map(|l| l.2).unwrap_or(0);
        format!("{g}:{}:{}:{me}", self.nip05.gen(), self.meta_gen.load(Ordering::Acquire))
    }

    /// The list screen closed: stop fetching and forget what was found.
    pub fn close_followers(&self, token: u64) {
        if let Some(session) = self.followers.map.lock().unwrap().remove(&token) {
            if let Some(t) = session.task.lock().unwrap().take() {
                t.abort();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    /// A relay with fixed events: answers REQ (kinds, authors, #p, until,
    /// limit, newest first), counts the connections and REQs it got.
    struct MockRelay {
        url: String,
        reqs: Arc<Mutex<Vec<String>>>,
    }

    fn mock_relay(rt: &tokio::runtime::Runtime, events: Vec<Event>, cap: usize) -> MockRelay {
        let listener = rt.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let url = format!("ws://{}/", listener.local_addr().unwrap());
        let reqs: Arc<Mutex<Vec<String>>> = Arc::default();
        let (events, log) = (Arc::new(events), reqs.clone());
        rt.spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let (events, log) = (events.clone(), log.clone());
                tokio::spawn(async move {
                    let Ok(mut ws) = tokio_tungstenite::accept_async(tcp).await else { return };
                    while let Some(Ok(Message::Text(t))) = ws.next().await {
                        let v: serde_json::Value = serde_json::from_str(t.as_str()).unwrap();
                        if v[0] != "REQ" {
                            continue;
                        }
                        log.lock().unwrap().push(t.to_string());
                        let id = v[1].as_str().unwrap().to_string();
                        let f = Filter::from_json(v[2].to_string()).unwrap();
                        let mut hits: Vec<&Event> = events.iter().filter(|e| f.match_event(e, MatchEventOptions::new())).collect();
                        hits.sort_by_key(|e| std::cmp::Reverse(e.created_at));
                        hits.truncate(f.limit.unwrap_or(usize::MAX).min(cap));
                        for e in hits {
                            let _ = ws.send(Message::text(format!("[\"EVENT\",\"{id}\",{}]", e.as_json()))).await;
                        }
                        let _ = ws.send(Message::text(format!("[\"EOSE\",\"{id}\"]"))).await;
                    }
                });
            }
        });
        MockRelay { url, reqs }
    }

    fn list(k: &Keys, follows: &[&str], at: u64) -> Event {
        let tags: Vec<Tag> = follows.iter().map(|p| Tag::parse(["p", p]).unwrap()).collect();
        EventBuilder::new(Kind::ContactList, "").tags(tags).custom_created_at(Timestamp::from(at)).finalize(k).unwrap()
    }

    fn engine(tag: &str) -> Arc<Engine> {
        let dir = std::env::temp_dir().join(format!("nosnya-followers-{tag}-{}", Keys::generate().public_key()));
        let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
        e.set_fallback_relays(vec!["ws://localhost:1/".into()]);
        e.configure_cluster(false);
        e
    }

    fn wait_done(e: &Engine, token: u64) -> FollowerPage {
        for _ in 0..200 {
            let p = e.followers(token);
            if !p.loading {
                return p;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("followers did not finish");
    }

    fn pks(p: &FollowerPage) -> HashSet<String> {
        p.items.iter().map(|f| f.pubkey.clone()).collect()
    }

    #[test]
    fn only_each_authors_newest_list_counts_across_relays() {
        let e = engine("newest");
        let target = Keys::generate().public_key().to_hex();
        let other = Keys::generate().public_key().to_hex();
        let (a, b, c) = (Keys::generate(), Keys::generate(), Keys::generate());
        // a: an old list with the person on relay 1; a newer one without on relay 2
        // b: follows on both; c: followed, then a newer list without on the same relay
        let r1 = mock_relay(&e.rt, vec![list(&a, &[&target], 100), list(&b, &[&target, &other], 300), list(&c, &[&target], 150), list(&c, &[&other], 250)], 500);
        let r2 = mock_relay(&e.rt, vec![list(&a, &[&other], 200), list(&b, &[&target], 300)], 500);
        let token = e.open_followers_on(target.clone(), vec![r1.url.clone(), r2.url.clone()]);
        let page = wait_done(&e, token);
        assert_eq!(pks(&page), HashSet::from([b.public_key().to_hex()]));
        // a short page may be a relay's own cap: one more (empty) page ends it
        assert!(page.more);
        e.more_followers(token);
        let page = wait_done(&e, token);
        assert_eq!(pks(&page), HashSet::from([b.public_key().to_hex()]));
        assert!(!page.more);
        // the list bodies were never stored
        assert!(e.store.contact_list(&b.public_key().to_hex()).is_none());
        assert!(e.store.contact_list(&a.public_key().to_hex()).is_none());
        // every REQ is small and uses the person or the authors found
        for r in r1.reqs.lock().unwrap().iter().chain(r2.reqs.lock().unwrap().iter()) {
            assert!(r.len() < 128 * 1024);
            assert!(r.contains(&target) || r.contains("authors"));
        }
        e.close_followers(token);
        assert!(e.followers(token).items.is_empty());
    }

    #[test]
    fn pages_go_back_with_until_until_the_relay_has_nothing_older() {
        let e = engine("pages");
        let target = Keys::generate().public_key().to_hex();
        let people: Vec<Keys> = (0..5).map(|_| Keys::generate()).collect();
        let events: Vec<Event> = people.iter().enumerate().map(|(i, k)| list(k, &[&target], 1000 + i as u64 * 10)).collect();
        // the relay caps every answer at 2 events
        let r = mock_relay(&e.rt, events, 2);
        let token = e.open_followers_on(target.clone(), vec![r.url.clone()]);
        let first = wait_done(&e, token);
        assert_eq!(first.items.len(), 2);
        assert!(first.more);
        // newest first
        assert_eq!(first.items[0].pubkey, people[4].public_key().to_hex());
        e.more_followers(token);
        let second = wait_done(&e, token);
        assert_eq!(second.items.len(), 4);
        e.more_followers(token);
        let third = wait_done(&e, token);
        assert_eq!(pks(&third), people.iter().map(|k| k.public_key().to_hex()).collect());
        assert!(third.more, "the relay has not answered empty yet");
        e.more_followers(token);
        let done = wait_done(&e, token);
        assert_eq!(done.items.len(), 5);
        assert!(!done.more);
        let untils: Vec<String> = r.reqs.lock().unwrap().iter().filter(|q| q.contains("#p")).cloned().collect();
        assert_eq!(untils.len(), 4);
        assert!(!untils[0].contains("until"));
        assert!(untils[1].contains("\"until\":1029"));
        e.close_followers(token);
    }

    #[test]
    fn rows_say_whom_we_follow_and_lists_never_count_the_person_themselves() {
        let e = engine("rows");
        let me = Keys::generate();
        *e.keys.lock().unwrap() = Some(Signer::Local(me.clone()));
        let target = me.public_key().to_hex();
        let (friend, stranger) = (Keys::generate(), Keys::generate());
        let mine = list(&me, &[&friend.public_key().to_hex(), &target], 500);
        e.store.ingest_own_event(&mine.as_json()).unwrap();
        let r = mock_relay(&e.rt, vec![list(&friend, &[&target], 100), list(&stranger, &[&target], 200), mine], 500);
        let token = e.open_followers_on(target.clone(), vec![r.url.clone()]);
        let page = wait_done(&e, token);
        assert_eq!(page.items.len(), 2);
        let by: HashMap<String, bool> = page.items.iter().map(|f| (f.pubkey.clone(), f.followed_by_me)).collect();
        assert!(by[&friend.public_key().to_hex()]);
        assert!(!by[&stranger.public_key().to_hex()]);
        e.close_followers(token);
    }

    #[test]
    fn an_unreachable_relay_ends_the_page_without_more() {
        let e = engine("down");
        let target = Keys::generate().public_key().to_hex();
        let token = e.open_followers_on(target, vec!["ws://127.0.0.1:1/".into()]);
        let page = wait_done(&e, token);
        assert!(page.items.is_empty());
        assert!(!page.more);
        e.close_followers(token);
    }

    #[test]
    fn follows_me_reads_their_newest_list() {
        let e = engine("followsme");
        let me = Keys::generate();
        *e.keys.lock().unwrap() = Some(Signer::Local(me.clone()));
        let them = Keys::generate();
        let pk = them.public_key().to_hex();
        assert!(!e.profile(pk.clone()).follows_me, "no list yet");
        e.store.ingest_own_event(&list(&them, &[&me.public_key().to_hex()], 100).as_json()).unwrap();
        assert!(e.profile(pk.clone()).follows_me);
        e.store.ingest_own_event(&list(&them, &[&Keys::generate().public_key().to_hex()], 200).as_json()).unwrap();
        assert!(!e.profile(pk).follows_me, "unfollowed in the newer list");
        // our own profile never says it
        e.store.ingest_own_event(&list(&me, &[&me.public_key().to_hex()], 100).as_json()).unwrap();
        assert!(!e.profile(me.public_key().to_hex()).follows_me);
    }
}
