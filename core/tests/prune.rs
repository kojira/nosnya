//! A full event store: old events go, new ones are stored again.
use std::collections::HashSet;
use std::time::Duration;

use nosnya_core::prune;
use nosnya_core::store::Store;
use nostr::prelude::*;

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
    let mut all = vec![];
    while s.write_failures() == 0 {
        assert!(all.len() < 100_000, "the limit does not hold");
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
    assert!(prune::run(&s, NOW, || { steps.set(steps.get() + 1); (steps.get() < 4).then(|| own(&me).unwrap()) }) > 0);
    drop(s);

    let s = Store::open(&dir, LIMIT).unwrap();
    assert!(prune::run(&s, NOW, || own(&me)) > 0);
    assert!(!prune::is_due(&s));
    assert!(s.has_note(&mine.id.to_hex()));
    assert!(!s.has_note(&old[0].id.to_hex()), "the oldest goes first");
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
                prune::run(&s, NOW, || own(&me));
            }
        }
    }
    prune::run(&s, NOW, || own(&me));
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
    let gone = event(&them, 1, "nobody refers to this", &[], t);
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
    prune::run(&s, NOW, || own(&me));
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
