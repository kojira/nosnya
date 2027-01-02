//! Which relays to use: members of the cluster while it is on, our own list while
//! it is off. For the moment it takes to ask the seed the relays in use stay as they
//! are, so posting and reading go on. No single slow relay holds up the choice.
use std::collections::VecDeque;
use std::sync::atomic::Ordering;

use futures_util::stream::{self, FuturesUnordered, StreamExt};
use tokio::time::{sleep_until, Instant};

use super::*;
use crate::cluster::{Query, Report};
use crate::discovery::{self, Collected};

/// Ask the relays in use too when the seed has not led to a choice by then.
const SPARES_AFTER: Duration = Duration::from_secs(2);
/// Without a usable member by then (or once the seed has answered), move to the default
/// relays and go on asking the spares; members found later are still moved to.
const SETTLE_AFTER: Duration = Duration::from_secs(4);
const SPARES_AT_ONCE: usize = 6;
/// Members remembered from before that are asked along with the seed.
const KNOWN_ASKED: usize = 3;
const NIP11_AT_ONCE: usize = 8;
/// Choose without the relays whose NIP-11 takes longer (they are added at the end).
const NIP11_WAIT: Duration = Duration::from_secs(2);
/// Then choose from what is there (one relay takes at most 8 + 8 s, NIP-11 6 s).
const DEADLINE: Duration = Duration::from_secs(25);

impl Engine {
    pub(super) async fn refresh_cluster_inner(self: Arc<Self>) {
        // the newest run decides: older ones stop here and close their connections
        let (mut newer, turn, enabled) = {
            let c = self.cluster.lock().unwrap();
            c.turn.send_modify(|t| *t += 1);
            let newer = c.turn.subscribe();
            let turn = *newer.borrow();
            (newer, turn, c.enabled)
        };
        if enabled {
            tokio::select! {
                _ = newer.changed() => {}
                _ = self.find_members(turn) => {}
            }
            return;
        }
        // cluster off: the user's own NIP-65 relays, else the defaults
        let fallback = self.fallback_relays();
        let (relays, status) = match self.nip65_relays() {
            Some(r) if !r.is_empty() => {
                let n = r.len();
                (r, format!("クラスタはオフ。あなたのリレーリスト（NIP-65）の {n} 台を使用"))
            }
            _ if self.my_pubkey().is_some() => (fallback, "クラスタはオフ。リレーリスト（NIP-65）が見つからないため、既定のリレーを使用".to_string()),
            _ => (fallback, "クラスタはオフ。既定のリレーを使用".to_string()),
        };
        self.use_relays(turn, &relays, true, |c| {
            c.using_cluster = false;
            c.active.clear();
            c.status = status;
        });
    }

