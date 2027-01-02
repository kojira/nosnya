use super::*;

#[test]
fn spans_join_and_leave_holes() {
    let mut s = Spans::default();
    s.add(80, 100);
    s.add(20, 40);
    assert_eq!((s.down_from(100), s.down_from(90), s.down_from(80), s.down_from(60), s.down_from(101)), (80, 80, 80, 60, 101));
    assert_eq!((s.up_from(19), s.up_from(30), s.up_from(39), s.up_from(60), s.up_from(99)), (40, 40, 40, 61, 100));
    assert_eq!((s.next_above(39), s.next_above(5), s.next_above(90)), (Some(80), Some(20), None));
    s.add(40, 80);
    assert_eq!(s.down_from(100), 20);
    s.add(0, 25);
    assert_eq!(s.down_from(100), 0);
}

#[test]
fn the_relay_that_got_least_far_decides() {
    let full = |from: u64| PageAnswer { events: (from..from + 60).map(|t| (t.to_string(), t)).collect(), complete: true, ended: true, ..Default::default() };
    let few = PageAnswer { events: vec![("a".into(), 5)], complete: true, ended: true, ..Default::default() };
    let cut = PageAnswer { events: vec![("b".into(), 990)], complete: false, ended: false, ..Default::default() };
    assert_eq!(covered(&[full(500), full(900), few, cut], 1000), Some(901));
    assert_eq!(covered(&[PageAnswer { events: vec![], complete: true, ended: true, ..Default::default() }], 1000), Some(0));
    assert_eq!(covered(&[PageAnswer::default()], 1000), None);
    // a page of posts from one second still moves on
    let same = PageAnswer { events: (0..60).map(|i| (i.to_string(), 999)).collect(), complete: true, ended: true, ..Default::default() };
    assert_eq!(covered(&[same], 1000), Some(999));
}

/// A relay on loopback that answers as its clock lets it and counts what it is asked.
struct Mock {
    url: String,
    events: Arc<Mutex<Vec<Event>>>,
    /// filters of history pages
    asked: Arc<Mutex<Vec<serde_json::Value>>>,
    _rt: tokio::runtime::Runtime,
}

fn mock(events: Vec<Event>, delay: Duration) -> Mock {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let url = format!("ws://{}/", listener.local_addr().unwrap());
    let events = Arc::new(Mutex::new(events));
    let asked = Arc::new(Mutex::new(vec![]));
    let (all, log) = (events.clone(), asked.clone());
    rt.spawn(async move {
        while let Ok((s, _)) = listener.accept().await {
            let (all, log) = (all.clone(), log.clone());
            tokio::spawn(async move {
                let Ok(mut ws) = tokio_tungstenite::accept_async(s).await else { return };
                while let Some(Ok(m)) = ws.next().await {
                    let Message::Text(t) = m else { continue };
                    let v: serde_json::Value = serde_json::from_str(&t).unwrap();
                    if v[0] != "REQ" || !v[1].as_str().unwrap().starts_with('h') {
                        continue;
                    }
                    log.lock().unwrap().push(v[2].clone());
                    let number = |name: &str, or: u64| v[2][name].as_u64().unwrap_or(or);
                    let mut found: Vec<Event> = all.lock().unwrap().iter().filter(|e| {
                        let at = e.created_at.as_secs();
                        let wanted = |list: &serde_json::Value, x: serde_json::Value| list.as_array().is_none_or(|l| l.contains(&x));
                        at >= number("since", 0) && at <= number("until", u64::MAX) && wanted(&v[2]["kinds"], e.kind.as_u16().into()) && wanted(&v[2]["authors"], e.pubkey.to_hex().into())
                    }).cloned().collect();
                    found.sort_by_key(|e| std::cmp::Reverse(e.created_at));
                    found.truncate(number("limit", 500) as usize);
                    tokio::time::sleep(delay).await;
                    for e in found {
                        let _ = ws.send(Message::text(format!("[\"EVENT\",{},{}]", v[1], e.as_json()))).await;
                    }
                    let _ = ws.send(Message::text(format!("[\"EOSE\",{}]", v[1]))).await;
                }
            });
        }
    });
    Mock { url, events, asked, _rt: rt }
}

