//! Going back without holes, against two local relays (`nak serve`).
//! Run: cargo test --test history -- --ignored --nocapture
use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nosnya_core::engine::Engine;
use nostr::prelude::*;

struct Relay(Child);
impl Drop for Relay {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}

fn nak() -> String {
    std::env::var("NAK").unwrap_or_else(|_| format!("{}/go/bin/nak", std::env::var("HOME").unwrap()))
}

fn serve(port: u16) -> Relay {
    let r = Relay(Command::new(nak()).args(["serve", "--port", &port.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    std::thread::sleep(Duration::from_secs(1));
    r
}

fn publish(url: &str, events: &[&Event]) {
    let mut c = Command::new(nak()).args(["event", url]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    let mut i = c.stdin.take().unwrap();
    for e in events {
        writeln!(i, "{}", e.as_json()).unwrap();
    }
    drop(i);
    c.wait().unwrap();
}

#[test]
#[ignore]
fn going_back_has_no_holes() {
    const N: u64 = 900;
    let port = 10900 + (std::process::id() % 90) as u16 * 3;
    let urls: Vec<String> = (0..3).map(|i| format!("ws://localhost:{}/", port + i)).collect();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    let who = Keys::generate();
    let ch = "ab".repeat(32);
    let at = |i: u64| Timestamp::from(now - 100 - i * 60);
    let notes: Vec<Event> = (0..N).map(|i| EventBuilder::new(Kind::TextNote, format!("n{i}")).custom_created_at(at(i)).finalize(&who).unwrap()).collect();
    let msgs: Vec<Event> = (0..N)
        .map(|i| EventBuilder::new(Kind::ChannelMessage, format!("m{i}")).tags([Tag::parse(["e", &ch, "", "root"]).unwrap()]).custom_created_at(at(i)).finalize(&who).unwrap())
        .collect();
    let dir = std::env::temp_dir().join(format!("nosnya-history-{}", std::process::id()));
    let user = format!("user:{}", who.public_key().to_hex());
    let room = format!("ch:{ch}");

    // first visit: only a few old ones arrive and stay on the device
    {
        let _r = serve(port);
        let some: Vec<&Event> = notes.iter().chain(&msgs).enumerate().filter(|(i, _)| i % 40 == 7).map(|(_, e)| e).collect();
        publish(&urls[0], &some);
        let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
        e.set_fallback_relays(vec![urls[0].clone()]);
        e.configure_cluster(false);
        e.clone().start();
        assert!(e.load_history(user.clone(), now) && e.load_history(room.clone(), now));
        println!("on the device: {} notes, {} messages", e.feed(user.clone(), 2000, None).len(), e.messages(ch.clone(), 2000, None).len());
        std::thread::sleep(Duration::from_millis(500));
    }
    // later: one relay has the even ones, another the odd ones of the newer half and all older
    let _a = serve(port + 1);
    let _b = serve(port + 2);
    for all in [&notes, &msgs] {
        publish(&urls[1], &all.iter().enumerate().filter(|(i, _)| i % 2 == 0).map(|(_, e)| e).collect::<Vec<_>>());
        publish(&urls[2], &all.iter().enumerate().filter(|(i, _)| i % 2 == 1 || *i > 450).map(|(_, e)| e).collect::<Vec<_>>());
    }
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.set_fallback_relays(urls[1..].to_vec());
    e.configure_cluster(false);
    e.clone().start();
    println!("again, before asking: {} notes", e.feed(user.clone(), 2000, None).len());
    for name in [&user, &room] {
        let (mut before, mut got, mut asked) = (now, vec![], 0);
        while before > 0 {
            let floor = e.history_covered(name.clone(), before);
            if floor == before {
                assert!(e.load_history(name.clone(), before), "a relay answers");
                asked += 1;
                assert!(asked < 40, "moves on");
                continue;
            }
            loop {
                let mut page: Vec<(u64, String)> = if name == &user {
                    e.feed_page(name.clone(), 100, before, floor).into_iter().map(|r| (r.created_at, r.content)).collect()
                } else {
                    e.messages_page(ch.clone(), 100, before, floor).into_iter().map(|r| (r.created_at, r.content)).collect()
                };
                let Some(first) = page.first().map(|p| p.0) else { break };
                page.reverse();
                got.extend(page.into_iter().map(|p| p.1));
                before = first;
            }
            before = floor;
        }
        let p = if name == &user { 'n' } else { 'm' };
        let want: Vec<String> = (0..N).map(|i| format!("{p}{i}")).collect();
        println!("{p}: {} of {N} after asking {asked} times", got.len());
        assert_eq!(got, want);
    }
    // from a point in the past up to now, from a fresh start (nothing asked yet)
    drop(e);
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.set_fallback_relays(urls[1..].to_vec());
    e.configure_cluster(false);
    e.clone().start();
    let (mut after, mut got, mut asked) = (now - 100 - 700 * 60, vec![], 0);
    while after < now {
        let up = e.history_covered_after(user.clone(), after);
        if up == after + 1 {
            assert!(e.load_history_after(user.clone(), after, 100 * 60));
            asked += 1;
            assert!(asked < 40, "moves on");
            continue;
        }
        let page = e.feed_page_after(user.clone(), 100, after, up);
        after = page.last().map_or(up - 1, |r| r.created_at);
        got.extend(page.into_iter().map(|r| r.content));
    }
    println!("up to now: {} of 700 after asking {asked} times", got.len());
    assert_eq!(got, (0..700).rev().map(|i| format!("n{i}")).collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(&dir);
}