    /// Ask for the operators' reports and move to the members as soon as enough is known.
    async fn find_members(&self, turn: u64) {
        let start = Instant::now();
        let normal = |u: &str| cluster::normalize_relay_url(u).unwrap_or_else(|| u.to_string());
        let (name, seed, using, known, switching) = {
            let c = self.cluster.lock().unwrap();
            let known: Vec<String> = c.rows.iter().take(KNOWN_ASKED).map(|r| r.url.clone()).collect();
            (c.name.clone(), normal(&c.seed), c.using_cluster, known, c.switching)
        };
        // the seed first; the relays in use may carry the reports too
        let mut first = vec![seed];
        let mut spare = vec![];
        for u in if using { self.pool.urls() } else { known } {
            if !first.contains(&u) {
                first.push(u);
            }
        }
        // connected ones first: they are likely to answer
        let mut in_use = self.pool.statuses();
        in_use.sort_by_key(|s| s.state != ConnState::Connected);
        for s in in_use {
            if !first.contains(&s.url) {
                spare.push(s.url);
            }
        }
        let name = &name;
        let ask = |url: String| async move {
            let mut c = Collected::default();
            let _ = discovery::fetch_reports(&url, Some(name), &mut c).await;
            c
        };
        let mut asking: FuturesUnordered<_> = first.into_iter().map(ask).collect();
        let mut spares = Some(Box::pin(stream::iter(spare).map(ask).buffer_unordered(SPARES_AT_ONCE)));
        let mut use_spares = false;
        let mut found = Collected::default();
        // NIP-11 `self` still to be read
        let mut unread: VecDeque<String> = VecDeque::new();
        let mut seen = std::collections::HashSet::new();
        let mut reading = FuturesUnordered::new();
        let mut read_until: Option<Instant> = None;
        // on the members already: decide once, when everything is in (a choice from
        // half the reports could drop a relay that is fine)
        let mut decided = using;
        let mut settled = using;
        let mut news = false;
        loop {
            while reading.len() < NIP11_AT_ONCE {
                let Some(url) = unread.pop_front() else { break };
                read_until.get_or_insert(Instant::now() + NIP11_WAIT);
                reading.push(tokio::task::spawn_blocking(move || {
                    let key = discovery::fetch_nip11_self(&url);
                    (url, key)
                }));
            }
            let all_read = reading.is_empty() && unread.is_empty();
            let waited = read_until.is_some_and(|t| Instant::now() >= t);
            if news && !decided && (all_read || waited) {
                news = false;
                decided = self.choose_members(turn, name, &found, false, switching);
            }
            if !decided && !settled && ((asking.is_empty() && all_read) || Instant::now() >= start + SETTLE_AFTER) {
                settled = true;
                decided = self.choose_members(turn, name, &found, true, switching);
            }
            if decided {
                spares = None;
            }
            if asking.is_empty() && all_read {
                if spares.is_none() {
                    break;
                }
                use_spares = true;
            }
            let got = tokio::select! {
                _ = sleep_until(start + DEADLINE) => break,
                _ = sleep_until(start + SPARES_AFTER), if !use_spares => {
                    use_spares = true;
                    continue;
                }
                _ = sleep_until(start + SETTLE_AFTER), if !settled && !decided => continue,
                _ = sleep_until(read_until.unwrap_or(start)), if read_until.is_some() && !waited => continue,
                Some(c) = asking.next(), if !asking.is_empty() => c,
                c = async { spares.as_mut()?.next().await }, if use_spares && spares.is_some() => match c {
                    Some(c) => c,
                    None => {
                        spares = None;
                        continue;
                    }
                },
                Some(r) = reading.next(), if !reading.is_empty() => {
                    // one that did not answer is asked again next time
                    if let Ok((url, Some(key))) = r {
                        self.cluster.lock().unwrap().nip11.insert(url, key);
                        news = true;
                    }
                    continue;
                }
            };
            found.merge(got);
            news = true;
            let c = self.cluster.lock().unwrap();
            for url in found.reports.iter().filter_map(|(_, r)| r.url.as_ref()) {
                if !c.nip11.contains_key(url) && seen.insert(url.clone()) {
                    unread.push_back(url.clone());
                }
            }
        }
        self.choose_members(turn, name, &found, true, switching);
    }

    /// Choose from the reports read so far and use the result. Without a usable member:
    /// false, and only with `settle` the default relays are used.
    /// `switching`: the cluster was just turned on (see `forget_answers`).
    fn choose_members(&self, turn: u64, name: &str, found: &Collected, settle: bool, switching: bool) -> bool {
        let (reports, seed, n, current) = {
            let c = self.cluster.lock().unwrap();
            (discovery::verified(found, &c.nip11), c.seed.clone(), c.n, c.active.clone())
        };
        let now = Timestamp::now().as_secs();
        let by_url: HashMap<String, Report> = cluster::latest_per_relay(&reports).into_iter().filter_map(|r| Some((r.url.clone()?, r.clone()))).collect();
        let seed_norm = cluster::normalize_relay_url(&seed).unwrap_or(seed);
        let members = cluster::cluster_members(name, &by_url, &seed_norm);
        let member_reports: Vec<Report> = members.iter().filter_map(|u| by_url.get(u).cloned()).collect();
        let q = Query { use_: "social", country: Some("JP"), now, frequency: &found.frequency };
        let ranked = cluster::rank_by_load(&member_reports, CONTEXT_ID, &q);
        let chosen = cluster::reselect(&ranked, &current, n);
        let using = !chosen.is_empty();
        if !using && !settle {
            return false;
        }

        let mut rows = vec![];
        for r in &member_reports {
            let url = r.url.clone().unwrap_or_default();
            let ex = cluster::exclusion(r, &q);
            let (role, note) = if chosen.contains(&url) {
                ("active", format!("load {}", r.load.unwrap_or(0)))
            } else if let Some(e) = ex {
                let why = match e {
                    cluster::Exclusion::Busy => "混雑",
                    cluster::Exclusion::Stale => "申告が古い",
                    cluster::Exclusion::NoLoad => "load なし",
                    cluster::Exclusion::RefusesUse => "social を受けない",
                    cluster::Exclusion::Country => "国の制限",
                };
                (if e == cluster::Exclusion::Busy { "busy" } else { "excluded" }, why.to_string())
            } else {
                ("standby", format!("load {}", r.load.unwrap_or(0)))
            };
            rows.push(RelayRow { url, state: "disconnected".into(), connect_ms: None, load: r.load, role: role.into(), note });
        }
        rows.sort_by_key(|r| (match r.role.as_str() { "active" => 0, "standby" => 1, "busy" => 2, _ => 3 }, r.load.unwrap_or(255)));
        let status = if using {
            format!("{} のメンバー {} 台から {} 台を使用", name, members.len(), chosen.len())
        } else if reports.is_empty() {
            format!("{name} の申告が見つからないため、既定のリレーを使用")
        } else {
            format!("{name} の相互 peer がまだないため、既定のリレーを使用")
        };
        let relays = if using { chosen.clone() } else { self.fallback_relays() };
        self.use_relays(turn, &relays, switching, |c| {
            c.active = chosen;
            c.rows = rows;
            c.using_cluster = using;
            c.status = status;
        });
        using
    }