impl Mock {
    fn take_asked(&self) -> Vec<serde_json::Value> {
        std::mem::take(&mut self.asked.lock().unwrap())
    }
}

fn now() -> u64 {
    Timestamp::now().as_secs()
}

fn post(k: &Keys, at: u64) -> Event {
    EventBuilder::new(Kind::TextNote, format!("at {at}")).custom_created_at(Timestamp::from(at)).finalize(k).unwrap()
}

/// `n` posts an hour apart, the newest an hour ago.
fn posts(k: &Keys, n: u64) -> Vec<Event> {
    let now = now();
    (1..=n).map(|i| post(k, now - i * 3600)).collect()
}

/// The app after a start, with these relays.
fn start(dir: &std::path::Path, relays: &[&Mock]) -> Arc<Engine> {
    let e = Engine::open(dir.to_str().unwrap().into(), 32 << 20).unwrap();
    e.pool.set_relays(&relays.iter().map(|m| m.url.clone()).collect::<Vec<_>>());
    e
}

fn end(e: Arc<Engine>) {
    e.answered.save(&e.store);
    drop(e);
}

/// Goes back to the very beginning.
fn read_all(e: &Engine, name: &str) {
    let top = now();
    for _ in 0..30 {
        if e.history_covered(name.into(), top) == 0 {
            return;
        }
        assert!(e.load_history(name.into(), top));
    }
    panic!("does not get to the end");
}

fn temp(name: &str) -> std::path::PathBuf {
    crate::disk_cache::tests::temp_dir(name)
}

