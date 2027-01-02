//! Names and pictures of the people on screen are asked for again now and then,
//! so a changed profile shows without opening it.
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use super::*;

/// Seconds before the same person is asked about again.
const EVERY: u64 = 600;
pub(super) const MAX_PEOPLE: usize = 100;

/// Who was asked about, and when (unix seconds; keeps counting while the app sleeps).
#[derive(Default)]
pub(crate) struct ProfileRefresh(HashMap<String, u64>);

impl ProfileRefresh {
    /// Those to ask about now; they count as asked from here on.
    pub(super) fn take(&mut self, people: Vec<String>, now: u64) -> Vec<String> {
        self.0.retain(|_, at| now.abs_diff(*at) < EVERY);
        let mut seen = HashSet::new();
        let due: Vec<String> = people
            .into_iter()
            .filter(|p| p.len() == 64 && p.bytes().all(|b| b.is_ascii_hexdigit()) && !self.0.contains_key(p) && seen.insert(p.clone()))
            .take(MAX_PEOPLE)
            .collect();
        self.0.extend(due.iter().map(|p| (p.clone(), now)));
        due
    }

    /// They were not answered about: due at once.
    pub(super) fn forget(&mut self, people: &[String]) {
        for p in people {
            self.0.remove(p);
        }
    }
}

#[uniffi::export]
impl Engine {
    /// The people on screen (hex pubkeys): ask the relays once, in the background,
    /// for their current profiles. Changes arrive like any other profile.
    /// False when nothing was asked (try again later): no relay is connected, or
    /// with `wait_for_all` some are still connecting (the fastest one alone may
    /// have an old profile).
    pub fn refresh_profiles(&self, pubkeys: Vec<String>, wait_for_all: bool) -> bool {
        self.ask_about_people(&self.profile_refresh, pubkeys, wait_for_all, true, |people| serde_json::json!({"kinds": [0], "authors": people}))
    }
}

