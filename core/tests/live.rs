//! Live test against real relays. Run: cargo test --test live -- --ignored --nocapture
use std::sync::Arc;
use std::time::Duration;

use nosra_core::engine::{Engine, Observer};

struct Print;
impl Observer for Print {
    fn changed(&self) {}
}

#[test]
#[ignore]
fn live_cluster_and_chat() {
    let dir = std::env::temp_dir().join(format!("nosra-live-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.set_observer(Arc::new(Print));
    e.clone().start();
    std::thread::sleep(Duration::from_secs(25));
    let c = e.cluster_info();
    println!("cluster: {} using_cluster={}", c.status, c.using_cluster);
    for r in &c.relays {
        println!("  {} {} {:?}ms load={:?} {} {}", r.url, r.state, r.connect_ms, r.load, r.role, r.note);
    }
    let chans = e.channels(0, 10);
    println!("channels: {} (index {})", chans.len(), e.channel_count());
    for ch in &chans {
        println!("  {} [{}] {} {}: {}", ch.name, ch.recent_count, ch.last_at, ch.last_author, ch.last_content.chars().take(40).collect::<String>());
    }
    assert!(!chans.is_empty(), "no channels received");
    let first = &chans[0];
    e.open_channel(first.id.clone());
    std::thread::sleep(Duration::from_secs(5));
    let msgs = e.messages(first.id.clone(), 10, None);
    for m in &msgs {
        println!("    {} {}: {}", m.created_at, m.author, m.content.chars().take(50).collect::<String>());
    }
    assert!(!msgs.is_empty());

    // older channels: keep asking relays until they run out or we have many
    let before = e.channel_count();
    for _ in 0..5 {
        e.clone().load_older_channels();
        std::thread::sleep(Duration::from_secs(6));
    }
    let after = e.channel_count();
    let oldest = e.channels(after - 1, 1);
    println!("channel index {before} -> {after}, oldest activity {:?}", oldest.first().map(|c| (c.name.clone(), c.last_at)));
    assert!(after > before);

    // older messages of the busiest channel
    let id = first.id.clone();
    let m0 = e.messages(id.clone(), 500, None);
    let oldest_t = m0.first().unwrap().created_at;
    for _ in 0..3 {
        let o = e.messages(id.clone(), 1, None).len();
        let _ = o;
        let t = e.messages(id.clone(), 100_000, None).first().unwrap().created_at;
        e.clone().load_older_messages(id.clone(), t);
        std::thread::sleep(Duration::from_secs(5));
    }
    let m1 = e.messages(id.clone(), 100_000, None);
    println!("messages {} (oldest {}) -> {} (oldest {})", m0.len(), oldest_t, m1.len(), m1.first().unwrap().created_at);
    // page back with `before` covers everything without gaps
    let mut seen = 0;
    let mut cursor = None;
    loop {
        let page = e.messages(id.clone(), 50, cursor);
        if page.is_empty() { break; }
        seen += page.len();
        cursor = Some(page.first().unwrap().created_at);
    }
    println!("paged back {seen} of {}", m1.len());
}