    /// Connect to `relays` and leave the others, unless a newer choice has begun.
    fn use_relays(&self, turn: u64, relays: &[String], switching: bool, update: impl FnOnce(&mut ClusterState)) {
        let changed = {
            // the setting cannot change between the check and the pool
            let mut c = self.cluster.lock().unwrap();
            if *c.turn.borrow() != turn {
                return;
            }
            let before = self.pool.urls();
            self.pool.set_relays(relays);
            update(&mut c);
            c.switching = false;
            self.pool.urls() != before
        };
        if changed {
            self.pool.carry_unsent();
            if switching {
                self.forget_answers();
            }
        }
        self.dirty.store(true, Ordering::Release);
    }

    /// What the relays before answered (or did not have) says nothing about the new
    /// ones: open lists and rows ask again.
    pub(super) fn forget_answers(&self) {
        {
            let mut history = self.history.lock().unwrap();
            self.relays_gen.fetch_add(1, Ordering::AcqRel);
            history.clear();
        }
        *self.list_cursor.lock().unwrap() = None;
        self.asked_notes.lock().unwrap().clear();
        self.asked_profiles.lock().unwrap().clear();
        self.meta_gen.fetch_add(1, Ordering::AcqRel);
    }

    /// Some stored events were deleted, more will be: going back asks relays again.
    /// Open lists are left alone.
    pub(super) fn forget_history(&self) {
        let mut history = self.history.lock().unwrap();
        self.history_gen.fetch_add(1, Ordering::AcqRel);
        history.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::super::profile_refresh::tests::until;
    use super::*;
    use futures_util::SinkExt;
    use std::sync::atomic::AtomicUsize;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_tungstenite::tungstenite::Message;

    /// A relay on loopback: NIP-11 and WebSocket on one port.
    struct Mock {
        url: String,
        keys: Keys,
        events: Arc<Mutex<Vec<Event>>>,
        /// how often it was asked for operator reports
        asked: Arc<AtomicUsize>,
        /// every message it was sent
        log: Arc<Mutex<Vec<serde_json::Value>>>,
        /// open WebSockets
        open: Arc<AtomicUsize>,
        /// false: takes requests but never answers them (until set to true)
        answers: tokio::sync::watch::Sender<bool>,
        /// the same for NIP-11
        nip11: tokio::sync::watch::Sender<bool>,
    }

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()
    }

