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
    let chans = e.channels(10);
    println!("channels: {}", chans.len());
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
}