#[test]
fn after_a_restart_only_the_gap_is_asked_for() {
    let k = Keys::generate();
    let name = format!("user:{}", k.public_key().to_hex());
    let m = mock(posts(&k, 300), Duration::ZERO);
    let dir = temp("history-restart");
    let e = start(&dir, &[&m]);
    read_all(&e, &name);
    let old = now() - 1800;
    end(e);
    m.take_asked();
    // written while the app was closed
    let new = post(&k, now() - 60);
    m.events.lock().unwrap().push(new.clone());

    let e = start(&dir, &[&m]);
    assert_eq!(e.history_covered(name.clone(), old), 0, "known without asking");
    assert_eq!(e.feed_page(name.clone(), 500, old, 0).len(), 300);
    assert!(m.take_asked().is_empty());
    let top = now();
    assert_eq!(e.history_covered(name.clone(), top), top, "the newest part is not");
    assert!(e.load_history(name.clone(), top));
    assert_eq!(e.history_covered(name.clone(), top), 0);
    let asked = m.take_asked();
    assert_eq!(asked.len(), 1);
    assert!(asked[0]["since"].as_u64().unwrap() > top - 2 * 600, "only the gap: {}", asked[0]);
    assert!(e.store.has_note(&new.id.to_hex()));
    drop(e);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_page_wanted_twice_at_once_is_asked_for_once() {
    let k = Keys::generate();
    let m = mock(posts(&k, 10), Duration::from_millis(500));
    let dir = temp("history-twice");
    let e = start(&dir, &[&m]);
    let before = now() - 1800;
    // connected first: both ask at the same moment
    assert!((0..1000).any(|_| e.connected_relays() > 0 || { std::thread::sleep(Duration::from_millis(10)); false }));
    std::thread::scope(|s| {
        let both = [(); 2].map(|_| s.spawn(|| e.load_history("global".into(), before)));
        both.into_iter().for_each(|t| assert!(t.join().unwrap()));
    });
    assert_eq!(m.take_asked().len(), 1);
    assert!(e.asking.lock().unwrap().is_empty());
    assert_eq!(e.history_covered("global".into(), before), 0);
    drop(e);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_record_is_written_by_itself() {
    let k = Keys::generate();
    let m = mock(posts(&k, 3), Duration::ZERO);
    let dir = temp("history-saves");
    let e = start(&dir, &[&m]);
    read_all(&e, "global");
    assert!((0..1000).any(|_| dir.join(answered::FILE).exists() || { std::thread::sleep(Duration::from_millis(10)); false }));
    let text = std::fs::read_to_string(dir.join(answered::FILE)).unwrap();
    assert!(!text.contains("127.0.0.1") && !text.contains(&k.public_key().to_hex()), "names no relays and nobody");
    drop(e);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_relay_that_has_not_answered_is_asked() {
    let k = Keys::generate();
    let all = posts(&k, 20);
    let (a, b) = (mock(all[..10].to_vec(), Duration::ZERO), mock(all[10..].to_vec(), Duration::ZERO));
    let dir = temp("history-relays");
    let old = now() - 1800;
    let e = start(&dir, &[&a]);
    read_all(&e, "global");
    end(e);
    let e = start(&dir, &[&a, &b]);
    assert_eq!(e.history_covered("global".into(), old), old);
    read_all(&e, "global");
    assert_eq!(e.feed_page("global".into(), 100, old, 0).len(), 20);
    end(e);
    // either one alone, or both: known
    for relays in [vec![&a], vec![&b], vec![&a, &b]] {
        let e = start(&dir, &relays);
        assert_eq!(e.history_covered("global".into(), old), 0);
        drop(e);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn following_someone_else_or_another_account_is_another_list() {
    let (me, other, x, y) = (Keys::generate(), Keys::generate(), Keys::generate(), Keys::generate());
    let m = mock([posts(&x, 5), posts(&y, 5)].concat(), Duration::ZERO);
    let dir = temp("history-follows");
    let old = now() - 1800;
    let follow = |e: &Engine, who: &[&Keys], at: u64| {
        let list = EventBuilder::new(Kind::ContactList, "").tags(who.iter().map(|k| Tag::public_key(k.public_key()))).custom_created_at(Timestamp::from(at)).finalize(&me).unwrap();
        e.store.ingest_own_event(&list.as_json()).unwrap();
    };
    let login = |e: &Engine, k: &Keys| *e.keys.lock().unwrap() = Some(Signer::Local(k.clone()));
    let e = start(&dir, &[&m]);
    login(&e, &me);
    follow(&e, &[&x, &other], old);
    read_all(&e, "home");
    end(e);
    let e = start(&dir, &[&m]);
    login(&e, &me);
    let covered = |e: &Engine| e.history_covered("home".into(), old);
    assert_eq!(covered(&e), 0);
    follow(&e, &[&other, &x], old + 1);
    assert_eq!(covered(&e), 0, "the order says nothing");
    follow(&e, &[&other, &y], old + 2);
    assert_eq!(covered(&e), old, "as many, but someone else");
    login(&e, &other);
    assert_eq!(covered(&e), old);
    assert_eq!(e.history_covered("global".into(), old), old);
    drop(e);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn another_or_an_emptied_database_has_no_record() {
    let k = Keys::generate();
    let m = mock(posts(&k, 5), Duration::ZERO);
    let old = now() - 1800;
    let covered = |dir: &std::path::Path| {
        let e = start(dir, &[&m]);
        e.history_covered("global".into(), old)
    };
    for how in ["reset", "recreated", "older", "damaged", "nothing"] {
        let dir = temp(&format!("history-db-{how}"));
        // a copy of the database from before
        let e = start(&dir, &[&m]);
        e.store.ingest_own_event(&post(&k, old - 999_999).as_json()).unwrap();
        drop(e);
        let data = dir.join("ndb/data.mdb");
        let before = std::fs::read(&data).unwrap();
        let e = start(&dir, &[&m]);
        read_all(&e, "global");
        if how == "reset" {
            e.reset_database_on_restart().unwrap();
        }
        end(e);
        match how {
            "recreated" => std::fs::remove_dir_all(dir.join("ndb")).unwrap(),
            "older" => std::fs::write(&data, before).unwrap(),
            "damaged" => std::fs::write(dir.join(answered::FILE), b"nsanswered1\nx").unwrap(),
            _ => {}
        }
        assert_eq!(covered(&dir), if how == "nothing" { 0 } else { old }, "{how}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn a_post_that_cannot_be_read_back_is_asked_for_again() {
    let of = |relay: &str, at: &[u64], complete| PageAnswer { relay: relay.into(), events: at.iter().map(|t| (format!("{relay}{t}"), *t)).collect(), complete, ended: true };
    let none = std::collections::HashSet::new();
    let all = |a: &[PageAnswer], filters, missing: &std::collections::HashSet<String>| {
        let mut v = each_covered(a, filters, 0, 1000, missing);
        v.sort();
        v
    };
    let (a, b, cut) = (of("a", &[500, 700], true), of("b", &[600], true), of("c", &[600], false));
    assert_eq!(all(&[a, b, cut], 1, &none), [("a".into(), 0), ("b".into(), 0)]);
    let answers = [of("a", &[500, 700], true), of("b", &[600], true)];
    assert_eq!(all(&answers, 1, &["a500".to_string()].into()), [("a".into(), 501), ("b".into(), 0)]);
    // one of two requests was not answered
    assert!(all(&answers, 2, &none).is_empty());
}

const CHILD: &str = "NOSNYA_HISTORY_CHILD";

/// Run by the test below in a process of its own, which is killed.
#[test]
fn child_that_is_killed() {
    let Ok(args) = std::env::var(CHILD) else { return };
    let (stage, rest) = args.split_once(' ').unwrap();
    let (url, dir) = rest.split_once(' ').unwrap();
    let e = Engine::open(dir.into(), 32 << 20).unwrap();
    e.pool.set_relays(&[url.to_string()]);
    read_all(&e, "global");
    if stage != "stored" {
        e.answered.save(&e.store);
    }
    if stage == "deleting" {
        assert!(e.answered.start_deleting());
        let last = e.store.last_note_key().unwrap();
        e.store.ndb().delete_notes(&(1..last).collect::<Vec<_>>()).unwrap();
        e.answered.save(&e.store);
    }
    std::fs::write(std::path::Path::new(dir).join("ready"), b"").unwrap();
    std::thread::sleep(Duration::from_secs(60));
}

#[test]
fn killed_at_any_point_no_hole_is_hidden() {
    let k = Keys::generate();
    let all = posts(&k, 10);
    let m = mock(all.clone(), Duration::ZERO);
    let old = now() - 1800;
    for stage in ["stored", "saved", "deleting"] {
        let dir = temp(&format!("history-kill-{stage}"));
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "engine::history::tests::child_that_is_killed"])
            .env(CHILD, format!("{stage} {} {}", m.url, dir.display()))
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let ready = (0..3000).any(|_| dir.join("ready").exists() || { std::thread::sleep(Duration::from_millis(10)); false });
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(ready, "{stage}");
        let e = start(&dir, &[&m]);
        let there = all.iter().filter(|p| e.store.has_note(&p.id.to_hex())).count();
        let known = e.history_covered("global".into(), old) == 0;
        // ("stored": the timer may have written it by then)
        assert!(!known || there == all.len(), "{stage}: {there} posts");
        match stage {
            "saved" => assert!(known),
            "deleting" => assert!(!known && there < all.len()),
            _ => {}
        }
        drop(e);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The numbers of the report: requests and time to the first page and three pages
/// back after a restart, with a relay that takes its time.
#[test]
fn a_slow_relay_is_not_waited_for_after_a_restart() {
    let (me, them) = (Keys::generate(), Keys::generate());
    let slow = Duration::from_millis(std::env::var("NOSNYA_RELAY_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(50));
    let old = now() - 1800;
    let room = "ab".repeat(32);
    let each: u64 = std::env::var("NOSNYA_POSTS").ok().and_then(|v| v.parse().ok()).unwrap_or(1000);
    let mut all: Vec<Event> = (0..each).map(|i| post(&them, old - i * 60)).collect();
    all.extend((0..each).map(|i| EventBuilder::new(Kind::ChannelMessage, format!("m{i}")).tags([Tag::parse(["e", &room, "", "root"]).unwrap()]).custom_created_at(Timestamp::from(old - i * 60)).finalize(&them).unwrap()));
    let m = mock(all, slow);
    let dir = temp("history-slow");
    let open = || {
        let e = start(&dir, &[&m]);
        *e.keys.lock().unwrap() = Some(Signer::Local(me.clone()));
        e
    };
    let e = open();
    let follows = EventBuilder::new(Kind::ContactList, "").tags([Tag::public_key(them.public_key())]).finalize(&me).unwrap();
    e.store.ingest_own_event(&follows.as_json()).unwrap();
    let names = ["home".to_string(), format!("user:{}", them.public_key().to_hex()), format!("ch:{room}")];
    names.iter().for_each(|n| read_all(&e, n));
    end(e);
    for kept in [false, true] {
        if !kept {
            std::fs::rename(dir.join(answered::FILE), dir.join("aside")).unwrap();
        }
        let e = open();
        for name in &names {
            m.take_asked();
            let begin = std::time::Instant::now();
            let (mut before, mut first) = (old + 1, None);
            let mut pages = 0;
            while pages < 3 {
                let floor = e.history_covered(name.clone(), before);
                if floor == before {
                    assert!(e.load_history(name.clone(), before));
                    continue;
                }
                let oldest = match name.strip_prefix("ch:") {
                    Some(c) => e.messages_page(c.into(), 100, before, floor).first().map(|m| m.created_at),
                    None => e.feed_page(name.clone(), 100, before, floor).first().map(|r| r.created_at),
                };
                // (a stretch can end just above the next post)
                before = oldest.unwrap_or(floor);
                if oldest.is_some() {
                    pages += 1;
                    first.get_or_insert(begin.elapsed());
                }
            }
            let asked = m.take_asked().len();
            println!("kept: {kept}, {}: first page {:?}, three pages {:?}, {asked} requests", &name[..3], first.unwrap(), begin.elapsed());
            assert_eq!(asked == 0, kept, "{name}");
        }
        drop(e);
        if !kept {
            std::fs::rename(dir.join("aside"), dir.join(answered::FILE)).unwrap();
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// `n` pictures an hour apart, the newest an hour ago.
fn photos(k: &Keys, n: u64) -> Vec<Event> {
    let now = now();
    (1..=n).map(|i| EventBuilder::new(Kind::TextNote, format!("https://m.example/{i}.jpg")).custom_created_at(Timestamp::from(now - i * 3600)).finalize(k).unwrap()).collect()
}

/// Loads the media list to its end.
fn media_to_end(f: &media::MediaFeed) {
    for _ in 0..30 {
        match f.load(100) {
            media::MediaLoad::End => return,
            media::MediaLoad::More | media::MediaLoad::Paused => {}
            other => panic!("{other:?}"),
        }
    }
    panic!("does not get to the end");
}

#[test]
fn the_media_list_uses_what_was_answered_before_a_restart() {
    let k = Keys::generate();
    let m = mock(photos(&k, 450), Duration::ZERO);
    let dir = temp("history-media-restart");
    let e = start(&dir, &[&m]);
    // the posts were read, not the media
    read_all(&e, "global");
    assert!(m.take_asked().len() > 1);
    end(e);

    let e = start(&dir, &[&m]);
    let f = e.clone().media_feed("global".into());
    media_to_end(&f);
    assert_eq!(f.posts().len(), 450);
    let asked = m.take_asked();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0]["since"].as_u64().unwrap() > now() - 2 * 600, "only the gap: {}", asked[0]);
    drop(f);
    drop(e);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_media_list_is_not_at_its_end_when_answers_no_longer_count() {
    let k = Keys::generate();
    let all = photos(&k, 20);
    let (a, b) = (mock(all[..10].to_vec(), Duration::ZERO), mock(all[10..].to_vec(), Duration::ZERO));
    let dir = temp("history-media-end");
    let e = start(&dir, &[&a]);
    read_all(&e, "global");
    end(e);

    let e = start(&dir, &[&a]);
    let f = e.clone().media_feed("global".into());
    media_to_end(&f);
    f.catch_up();
    assert!(f.ended() && f.posts().len() == 10);
    // a relay that has not answered is in use (again)
    e.pool.set_relays(&[a.url.clone(), b.url.clone()]);
    assert!((0..1000).any(|_| e.connected_relays() == 2 || { std::thread::sleep(Duration::from_millis(10)); false }));
    f.catch_up();
    assert!(!f.ended());
    media_to_end(&f);
    assert!(f.ended() && f.posts().len() == 20);
    // posts are being deleted
    assert!(e.answered.start_deleting());
    e.answered.deleted();
    e.forget_history();
    f.catch_up();
    assert!(!f.ended());
    assert_eq!(f.posts().len(), 20, "what is shown stays");
    media_to_end(&f);
    drop(f);
    end(e);

    // kept answers that got too old count as little as dropped ones
    let e = start(&dir, &[&a, &b]);
    let f = e.clone().media_feed("global".into());
    media_to_end(&f);
    a.take_asked();
    e.answered.forget();
    f.catch_up();
    assert!(!f.ended());
    media_to_end(&f);
    assert!(f.ended() && !a.take_asked().is_empty());
    drop(f);
    drop(e);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn posts_and_media_share_a_page_and_leaving_one_does_not_stop_the_other() {
    let k = Keys::generate();
    let m = mock(photos(&k, 10), Duration::from_millis(700));
    let dir = temp("history-media-twice");
    let e = start(&dir, &[&m]);
    assert!((0..1000).any(|_| e.connected_relays() > 0 || { std::thread::sleep(Duration::from_millis(10)); false }));
    for media_first in [true, false] {
        e.forget_history();
        e.answered.forget();
        // the newest part is known: both want the page below it
        let before = now() - 1800;
        e.history.lock().unwrap().entry(e.history_key("global")).or_default().add(before, now() + 1000);
        m.take_asked();
        let f = e.clone().media_feed("global".into());
        let asked = || assert!((0..500).any(|_| !m.asked.lock().unwrap().is_empty() || { std::thread::sleep(Duration::from_millis(10)); false }));
        std::thread::scope(|s| {
            let posts = || e.load_history("global".into(), before);
            let (posts, media) = if media_first {
                let media = s.spawn(|| f.load(5));
                asked();
                (s.spawn(posts), media)
            } else {
                let posts = s.spawn(posts);
                asked();
                (posts, s.spawn(|| f.load(5)))
            };
            std::thread::sleep(Duration::from_millis(100));
            f.leave();
            assert!(posts.join().unwrap(), "media first: {media_first}");
            assert_eq!(media.join().unwrap(), media::MediaLoad::Paused);
        });
        assert_eq!(m.take_asked().len(), 1);
        assert_eq!(e.history_covered("global".into(), before), 0);
        f.reopen();
        media_to_end(&f);
        assert_eq!(f.posts().len(), 10);
        assert!(m.take_asked().is_empty());
    }
    drop(e);
    let _ = std::fs::remove_dir_all(dir);
}
