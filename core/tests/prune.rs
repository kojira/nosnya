//! A full event store: what was not looked at for long goes, new events are stored again.
use std::collections::HashSet;
use std::time::Duration;

use nosnya_core::prune;
use nosnya_core::shown::Shown;
use nosnya_core::store::Store;
use nostr::prelude::*;

#[path = "common/semaphores.rs"]
mod semaphores;

const LIMIT: usize = 8 << 20;
const NOW: u64 = 1_800_000_000;
const RELAY: &str = "wss://relay.example/";

fn dir(name: &str) -> String {
    let d = std::env::temp_dir().join(format!("nosnya-prune-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d.to_str().unwrap().to_string()
}

fn event(k: &Keys, kind: u16, text: &str, tags: &[&[&str]], at: u64) -> Event {
    EventBuilder::new(Kind::from(kind), text).tags(tags.iter().map(|t| Tag::parse(t.iter().copied()).unwrap())).custom_created_at(Timestamp::from(at)).finalize(k).unwrap()
}

fn put(s: &Store, e: &Event) {
    s.ingest_from(&format!("[\"EVENT\",\"x\",{}]", e.as_json()), RELAY).unwrap();
}

/// Waits for what was handed in to be stored; false when it is not.
fn stored(s: &Store, e: &Event) -> bool {
    (0..500).any(|_| s.has_note(&e.id.to_hex()) || { std::thread::sleep(Duration::from_millis(10)); false })
}

/// Old posts of a stranger until nothing more fits. Returns them.
fn fill(s: &Store, k: &Keys) -> Vec<Event> {
    fill_up_to(s, k, 100_000)
}

fn fill_up_to(s: &Store, k: &Keys, most: usize) -> Vec<Event> {
    let mut all = vec![];
    while s.write_failures() == 0 {
        assert!(all.len() < most, "the limit does not hold");
        for _ in 0..200 {
            let i = all.len() as u64;
            let e = event(k, 1, &format!("word{i} {}", "filler text ".repeat(60)), &[&["t", "old"]], NOW - 100 * 86_400 + i);
            put(s, &e);
            all.push(e);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    all
}

/// The record as the app has it after a start.
fn shown(dir: &str, s: &Store) -> Shown {
    Shown::open(std::path::Path::new(dir), s)
}

fn own(k: &Keys) -> Option<HashSet<[u8; 32]>> {
    Some(HashSet::from([k.public_key().to_bytes()]))
}

#[test]
fn a_full_store_takes_new_posts_again() {
    let dir = dir("full");
    let (me, them) = (Keys::generate(), Keys::generate());
    let mine = event(&me, 1, "mine", &[], NOW - 200 * 86_400);
    let old = {
        let s = Store::open(&dir, LIMIT).unwrap();
        put(&s, &mine);
        assert!(stored(&s, &mine));
        fill(&s, &them)
    };
    // opened again it is still full
    let s = Store::open(&dir, LIMIT).unwrap();
    assert!(prune::is_due(&s));
    // stopped after the first step, as when the app is closed
    let steps = std::cell::Cell::new(0);
    assert!(prune::run(&s, &shown(&dir, &s), || { steps.set(steps.get() + 1); (steps.get() < 4).then(|| own(&me).unwrap()) }) > 0);
    drop(s);

    let s = Store::open(&dir, LIMIT).unwrap();
    assert!(prune::run(&s, &shown(&dir, &s), || own(&me)) > 0);
    assert!(!prune::is_due(&s));
    assert!(s.has_note(&mine.id.to_hex()));
    assert!(!s.has_note(&old[0].id.to_hex()), "what came first goes first");
    // no trace of the deleted ones, and the others are found every way
    assert_eq!(s.stray_entries(), 0);
    let new = event(&them, 1, "fresh news", &[], NOW);
    put(&s, &new);
    assert!(stored(&s, &new));
    // many times the limit
    for round in 0..4u64 {
        for i in 0..3_000u64 {
            put(&s, &event(&them, 1, &format!("r{round} {i} {}", "more text ".repeat(60)), &[], NOW - 50 * 86_400 + round * 3_000 + i));
            if i % 500 == 0 && prune::is_due(&s) {
                prune::run(&s, &shown(&dir, &s), || own(&me));
            }
        }
    }
    prune::run(&s, &shown(&dir, &s), || own(&me));
    let last = event(&them, 1, "last", &[], NOW + 1);
    put(&s, &last);
    assert!(stored(&s, &last));
    assert!(s.has_note(&mine.id.to_hex()));
    assert_eq!(s.stray_entries(), 0);
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn what_matters_is_kept() {
    let dir = dir("keep");
    let (me, them) = (Keys::generate(), Keys::generate());
    let s = Store::open(&dir, LIMIT).unwrap();
    let t = NOW - 300 * 86_400;
    let parent = event(&them, 1, "asked", &[], t);
    let quoted = event(&them, 1, "quoted", &[], t);
    let gone = event(&them, 1, "nobody looked at this", &[], t);
    let liked = event(&them, 1, "liked by me", &[], t);
    let taken_back = event(&them, 1, "taken back", &[], NOW - 60);
    let (p, l, g, b) = (parent.id.to_hex(), liked.id.to_hex(), gone.id.to_hex(), taken_back.id.to_hex());
    let note = quoted.id.to_bech32().unwrap();
    let old_profile = event(&them, 0, r#"{"name":"before"}"#, &[], t);
    let renamed: Vec<Event> = (0..40).map(|i| event(&them, 0, &format!(r#"{{"name":"Same","display_name":"n{}"}}"#, i % 3), &[], t - 100 + i)).collect();
    let old_list = event(&them, 30_000, "", &[&["d", "a"]], t);
    let keep = [
        event(&me, 1, &format!("answer, see nostr:{note}"), &[&["e", &p, "", "reply"]], t + 1),
        event(&me, 7, "+", &[&["e", &l]], t + 1),
        event(&them, 0, r#"{"name":"after"}"#, &[], t + 1),
        event(&them, 3, "", &[], t),
        event(&them, 10_002, "", &[], t),
        event(&them, 30_000, "", &[&["d", "a"]], t + 1),
        event(&them, 30_000, "", &[&["d", "b"]], t),
        event(&them, 40, r#"{"name":"room"}"#, &[], t),
        event(&them, 41, r#"{"name":"room"}"#, &[&["e", &p]], t),
        event(&them, 1984, "", &[&["e", &p]], t),
        event(&them, 1985, "", &[&["e", &p]], t),
        event(&them, 5, "", &[&["e", &b]], t),
        event(&them, 7, "+", &[&["e", &p]], t),
        taken_back,
        parent,
        liked,
        quoted,
    ];
    let drop_too = [event(&them, 7, "+", &[&["e", &g]], NOW - 10), old_profile, old_list, gone];
    for e in renamed.iter().chain(&drop_too).chain(&keep) {
        put(&s, e);
        assert!(stored(&s, e));
    }
    fill(&s, &them);
    // the answer shows its parent and the quote; the reaction what it is for
    let record = shown(&dir, &s);
    record.posts(vec![keep[0].id.to_hex(), keep[1].id.to_hex(), b]);
    prune::run(&s, &record, || own(&me));
    for e in &keep {
        assert!(s.has_note(&e.id.to_hex()), "kind {} {:?} is gone", e.kind, e.content);
    }
    for e in renamed.iter().chain(&drop_too) {
        assert!(!s.has_note(&e.id.to_hex()), "kind {} {:?} is still there", e.kind, e.content);
    }
    assert_eq!(s.stray_entries(), 0);
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}

/// The oldest dates of all, stored before everything else: only being looked at keeps them.
#[test]
fn what_was_on_screen_outlives_newer_posts() {
    let dir = dir("shown");
    let (me, them, other) = (Keys::generate(), Keys::generate(), Keys::generate());
    let s = Store::open(&dir, LIMIT).unwrap();
    let t = NOW - 3000 * 86_400;
    let parent = event(&other, 1, "asked", &[], t);
    let quoted = event(&other, 1, "quoted", &[], t);
    let row = event(&them, 1, &format!("see nostr:{}", quoted.id.to_bech32().unwrap()), &[&["e", &parent.id.to_hex(), "", "reply"]], t);
    let repost = event(&them, 6, "", &[&["e", &row.id.to_hex()]], t);
    let like = event(&other, 7, "+", &[&["e", &quoted.id.to_hex()]], t);
    let unseen = event(&them, 1, "never on screen", &[], NOW);
    for e in [&parent, &quoted, &row, &repost, &like, &unseen] {
        put(&s, e);
        assert!(stored(&s, e));
    }
    let newer = fill(&s, &them);
    let record = shown(&dir, &s);
    record.posts(vec![repost.id.to_hex()]);
    record.settle(&s);
    record.save();
    drop((record, s));

    // the app is started again
    let s = Store::open(&dir, LIMIT).unwrap();
    assert!(prune::run(&s, &shown(&dir, &s), || own(&me)) > 0);
    for e in [&repost, &row, &parent, &quoted, &like] {
        assert!(s.has_note(&e.id.to_hex()), "{:?} is gone", e.content);
    }
    assert!(!s.has_note(&unseen.id.to_hex()), "its date does not help");
    assert!(!s.has_note(&newer[0].id.to_hex()));
    assert_eq!(s.stray_entries(), 0);
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}

/// No record, or a damaged one: the order in which events came, not their dates.
#[test]
fn without_a_record_the_order_of_arrival_counts() {
    let dir = dir("arrival");
    let (me, them) = (Keys::generate(), Keys::generate());
    let s = Store::open(&dir, LIMIT).unwrap();
    let first = event(&them, 1, "came first", &[], NOW);
    put(&s, &first);
    assert!(stored(&s, &first));
    // up to where pruning starts: there is still room
    let mut i = 0;
    while !prune::is_due(&s) {
        for _ in 0..50 {
            i += 1;
            let e = event(&them, 1, &format!("word{i} {}", "filler text ".repeat(60)), &[], NOW - 86_400 + i);
            put(&s, &e);
            assert!(i % 50 > 0 || stored(&s, &e));
        }
    }
    let read_back = event(&them, 1, "from years ago, read again just now", &[], NOW - 3000 * 86_400);
    put(&s, &read_back);
    assert!(stored(&s, &read_back));
    std::fs::write(format!("{dir}/{}", nosnya_core::shown::FILE), b"damaged").unwrap();
    assert!(prune::run(&s, &shown(&dir, &s), || own(&me)) > 0);
    assert!(s.has_note(&read_back.id.to_hex()));
    assert!(!s.has_note(&first.id.to_hex()));
    assert_eq!(s.stray_entries(), 0);
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}

/// Shown while the store is being pruned.
#[test]
fn a_post_that_comes_on_screen_meanwhile_stays() {
    let dir = dir("meanwhile");
    let (me, them) = (Keys::generate(), Keys::generate());
    let s = Store::open(&dir, LIMIT).unwrap();
    let post = event(&them, 1, "next in line", &[], NOW);
    put(&s, &post);
    assert!(stored(&s, &post));
    fill(&s, &them);
    let record = shown(&dir, &s);
    let steps = std::cell::Cell::new(0);
    prune::run(&s, &record, || {
        steps.set(steps.get() + 1);
        // the first call is before the plan, the second after it
        if steps.get() == 2 {
            record.posts(vec![post.id.to_hex()]);
        }
        own(&me)
    });
    assert!(!prune::is_due(&s));
    assert!(s.has_note(&post.id.to_hex()));
    assert_eq!(s.stray_entries(), 0);
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}

/// Profiles are often years old. They go only when deleting posts is not enough,
/// and then those of people not seen for the longest time first.
#[test]
fn profiles_outlive_posts_whatever_their_date() {
    let dir = dir("profiles");
    let (me, them, seen) = (Keys::generate(), Keys::generate(), Keys::generate());
    let s = Store::open(&dir, LIMIT).unwrap();
    let years_ago = NOW - 3000 * 86_400;
    let old = event(&them, 0, r#"{"name":"before"}"#, &[], years_ago);
    let latest = event(&them, 0, r#"{"name":"after"}"#, &[], years_ago + 1);
    let profile = event(&seen, 0, r#"{"name":"seen"}"#, &[], years_ago);
    let post = event(&seen, 1, "hello", &[], years_ago);
    for e in [&old, &latest, &profile, &post] {
        put(&s, e);
        assert!(stored(&s, e));
    }
    fill(&s, &them);
    prune::run(&s, &shown(&dir, &s), || own(&me));
    assert!(s.has_note(&latest.id.to_hex()) && s.has_note(&profile.id.to_hex()));
    assert!(!s.has_note(&old.id.to_hex()), "only the version that was replaced goes");
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);

    // nothing but profiles: the target is reached all the same
    let s = Store::open(&dir, LIMIT).unwrap();
    for e in [&profile, &post, &latest] {
        put(&s, e);
        assert!(stored(&s, e));
    }
    let mut n = 0;
    while !prune::is_due(&s) {
        for _ in 0..50 {
            n += 1;
            let e = event(&Keys::generate(), 0, &format!(r#"{{"name":"n{n}","about":"{}"}}"#, "about me ".repeat(80)), &[], NOW);
            put(&s, &e);
            assert!(n % 50 > 0 || stored(&s, &e), "{n}: {} lost writes with {} of {} bytes used", s.write_failures(), s.used_bytes(), s.limit());
        }
    }
    let record = shown(&dir, &s);
    // the post is on screen, with the name of who wrote it
    record.posts(vec![post.id.to_hex()]);
    prune::run(&s, &record, || own(&me));
    assert!(!prune::is_due(&s));
    assert!(s.has_note(&profile.id.to_hex()));
    assert!(!s.has_note(&latest.id.to_hex()));
    assert_eq!(s.stray_entries(), 0);
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}

/// Taking in a long backlog must not keep the pages that writing sets free from being
/// used again: the file would be full, and events lost, with hardly anything stored.
#[test]
fn a_backlog_does_not_fill_the_file() {
    let dir = dir("backlog");
    let them = Keys::generate();
    let s = Store::open(&dir, LIMIT).unwrap();
    // takes as long to check as a good one, but is not written
    let mut forged = serde_json::to_value(event(&them, 1, "forged", &[], NOW)).unwrap();
    forged["sig"] = event(&them, 1, "another", &[], NOW).sig.to_string().into();
    let forged = format!("[\"EVENT\",\"x\",{forged}]");
    let good: Vec<Event> = (0..400).map(|i| event(&them, 1, &format!("good {i}"), &[], NOW + i)).collect();
    for e in &good {
        put(&s, e);
        // an odd number: both threads that take events in get good ones
        (0..24).for_each(|_| s.ingest_from(&forged, RELAY).unwrap());
    }
    let all = good.iter().all(|e| stored(&s, e));
    assert!(all && s.write_failures() == 0, "{} lost writes with {} of {} bytes used", s.write_failures(), s.used_bytes(), s.limit());
    assert!(!prune::is_due(&s));
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}

/// Fills and prunes until it is killed. Only run by the test below.
#[test]
#[ignore]
fn prune_until_killed() {
    let Ok(dir) = std::env::var("PRUNE_DIR") else { return };
    let me = Keys::parse(&std::env::var("PRUNE_KEY").unwrap()).unwrap();
    let s = Store::open(&dir, LIMIT).unwrap();
    semaphores::unname_semaphores(&dir);
    let steps = std::cell::Cell::new(0);
    prune::run(&s, &shown(&dir, &s), || {
        steps.set(steps.get() + 1);
        if steps.get() == 4 {
            std::fs::write(format!("{dir}/pruning"), b"").unwrap();
        }
        own(&me)
    });
    std::thread::sleep(Duration::from_secs(60));
}

#[test]
fn killed_while_pruning_it_opens_and_goes_on() {
    let dir = dir("killed");
    let (me, them) = (Keys::generate(), Keys::generate());
    let mine = event(&me, 1, "mine", &[], NOW - 200 * 86_400);
    {
        let s = Store::open(&dir, LIMIT).unwrap();
        put(&s, &mine);
        assert!(stored(&s, &mine));
        fill(&s, &them);
    }
    assert!(std::fs::metadata(format!("{dir}/data.mdb")).unwrap().len() <= LIMIT as u64, "the limit holds");
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "prune_until_killed"])
        .env("PRUNE_DIR", &dir)
        .env("PRUNE_KEY", me.secret_key().to_secret_hex())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let begun = (0..6000).any(|_| std::path::Path::new(&format!("{dir}/pruning")).exists() || { std::thread::sleep(Duration::from_millis(5)); false });
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(begun);
    let s = Store::open(&dir, LIMIT).unwrap();
    assert_eq!(s.stray_entries(), 0);
    prune::run(&s, &shown(&dir, &s), || own(&me));
    assert!(!prune::is_due(&s));
    assert_eq!(s.stray_entries(), 0);
    let new = event(&them, 1, "fresh news", &[], NOW);
    put(&s, &new);
    assert!(stored(&s, &new) && s.has_note(&mine.id.to_hex()));
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}

/// What stays is still found by id, author, kind, tag, relay and text.
#[test]
fn kept_posts_are_found_every_way() {
    use nostrdb::{Config, Filter, Ndb, Transaction};
    let dir = dir("found");
    let (me, them) = (Keys::generate(), Keys::generate());
    let mine = event(&me, 1, "zebra crossing", &[&["t", "stripes"]], NOW - 200 * 86_400);
    let theirs = {
        let s = Store::open(&dir, LIMIT).unwrap();
        put(&s, &mine);
        assert!(stored(&s, &mine));
        let all = fill(&s, &them);
        prune::run(&s, &shown(&dir, &s), || own(&me));
        assert_eq!(s.stray_entries(), 0);
        all.into_iter().filter(|e| s.has_note(&e.id.to_hex())).collect::<Vec<_>>()
    };
    assert!(!theirs.is_empty());
    let ndb = Ndb::new(&dir, &Config::new().set_mapsize(LIMIT)).unwrap();
    let txn = Transaction::new(&ndb).unwrap();
    let count = |f: Filter| ndb.query(&txn, &[f], 100_000).unwrap().len();
    let (a, b) = (me.public_key().to_bytes(), them.public_key().to_bytes());
    assert_eq!(count(Filter::new().ids([mine.id.as_bytes()]).build()), 1);
    assert_eq!(count(Filter::new().authors([&a]).build()), 1);
    assert_eq!(count(Filter::new().authors([&b]).build()), theirs.len());
    assert_eq!(count(Filter::new().authors([&b]).kinds([1]).build()), theirs.len());
    assert_eq!(count(Filter::new().kinds([1]).build()), theirs.len() + 1);
    assert_eq!(count(Filter::new().tags(["stripes"], 't').build()), 1);
    assert_eq!(count(Filter::new().tags(["old"], 't').build()), theirs.len());
    let relays = ndb.get_note_by_id(&txn, mine.id.as_bytes()).unwrap().relays(&txn).count();
    assert_eq!(relays, 1);
    let search = |q: &str| ndb.query(&txn, &[Filter::new().kinds([1]).search(q).build()], 100).unwrap().len();
    assert_eq!(search("zebra"), 1);
    assert!(search("filler") > 0);
    drop(txn);
    drop(ndb);
    let _ = std::fs::remove_dir_all(dir);
}

/// Little by little, the way the app does it: each turn goes on where the last one stopped.
#[test]
fn short_turns_delete_in_the_order_of_use() {
    let dir = dir("turns");
    let (me, them) = (Keys::generate(), Keys::generate());
    let s = Store::open(&dir, LIMIT).unwrap();
    let first = event(&them, 1, "came first, seen later", &[], NOW);
    let liked = event(&them, 1, "came second", &[], NOW);
    let like = event(&them, 7, "+", &[&["e", &liked.id.to_hex()]], NOW);
    for e in [&first, &liked, &like] {
        put(&s, e);
        assert!(stored(&s, e));
    }
    let all = fill(&s, &them);
    let there: Vec<&Event> = all.iter().filter(|e| s.has_note(&e.id.to_hex())).collect();
    let record = shown(&dir, &s);
    record.posts(vec![first.id.to_hex()]);
    let mut pruner = prune::Pruner::default();
    let mut turns = 0;
    while !prune::is_done(&s) {
        turns += 1;
        assert!(turns < 10_000, "it does not get on");
        // over already: one step each, however fast that is
        pruner.run(&s, &record, || own(&me), Some(std::time::Instant::now()));
        // a reaction never stays behind without its post
        assert!(s.has_note(&liked.id.to_hex()) || !s.has_note(&like.id.to_hex()));
    }
    assert!(turns > 1);
    assert!(s.has_note(&first.id.to_hex()));
    assert!(!s.has_note(&liked.id.to_hex()) && !s.has_note(&like.id.to_hex()));
    // two threads take events in, so neighbours may have changed places: not more
    let gone: Vec<bool> = there.iter().map(|e| !s.has_note(&e.id.to_hex())).collect();
    let count = gone.iter().filter(|g| **g).count();
    assert!(count > 0 && gone[..count.saturating_sub(300)].iter().all(|g| *g) && !gone[(count + 300).min(gone.len())..].iter().any(|g| *g));
    assert_eq!(s.stray_entries(), 0);
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}

/// Read page by page: each message once, also with many of one second.
#[test]
fn the_channel_index_reads_every_message_once() {
    let dir = dir("channels");
    let them = Keys::generate();
    let s = Store::open(&dir, 64 << 20).unwrap();
    let room = event(&them, 40, r#"{"name":"room"}"#, &[], NOW);
    let all: Vec<Event> = (0..4_500u64)
        // 2500 of the same second in the middle
        .map(|i| event(&them, 42, &format!("m{i}"), &[&["e", &room.id.to_hex(), "", "root"]], NOW + if (1_000..3_500).contains(&i) { 1_000 } else { i }))
        .collect();
    all.iter().for_each(|e| put(&s, e));
    assert!(all.iter().all(|e| stored(&s, e)));
    let read = |max: i32| {
        let mut v = vec![];
        s.scan_channel_notes(42, max, |n| v.push(n.content)).unwrap();
        v
    };
    let found = read(200_000);
    assert_eq!((found.len(), found.iter().collect::<HashSet<_>>().len()), (4_500, 4_500));
    assert_eq!(found[0], "m4499", "newest first");
    assert_eq!(read(1_700)[..], found[..1_700]);
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}

/// Leaves a full store of the real size in PRUNE_DIR, to try the app with. PRUNE_KEY: our account.
#[test]
#[ignore]
fn make_a_full_store() {
    let Ok(dir) = std::env::var("PRUNE_DIR") else { return };
    let (me, them) = (Keys::parse(&std::env::var("PRUNE_KEY").unwrap()).unwrap(), Keys::generate());
    let s = Store::open(&dir, 512 << 20).unwrap();
    let mine = event(&me, 1, "my old post", &[], NOW - 200 * 86_400);
    put(&s, &mine);
    assert!(stored(&s, &mine));
    println!("{} handed in", fill_up_to(&s, &them, 2_000_000).len());
}

fn footprint_mb() -> u64 {
    let out = std::process::Command::new("footprint").arg(std::process::id().to_string()).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let line = text.lines().find(|l| l.contains("Footprint:")).unwrap_or_default().to_string();
    let mut words = line.split("Footprint:").nth(1).unwrap_or_default().split_whitespace();
    let n: f64 = words.next().and_then(|w| w.parse().ok()).unwrap_or(0.0);
    match words.next() { Some("KB") => (n / 1024.0) as u64, Some("GB") => (n * 1024.0) as u64, _ => n as u64 }
}

/// Time, memory and the longest wait for a write with a store of the real size (macOS).
/// Run: cargo test --release --test prune -- --ignored --nocapture
#[test]
#[ignore]
fn measure_a_full_store_of_the_real_size() {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
    let dir = dir("real");
    let (me, them) = (Keys::generate(), Keys::generate());
    let mut n = 0u64;
    {
        let s = Store::open(&dir, 512 << 20).unwrap();
        let mut last = "00".repeat(32);
        while s.write_failures() == 0 {
            for _ in 0..1000 {
                n += 1;
                let at = NOW - 100 * 86_400 + n;
                let e = match n % 10 {
                    0..=5 => event(&them, 7, "+", &[&["e", &last], &["p", &them.public_key().to_hex()]], at),
                    6 => event(&them, 42, &format!("message {n} {}", "abc ".repeat(20)), &[&["e", &last, "", "root"]], at),
                    _ => event(&them, 1, &format!("note {n} {}", "some words of text ".repeat(8)), &[&["t", "x"]], at),
                };
                if e.kind == Kind::TextNote { last = e.id.to_hex(); }
                put(&s, &e);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    let s = Store::open(&dir, 512 << 20).unwrap();
    let before = footprint_mb();
    let (done, peak, longest) = (AtomicBool::new(false), AtomicU64::new(0), AtomicU64::new(0));
    let start = std::time::Instant::now();
    let deleted = std::thread::scope(|t| {
        t.spawn(|| while !done.load(SeqCst) { peak.fetch_max(footprint_mb(), SeqCst); });
        t.spawn(|| {
            let mut i = 0;
            // the first write can only succeed once something is deleted
            while !done.load(SeqCst) {
                i += 1;
                let e = event(&them, 1, &format!("while pruning {i}"), &[], NOW + i);
                let at = std::time::Instant::now();
                put(&s, &e);
                while !done.load(SeqCst) && !s.has_note(&e.id.to_hex()) && at.elapsed() < Duration::from_secs(20) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                if s.has_note(&e.id.to_hex()) { longest.fetch_max(at.elapsed().as_millis() as u64, SeqCst); }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let d = prune::run(&s, &shown(&dir, &s), || own(&me));
        done.store(true, SeqCst);
        d
    });
    println!("{n} events handed in, {deleted} deleted in {:?}, used {} MiB, footprint {before} -> peak {} MB, longest write {} ms", start.elapsed(), s.used_bytes() >> 20, peak.load(SeqCst), longest.load(SeqCst));
    assert_eq!(s.stray_entries(), 0);
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}