    fn mock(rt: &tokio::runtime::Runtime, answers: bool) -> Mock {
        let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let m = Mock {
            url: format!("ws://{}/", listener.local_addr().unwrap()),
            keys: Keys::generate(),
            events: Arc::default(),
            asked: Arc::default(),
            log: Arc::default(),
            open: Arc::default(),
            answers: tokio::sync::watch::channel(answers).0,
            nip11: tokio::sync::watch::channel(true).0,
        };
        let (me, events, asked, log, open) = (m.keys.public_key().to_hex(), m.events.clone(), m.asked.clone(), m.log.clone(), m.open.clone());
        let (answers, nip11) = (m.answers.subscribe(), m.nip11.subscribe());
        rt.spawn(async move {
            while let Ok((mut tcp, _)) = listener.accept().await {
                let (me, events, asked, log, open) = (me.clone(), events.clone(), asked.clone(), log.clone(), open.clone());
                let (mut answers, mut nip11) = (answers.clone(), nip11.clone());
                tokio::spawn(async move {
                    let mut head = vec![0; 4096];
                    let n = loop {
                        let n = tcp.peek(&mut head).await.unwrap_or(0);
                        if n == 0 { return; }
                        if head[..n].windows(4).any(|w| w == b"\r\n\r\n") { break n; }
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    };
                    if !String::from_utf8_lossy(&head[..n]).to_lowercase().contains("upgrade: websocket") {
                        let _ = tcp.read(&mut head).await;
                        if nip11.wait_for(|v| *v).await.is_err() { return; }
                        let body = serde_json::json!({"self": me}).to_string();
                        let _ = tcp.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
                        return;
                    }
                    let Ok(mut ws) = tokio_tungstenite::accept_async(tcp).await else { return };
                    open.fetch_add(1, Ordering::AcqRel);
                    let mut held: Vec<serde_json::Value> = vec![];
                    loop {
                        let answering = *answers.borrow_and_update();
                        for v in held.drain(..if answering { held.len() } else { 0 }) {
                            if v[0] == "EVENT" {
                                let _ = ws.send(Message::text(serde_json::json!(["OK", v[1]["id"], true, ""]).to_string())).await;
                                continue;
                            }
                            let filters: Vec<Filter> = v.as_array().unwrap()[2..].iter().map(|f| Filter::from_json(f.to_string()).unwrap()).collect();
                            let hits: Vec<Event> = events.lock().unwrap().iter().filter(|e| filters.iter().any(|f| f.match_event(e, MatchEventOptions::new()))).cloned().collect();
                            for e in hits {
                                let _ = ws.send(Message::text(format!("[\"EVENT\",{},{}]", v[1], e.as_json()))).await;
                            }
                            let _ = ws.send(Message::text(format!("[\"EOSE\",{}]", v[1]))).await;
                        }
                        let m = tokio::select! {
                            r = answers.changed() => if r.is_ok() { continue } else { break },
                            m = ws.next() => m,
                        };
                        let Some(Ok(m)) = m else { break };
                        let Message::Text(t) = m else { continue };
                        let v: serde_json::Value = serde_json::from_str(t.as_str()).unwrap();
                        log.lock().unwrap().push(v.clone());
                        if v[0] == "REQ" && v[2]["kinds"] == serde_json::json!([cluster::KIND_DISCOVERY]) {
                            asked.fetch_add(1, Ordering::AcqRel);
                        }
                        if v[0] == "REQ" || v[0] == "EVENT" {
                            held.push(v);
                        }
                    }
                    open.fetch_sub(1, Ordering::AcqRel);
                });
            }
        });
        m
    }

    fn urls(m: &[Mock]) -> Vec<String> {
        let mut u: Vec<String> = m.iter().map(|m| m.url.clone()).collect();
        u.sort();
        u
    }

    /// Each member's own signed report, naming all the others as peers.
    fn reports(members: &[Mock]) -> Vec<Event> {
        members
            .iter()
            .map(|m| {
                let mut tags = vec![vec!["d", &m.url], vec!["load", "10"], vec!["U", "social"], vec!["C", DEFAULT_CLUSTER]];
                tags.extend(members.iter().filter(|p| p.url != m.url).map(|p| vec!["peer", DEFAULT_CLUSTER, &p.url]));
                EventBuilder::new(Kind::Custom(cluster::KIND_DISCOVERY), "").tags(tags.into_iter().map(|t| Tag::parse(t).unwrap())).finalize(&m.keys).unwrap()
            })
            .collect()
    }

