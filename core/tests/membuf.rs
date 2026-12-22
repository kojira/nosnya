//! What the database keeps after a burst of writes (as after coming back to the app).
//! cargo test --release --test membuf -- --ignored --nocapture
use std::time::{Duration, Instant};

use nosnya_core::store::Store;
use nostr::prelude::*;

#[repr(C)]
#[derive(Default)]
struct Stats { blocks: u32, in_use: usize, max: usize, allocated: usize }
extern "C" { fn malloc_zone_statistics(zone: *mut std::ffi::c_void, stats: *mut Stats); }
extern "C" { fn getpid() -> i32; fn proc_pid_rusage(pid: i32, flavor: i32, buf: *mut u64) -> i32; }
/// phys_footprint, what iOS counts against the app
fn footprint() -> f64 {
    let mut b = [0u64; 64];
    unsafe { proc_pid_rusage(getpid(), 2, b.as_mut_ptr()) };
    b[2 + 7] as f64 / 1048576.0
}
fn in_use() -> f64 {
    let mut s = Stats::default();
    unsafe { malloc_zone_statistics(std::ptr::null_mut(), &mut s) };
    s.in_use as f64 / 1048576.0
}

#[test]
#[ignore]
fn memory_after_bursts() {
    let dir = std::env::temp_dir().join(format!("nosnya-buf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let keys: Vec<Keys> = (0..200).map(|_| Keys::generate()).collect();
    println!("before open {:.1} MB, footprint {:.1}", in_use(), footprint());
    let store = Store::open(dir.to_str().unwrap(), 1024 * 1024 * 1024).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    println!("open {:.1} MB, footprint {:.1}", in_use(), footprint());
    let mut at = 1_700_000_000u64;
    for burst in [500usize, 500, 2000, 4000, 8000, 8000, 8000, 8000, 8000, 8000, 500, 500] {
        // made first, so that they arrive all at once
        let msgs: Vec<(String, String)> = (0..burst)
            .map(|i| {
                at += 1;
                let e = EventBuilder::new(Kind::TextNote, format!("message {at} {}", "あいうえお".repeat(12)))
                    .tag(Tag::public_key(keys[(i * 7) % 200].public_key()))
                    .custom_created_at(Timestamp::from(at))
                    .finalize(&keys[i % 200])
                    .unwrap();
                (e.id.to_hex(), format!(r#"["EVENT","s",{}]"#, e.as_json()))
            })
            .collect();
        let t = Instant::now();
        for (_, m) in &msgs { store.ingest_from(m, "wss://relay.example").unwrap(); }
        while !msgs.iter().rev().all(|(id, _)| store.has_note(id)) {
            assert!(t.elapsed() < Duration::from_secs(60), "{} of {burst} stored", msgs.iter().filter(|(id, _)| store.has_note(id)).count());
            std::thread::sleep(Duration::from_millis(20));
        }
        let took = t.elapsed();
        drop(msgs);
        std::thread::sleep(Duration::from_millis(300));
        println!("burst {burst}: kept {:.1} MB, footprint {:.1}, {took:?}", in_use(), footprint());
    }
    drop(store);
    std::thread::sleep(Duration::from_millis(300));
    println!("closed {:.1} MB", in_use());
    let _ = std::fs::remove_dir_all(&dir);
}
