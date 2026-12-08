//! Posting against a local relay (`nak serve`). Run: cargo test --test post -- --ignored --nocapture
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use nosra_core::engine::{Engine, Observer};
use nostr::prelude::*;

struct Nop;
impl Observer for Nop {
    fn changed(&self) {}
}

struct Relay(Child);
impl Drop for Relay {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}

fn nak() -> String {
    std::env::var("NAK").unwrap_or_else(|_| format!("{}/go/bin/nak", std::env::var("HOME").unwrap()))
}

#[test]
#[ignore]
fn post_message_reaches_relay() {
    let port = 10600 + (std::process::id() % 300) as u16;
    let relay = Relay(Command::new(nak()).args(["serve", "--port", &port.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    std::thread::sleep(Duration::from_secs(1));
    let url = format!("ws://localhost:{port}/");

    // a channel created by someone else
    let owner = Keys::generate();
    let create = EventBuilder::new(Kind::ChannelCreation, r#"{"name":"test-room"}"#).finalize(&owner).unwrap();
    let out = Command::new(nak()).args(["event", &url]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    {
        use std::io::Write;
        out.stdin.as_ref().unwrap().write_all(create.as_json().as_bytes()).unwrap();
    }
    let o = out.wait_with_output().unwrap();
    println!("publish channel: {}", String::from_utf8_lossy(&o.stderr).trim());
    let cid = create.id.to_hex();

    let dir = std::env::temp_dir().join(format!("nosra-post-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.set_observer(Arc::new(Nop));
    e.set_fallback_relays(vec![url.clone()]);
    e.configure_cluster(false);
    let nsec = e.generate_key().unwrap();
    assert!(nsec.starts_with("nsec1"));
    e.clone().start();
    std::thread::sleep(Duration::from_secs(2));

    let sent = e.post_message(cid.clone(), "こんにちは nosra".into(), None).unwrap();
    println!("sent to {sent:?}");
    assert_eq!(sent, vec![url.clone()]);
    std::thread::sleep(Duration::from_millis(500));

    // it shows up locally right away
    let mine = e.messages(cid.clone(), 10, None);
    assert_eq!(mine.len(), 1);
    assert!(mine[0].mine);
    // and the relay has it, with the root tag and no cluster tag (cluster off)
    let q = Command::new(nak()).args(["req", "-k", "42", "-e", &cid, &url]).output().unwrap();
    let got = String::from_utf8_lossy(&q.stdout);
    println!("relay has: {got}");
    assert!(got.contains("こんにちは nosra"));
    assert!(got.contains(r#"["e",""#) && got.contains("root"));
    assert!(!got.contains(r#"["C","#));
    assert!(got.contains(r#"["client","nosra"]"#), "client tag sent by default");
    let mine = e.messages(cid.clone(), 10, None);
    assert_eq!(mine[0].client.as_deref(), Some("nosra"));

    // client tag can be turned off
    e.set_send_client_tag(false);
    e.post_message(cid.clone(), "via なし".into(), None).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let q = Command::new(nak()).args(["req", "-k", "42", "-e", &cid, &url]).output().unwrap();
    let line = String::from_utf8_lossy(&q.stdout).lines().find(|l| l.contains("via なし")).unwrap().to_string();
    assert!(!line.contains(r#""client""#));
    e.set_send_client_tag(true);

    // reply carries both markers
    let reply_to = mine[0].id.clone();
    e.post_message(cid.clone(), "返信".into(), Some(reply_to.clone())).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let msgs = e.messages(cid.clone(), 10, None);
    let reply = msgs.iter().find(|m| m.content == "返信").unwrap();
    assert_eq!(reply.reply_to.as_deref(), Some(reply_to.as_str()));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(e.unsent_count(), 0, "relay accepted everything");

    // offline: the relay goes away, a post waits in the outbox and goes out on reconnect
    drop(relay);
    std::thread::sleep(Duration::from_millis(800));
    let sent = e.post_message(cid.clone(), "オフライン中の投稿".into(), None).unwrap();
    println!("offline sent to {sent:?}, unsent={}", e.unsent_count());
    assert_eq!(e.unsent_count(), 1);
    let _relay2 = Relay(Command::new(nak()).args(["serve", "--port", &port.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    for _ in 0..40 {
        if e.unsent_count() == 0 { break; }
        std::thread::sleep(Duration::from_millis(500));
    }
    assert_eq!(e.unsent_count(), 0, "resent after reconnect");
    let q = Command::new(nak()).args(["req", "-k", "42", "-e", &cid, &url]).output().unwrap();
    assert!(String::from_utf8_lossy(&q.stdout).contains("オフライン中の投稿"));
}

#[test]
#[ignore]
fn global_feed_live() {
    let dir = std::env::temp_dir().join(format!("nosra-feed-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.set_observer(Arc::new(Nop));
    e.configure_cluster(false);
    e.clone().start();
    e.open_feed("global".into());
    std::thread::sleep(Duration::from_secs(8));
    let rows = e.feed("global".into(), 20, None);
    println!("global rows {}", rows.len());
    for r in rows.iter().rev().take(5) {
        println!("  {} k{} {}: {}", r.created_at, r.kind, r.author, r.content.chars().take(40).collect::<String>());
    }
    assert!(!rows.is_empty());
    let oldest = rows.first().unwrap().created_at;
    e.clone().load_older_feed("global".into(), oldest);
    std::thread::sleep(Duration::from_secs(6));
    let older = e.feed("global".into(), 50, Some(oldest));
    println!("older than {oldest}: {}", older.len());
    assert!(!older.is_empty());
    // with a key and no follows, home = only me
    e.generate_key().unwrap();
    assert!(e.feed("home".into(), 10, None).is_empty());
}