    /// Cluster off, connected to `before`; the seed is the first member and has the reports.
    fn engine(before: &[Mock], members: &[Mock]) -> Arc<Engine> {
        let dir = std::env::temp_dir().join(format!("nosnya-cluster-{}", Keys::generate().public_key()));
        let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
        *members[0].events.lock().unwrap() = reports(members);
        e.cluster.lock().unwrap().seed = members[0].url.clone();
        e.set_fallback_relays(urls(before));
        e.configure_cluster(false);
        e.clone().start();
        until("connected to the relays before", || e.connected_relays() as usize == before.len());
        e
    }

    #[test]
    fn turning_on_does_not_wait_for_relays_that_never_answer() {
        let rt = rt();
        let before: Vec<Mock> = (0..5).map(|_| mock(&rt, false)).collect();
        let members: Vec<Mock> = (0..3).map(|_| mock(&rt, true)).collect();
        let e = engine(&before, &members);
        e.clone().set_cluster_enabled(true);
        until("on the members", || e.cluster_info().using_cluster);
        assert_eq!(e.pool.urls(), urls(&members));
        // the seed had it all: nobody else was asked, let alone waited for
        assert_eq!(before.iter().map(|m| m.asked.load(Ordering::Acquire)).sum::<usize>(), 0);
        until("the relays before are closed", || before.iter().all(|m| m.open.load(Ordering::Acquire) == 0));
    }

    #[test]
    fn a_silent_seed_does_not_stop_the_switch() {
        let rt = rt();
        let mut before: Vec<Mock> = (0..9).map(|_| mock(&rt, false)).collect();
        before.push(mock(&rt, true));
        let members: Vec<Mock> = (0..3).map(|_| mock(&rt, true)).collect();
        let e = engine(&before, &members);
        *before[9].events.lock().unwrap() = reports(&members);
        members[0].events.lock().unwrap().clear();
        members[0].answers.send_replace(false);
        e.clone().set_cluster_enabled(true);
        until("on the members", || e.cluster_info().using_cluster);
        assert_eq!(e.pool.urls(), urls(&members));
    }

    #[test]
    fn a_member_with_a_slow_nip11_joins_later() {
        let rt = rt();
        let before = [mock(&rt, true)];
        let members: Vec<Mock> = (0..4).map(|_| mock(&rt, true)).collect();
        members[3].nip11.send_replace(false);
        let e = engine(&before, &members);
        e.clone().set_cluster_enabled(true);
        until("on the members", || e.cluster_info().using_cluster);
        // never used unverified
        assert_eq!(e.pool.urls(), urls(&members[..3]));
        assert_eq!(e.cluster_info().relays.len(), 3);
        members[3].nip11.send_replace(true);
        // a reading that failed is not remembered: asking again finds the member
        until("all four known", || {
            if e.cluster.lock().unwrap().nip11.len() < 4 { e.clone().refresh_cluster(); std::thread::sleep(Duration::from_millis(300)); }
            e.cluster_info().relays.len() == 4
        });
        assert_eq!(e.pool.urls(), urls(&members[..3]), "no change without a reason");
    }

    #[test]
    fn without_reports_the_default_relays_are_used_and_switching_ends() {
        let rt = rt();
        let before: Vec<Mock> = (0..3).map(|_| mock(&rt, false)).collect();
        let members: Vec<Mock> = (0..3).map(|_| mock(&rt, true)).collect();
        let defaults = [mock(&rt, true)];
        let e = engine(&before, &members);
        e.set_fallback_relays(urls(&defaults));
        members[0].events.lock().unwrap().clear();
        e.clone().set_cluster_enabled(true);
        assert!(e.cluster_info().switching);
        until("decided", || !e.cluster_info().switching);
        assert!(!e.cluster_info().using_cluster);
        assert_eq!(e.pool.urls(), urls(&defaults));
        // that did not wait for the relays before; when one of them has the reports after
        // all, the members are used
        *before[0].events.lock().unwrap() = reports(&members);
        before[0].answers.send_replace(true);
        until("on the members", || e.cluster_info().using_cluster);
        assert_eq!(e.pool.urls(), urls(&members));
    }

