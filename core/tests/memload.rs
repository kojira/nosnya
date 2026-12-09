//! Memory under load: ingest N channel messages, then run the UI queries.
//! cargo test --release --test memload -- --ignored --nocapture
use std::time::{Duration, Instant};

use nosnya_core::store::Store;
use nostr::prelude::*;

/// phys_footprint (what iOS counts against the app), plus mapped-file size.
fn rss_mb() -> String {
    let out = std::process::Command::new("footprint").arg(std::process::id().to_string()).output().unwrap();
    let s = String::from_utf8_lossy(&out.stdout);
    let pick = |k: &str| s.lines().find(|l| l.contains(k)).map(|l| l.split_whitespace().take(4).collect::<Vec<_>>().join(" ")).unwrap_or_default();
    format!("footprint[{}] mapped[{}]", pick("phys_footprint:"), pick("mapped file"))
}

#[test]
#[ignore]
fn memory_under_load() {
    let dir = std::env::temp_dir().join(format!("nosnya-mem-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(dir.to_str().unwrap(), 512 * 1024 * 1024).unwrap();
    println!("open: {}", rss_mb());
    let keys: Vec<Keys> = (0..50).map(|_| Keys::generate()).collect();
    let chans: Vec<String> = (0..30)
        .map(|i| {
            let e = EventBuilder::new(Kind::ChannelCreation, format!(r#"{{"name":"ch{i}"}}"#)).finalize(&keys[0]).unwrap();
            store.ingest_relay_message(&format!(r#"["EVENT","s",{}]"#, e.as_json())).unwrap();
            e.id.to_hex()
        })
        .collect();
    let n = 50_000u64;
    let t = Instant::now();
    for i in 0..n {
        let c = &chans[(i % 30) as usize];
        let e = EventBuilder::new(Kind::ChannelMessage, format!("message {i} {}", "あいうえお".repeat(8)))
            .tag(Tag::parse(["e", c.as_str(), "", "root"]).unwrap())
            .custom_created_at(Timestamp::from(1_700_000_000 + i))
            .finalize(&keys[(i % 50) as usize])
            .unwrap();
        store.ingest_relay_message(&format!(r#"["EVENT","s",{}]"#, e.as_json())).unwrap();
    }
    println!("queued {n} in {:?}: {}", t.elapsed(), rss_mb());
    let f = serde_json::json!({"kinds": [42], "#e": [chans[29]]}).to_string();
    assert!(store.wait_for(&f, (n / 30) as usize, Duration::from_secs(120)));
    std::thread::sleep(Duration::from_secs(2));
    println!("ingested in {:?}: {}", t.elapsed(), rss_mb());
    for _ in 0..20 {
        let l = store.active_channels(3000, 60).unwrap();
        assert_eq!(l.len(), 30);
        let m = store.channel_messages(&chans[0], 200, None).unwrap();
        assert_eq!(m.len(), 200);
    }
    println!("after queries: {}", rss_mb());
    let t = Instant::now();
    for _ in 0..100 {
        store.channel_messages(&chans[1], 200, None).unwrap();
    }
    println!("channel_messages(200): {:?}/call", t.elapsed() / 100);
    let t = Instant::now();
    for _ in 0..20 {
        store.active_channels(3000, 60).unwrap();
    }
    println!("active_channels(3000): {:?}/call", t.elapsed() / 20);
    let size = std::fs::metadata(dir.join("data.mdb")).unwrap().len();
    println!("db: {:.1} MB", size as f64 / 1e6);
}