impl Engine {
    /// One request to the relays in use about those of `pubkeys` that are due.
    /// `again`: when no relay answers they are due at once.
    pub(super) fn ask_about_people(&self, asked: &Arc<Mutex<ProfileRefresh>>, pubkeys: Vec<String>, wait_for_all: bool, again: bool, filter: impl Fn(&[String]) -> serde_json::Value) -> bool {
        if self.connected_relays() == 0 || (wait_for_all && self.pool.statuses().iter().any(|s| s.state == ConnState::Connecting)) {
            return false;
        }
        let due = asked.lock().unwrap().take(pubkeys, Timestamp::now().as_secs());
        if due.is_empty() {
            return true;
        }
        let (pool, asked, f) = (self.pool.clone(), asked.clone(), filter(&due).to_string());
        self.rt.spawn(async move {
            let (_, _, answered) = pool.query_eose(&[f], Duration::from_secs(10)).await;
            if again && answered == 0 {
                asked.lock().unwrap().forget(&due);
            }
        });
        true
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    #[test]
    fn once_in_ten_minutes_and_at_most_100() {
        let people: Vec<String> = (0..150).map(|i| format!("{i:064x}")).collect();
        let mut r = ProfileRefresh::default();
        assert_eq!(r.take(vec![people[0].clone(), people[0].clone(), "x".into(), "z".repeat(64)], 1000), people[..1]);
        assert!(r.take(people[..1].to_vec(), 1599).is_empty());
        assert_eq!(r.take(people[..1].to_vec(), 1600), people[..1]);
        assert_eq!(r.take(people.clone(), 1601), people[1..101]);
        assert_eq!(r.take(people.clone(), 1602), people[101..]);
    }

    pub(in crate::engine) type Shared<T> = Arc<Mutex<Vec<T>>>;

    /// A relay with a list of events that can grow; logs what it is sent.
    pub(in crate::engine) fn relay(rt: &tokio::runtime::Runtime, events: Shared<Event>) -> (String, Shared<serde_json::Value>) {
        relay_sending(rt, events, usize::MAX)
    }

    /// A relay that answers what it is sent: taken or refused.
    pub(in crate::engine) fn relay_answering(rt: &tokio::runtime::Runtime, events: Shared<Event>, takes: Arc<std::sync::atomic::AtomicBool>) -> (String, Shared<serde_json::Value>) {
        relay_with(rt, events, usize::MAX, Some(takes))
    }

    /// The same, but it sends `cap` events per filter at most, whatever is asked for.
    pub(in crate::engine) fn relay_sending(rt: &tokio::runtime::Runtime, events: Shared<Event>, cap: usize) -> (String, Shared<serde_json::Value>) {
        relay_with(rt, events, cap, None)
    }

    fn relay_with(rt: &tokio::runtime::Runtime, events: Shared<Event>, cap: usize, takes: Option<Arc<std::sync::atomic::AtomicBool>>) -> (String, Shared<serde_json::Value>) {
        let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let url = format!("ws://{}/", listener.local_addr().unwrap());
        let log: Shared<serde_json::Value> = Arc::default();
        let got = log.clone();
        rt.spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let (events, got, takes) = (events.clone(), got.clone(), takes.clone());
                tokio::spawn(async move {
                    let Ok(mut ws) = tokio_tungstenite::accept_async(tcp).await else { return };
                    while let Some(Ok(Message::Text(t))) = ws.next().await {
                        let v: serde_json::Value = serde_json::from_str(t.as_str()).unwrap();
                        got.lock().unwrap().push(v.clone());
                        if let Some(takes) = takes.as_ref().filter(|_| v[0] == "EVENT") {
                            let ok = takes.load(std::sync::atomic::Ordering::Acquire);
                            let _ = ws.send(Message::text(serde_json::json!(["OK", v[1]["id"], ok, if ok { "" } else { "invalid: no" }]).to_string())).await;
                        }
                        if v[0] != "REQ" {
                            continue;
                        }
                        let filters: Vec<Filter> = v.as_array().unwrap()[2..].iter().map(|f| Filter::from_json(f.to_string()).unwrap()).collect();
                        // the newest of each filter, up to its limit
                        let mut hits: Vec<Event> = vec![];
                        for f in &filters {
                            let mut m: Vec<Event> = events.lock().unwrap().iter().filter(|e| f.match_event(e, MatchEventOptions::new())).cloned().collect();
                            m.sort_by_key(|e| std::cmp::Reverse(e.created_at));
                            m.truncate(f.limit.unwrap_or(usize::MAX).min(cap));
                            hits.extend(m);
                        }
                        for e in hits {
                            let _ = ws.send(Message::text(format!("[\"EVENT\",{},{}]", v[1], e.as_json()))).await;
                        }
                        let _ = ws.send(Message::text(format!("[\"EOSE\",{}]", v[1]))).await;
                    }
                });
            }
        });
        (url, log)
    }

    pub(in crate::engine) fn until(what: &str, ok: impl Fn() -> bool) {
        for _ in 0..2400 {
            if ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("{what}");
    }

    #[test]
    fn a_changed_profile_reaches_the_rows_and_an_old_one_does_not() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let who = Keys::generate();
        let pk = who.public_key().to_hex();
        let now = Timestamp::now().as_secs();
        let profile = |name: &str, at: u64| {
            let c = serde_json::json!({"name": name, "picture": format!("https://example.com/{name}.png")}).to_string();
            EventBuilder::new(Kind::Metadata, c).custom_created_at(Timestamp::from(at)).finalize(&who).unwrap()
        };
        let note = EventBuilder::new(Kind::TextNote, "hi").custom_created_at(Timestamp::from(now - 50)).finalize(&who).unwrap();
        let events: Shared<Event> = Arc::new(Mutex::new(vec![]));
        let (url, log) = relay(&rt, events.clone());

        let dir = std::env::temp_dir().join(format!("nosnya-profile-refresh-{pk}"));
        let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
        e.configure_cluster(false);
        // not connected: nothing is asked, and nobody counts as asked
        assert!(!e.refresh_profiles(vec![pk.clone()], true));
        assert!(e.profile_refresh.lock().unwrap().0.is_empty());

        e.set_fallback_relays(vec![url]);
        e.clone().start();
        until("connected", || e.connected_relays() == 1);
        for ev in [&note, &profile("before", now - 40)] {
            e.store.ingest_from(&format!("[\"EVENT\",\"x\",{}]", ev.as_json()), "").unwrap();
        }
        let shown = || e.feed(format!("user:{pk}"), 10, None).first().map(|r| (r.author.clone(), r.picture.clone().unwrap_or_default()));
        let is = |name: &str| shown() == Some((name.to_string(), format!("https://example.com/{name}.png")));
        until("first name", || is("before"));

        let asked = || log.lock().unwrap().iter().filter(|v| v[0] == "REQ" && v[2]["kinds"] == serde_json::json!([0]) && v[2]["authors"] == serde_json::json!([pk])).map(|v| v[1].clone()).collect::<Vec<_>>();
        let closed = |id: &serde_json::Value| log.lock().unwrap().iter().any(|v| v[0] == "CLOSE" && v[1] == *id);
        let version = e.feed_version(format!("user:{pk}"));
        events.lock().unwrap().push(profile("after", now - 10));
        assert!(e.refresh_profiles(vec![pk.clone()], true));
        until("new name and picture", || is("after"));
        assert_ne!(e.feed_version(format!("user:{pk}")), version, "the list is told to redraw");
        assert_eq!(e.profile(pk.clone()).name, "after");
        until("closed once answered", || asked().len() == 1 && closed(&asked()[0]));

        // again right away: not asked
        assert!(e.refresh_profiles(vec![pk.clone()], true));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(asked().len(), 1);

        // a relay that only has an older profile
        *events.lock().unwrap() = vec![profile("ancient", now - 1000)];
        e.profile_refresh.lock().unwrap().0.clear();
        assert!(e.refresh_profiles(vec![pk.clone()], true));
        let stored = serde_json::json!({"kinds": [0], "authors": [pk]});
        until("the old one was stored", || e.store.feed(&stored, 10, None).unwrap().iter().any(|n| n.created_at == now - 1000));
        std::thread::sleep(Duration::from_millis(300));
        assert!(is("after"), "{:?}", shown());
        assert_eq!(e.profile(pk.clone()).name, "after");
        drop(e);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