    #[test]
    fn an_older_choice_never_overwrites_the_newest_setting() {
        let rt = rt();
        let before = [mock(&rt, true)];
        let members: Vec<Mock> = (0..3).map(|_| mock(&rt, true)).collect();
        let e = engine(&before, &members);
        members[0].answers.send_replace(false);
        let asked = |n: usize| until("the seed was asked", || members[0].asked.load(Ordering::Acquire) >= n);
        e.clone().set_cluster_enabled(true);
        asked(1);
        assert!(e.cluster_info().switching);
        assert_eq!(e.pool.urls(), urls(&before), "the relays before stay until the members are known");
        // off does not wait for the seed, and the run it replaces hangs up
        e.clone().set_cluster_enabled(false);
        until("off", || !e.cluster_info().switching);
        until("the older run is gone", || members[0].open.load(Ordering::Acquire) == 0);
        members[0].answers.send_replace(true);
        assert!(!e.cluster_info().using_cluster);
        assert_eq!(e.pool.urls(), urls(&before));

        // back and forth, with the regular refresh in between: the last setting holds
        members[0].answers.send_replace(false);
        for on in [true, false, true, false, true] {
            e.clone().set_cluster_enabled(on);
            e.clone().refresh_cluster();
        }
        members[0].answers.send_replace(true);
        until("on the members", || e.cluster_info().using_cluster);
        assert_eq!(e.pool.urls(), urls(&members));
        for on in [false, true, false] {
            e.clone().set_cluster_enabled(on);
        }
        until("off again", || !e.cluster_info().switching);
        until("the members are closed", || members.iter().all(|m| m.open.load(Ordering::Acquire) == 0));
        assert!(!e.cluster_info().using_cluster);
        assert_eq!(e.pool.urls(), urls(&before));
    }

    #[test]
    fn a_run_from_before_the_change_cannot_write() {
        let rt = rt();
        let before = [mock(&rt, true)];
        let members: Vec<Mock> = (0..3).map(|_| mock(&rt, true)).collect();
        let e = engine(&before, &members);
        let old = *e.cluster.lock().unwrap().turn.borrow();
        e.clone().set_cluster_enabled(false);
        e.use_relays(old, &urls(&members), true, |c| c.using_cluster = true);
        assert!(!e.cluster_info().using_cluster);
        assert_eq!(e.pool.urls(), urls(&before));
    }

    #[test]
    fn open_lists_and_unsent_posts_move_to_the_new_relays() {
        let rt = rt();
        // connected, but takes nothing
        let before = [mock(&rt, false)];
        let members: Vec<Mock> = (0..3).map(|_| mock(&rt, true)).collect();
        let e = engine(&before, &members);
        e.login(Keys::generate().secret_key().to_secret_hex()).unwrap();
        // the ticker re-picks relays after a login
        until("same relays", || e.connected_relays() == 1);
        let channel = "ab".repeat(32);
        e.open_feed("home".into());
        e.open_channel(channel.clone());
        e.post_note("not sent yet".into(), None, None, false, None).unwrap();
        until("sent, not accepted", || before[0].log.lock().unwrap().iter().any(|v| v[0] == "EVENT"));
        assert_eq!(e.unsent_count(), 1);

        e.clone().set_cluster_enabled(true);
        until("on the members", || e.cluster_info().using_cluster);
        until("the post is accepted", || e.unsent_count() == 0);
        for m in &members {
            until("subscriptions go on", || {
                let log = m.log.lock().unwrap();
                ["chat", "me", "feed-home", &format!("ch-{}", &channel[..12])].iter().all(|id| log.iter().any(|v| v[0] == "REQ" && v[1] == *id))
            });
        }
    }

    #[test]
    fn lists_are_read_again_from_the_new_relays() {
        let rt = rt();
        let before = [mock(&rt, true)];
        let members: Vec<Mock> = (0..3).map(|_| mock(&rt, true)).collect();
        let e = engine(&before, &members);
        assert!(e.load_history("global".into(), 200));
        assert_eq!(e.history_covered("global".into(), 200), 0);
        let version = e.relays_version();
        e.clone().set_cluster_enabled(true);
        until("lists are read again", || e.relays_version() != version);
        assert_eq!(e.history_covered("global".into(), 200), 200);
        assert!(e.load_history("global".into(), 200));
        assert_eq!(e.history_covered("global".into(), 200), 0);
        // the regular refresh keeps the relays, and what they answered
        let version = e.relays_version();
        e.rt.block_on(e.clone().refresh_cluster_inner());
        assert_eq!((e.relays_version(), e.history_covered("global".into(), 200)), (version, 0));
    }
}
