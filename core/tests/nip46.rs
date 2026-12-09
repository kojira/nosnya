//! NIP-46 against `nak bunker` on a local `nak serve` relay.
//! cargo test --test nip46 -- --ignored --nocapture
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use nosnya_core::engine::{Engine, Observer};
use nostr::prelude::*;

struct Nop;
impl Observer for Nop {
    fn changed(&self) {}
}
struct Kill(Child);
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}
fn nak() -> String {
    format!("{}/go/bin/nak", std::env::var("HOME").unwrap())
}

#[test]
#[ignore]
fn bunker_login_and_post() {
    let port = 11000 + (std::process::id() % 300) as u16;
    let url = format!("ws://localhost:{port}");
    let _relay = Kill(Command::new(nak()).args(["serve", "--port", &port.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    std::thread::sleep(Duration::from_secs(1));

    // the user's real key lives only in the bunker
    let user = Keys::generate();
    let mut bunker = Command::new(nak())
        .args(["bunker", "--sec", &user.secret_key().to_secret_hex(), "-s", "s3cret", &url])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // nak prints the bunker:// URI
    let err = bunker.stderr.take().unwrap();
    let out = bunker.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    for r in [Box::new(err) as Box<dyn std::io::Read + Send>, Box::new(out)] {
        let tx = tx.clone();
        std::thread::spawn(move || {
            for l in BufReader::new(r).lines().map_while(Result::ok) {
                let _ = tx.send(l);
            }
        });
    }
    let _bunker = Kill(bunker);
    let mut uri = String::new();
    while let Ok(l) = rx.recv_timeout(Duration::from_secs(10)) {
        if let Some(i) = l.find("bunker://") {
            uri = l[i..].split_whitespace().next().unwrap().to_string();
            break;
        }
    }
    assert!(!uri.is_empty(), "no bunker uri");
    let uri = if uri.contains("secret=") { uri } else { format!("{uri}&secret=s3cret") };
    println!("uri {uri}");

    let dir = std::env::temp_dir().join(format!("nosnya-46-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.set_observer(Arc::new(Nop));
    e.set_fallback_relays(vec![format!("{url}/")]);
    e.configure_cluster(false);
    e.clone().start();

    let session = e.login_bunker(uri).unwrap();
    println!("session {}", session.len());
    assert_eq!(e.my_pubkey().unwrap(), user.public_key().to_hex());
    assert_eq!(e.signer_kind(), "remote");

    // post a note through the remote signer
    let sent = e.post_note("bunker から投稿".into(), None).unwrap();
    assert!(sent.is_empty(), "remote signing is async");
    for _ in 0..40 {
        if e.signing_status().waiting == 0 { break; }
        std::thread::sleep(Duration::from_millis(250));
    }
    let st = e.signing_status();
    println!("signing {} err {:?}", st.waiting, st.last_error);
    assert_eq!(st.waiting, 0);
    assert!(st.last_error.is_none());
    std::thread::sleep(Duration::from_millis(800));
    let q = Command::new(nak()).args(["req", "-k", "1", "-a", &user.public_key().to_hex(), &url]).output().unwrap();
    let got = String::from_utf8_lossy(&q.stdout);
    println!("relay: {got}");
    assert!(got.contains("bunker から投稿"));

    // restore from the saved session in a fresh engine
    let dir2 = std::env::temp_dir().join(format!("nosnya-46b-{}", std::process::id()));
    let e2 = Engine::new(dir2.to_string_lossy().into_owned()).unwrap();
    e2.set_fallback_relays(vec![format!("{url}/")]);
    e2.configure_cluster(false);
    e2.clone().start();
    e2.restore_remote(session).unwrap();
    std::thread::sleep(Duration::from_secs(1));
    e2.post_note("復元後の投稿".into(), None).unwrap();
    for _ in 0..40 {
        if e2.signing_status().waiting == 0 { break; }
        std::thread::sleep(Duration::from_millis(250));
    }
    assert!(e2.signing_status().last_error.is_none(), "{:?}", e2.signing_status().last_error);
    std::thread::sleep(Duration::from_millis(800));
    let q = Command::new(nak()).args(["req", "-k", "1", "-a", &user.public_key().to_hex(), &url]).output().unwrap();
    assert!(String::from_utf8_lossy(&q.stdout).contains("復元後の投稿"));
}

#[test]
#[ignore]
fn nostrconnect_login() {
    let port = 11400 + (std::process::id() % 300) as u16;
    let url = format!("ws://localhost:{port}");
    let _relay = Kill(Command::new(nak()).args(["serve", "--port", &port.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    std::thread::sleep(Duration::from_secs(1));
    let user = Keys::generate();
    let dir = std::env::temp_dir().join(format!("nosnya-nc-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.configure_cluster(false);
    e.set_fallback_relays(vec![format!("{url}/")]);
    e.clone().start();
    let uri = e.begin_nostrconnect(vec![url.clone()]).unwrap();
    println!("uri {uri}");
    assert!(uri.starts_with("nostrconnect://"));
    std::thread::sleep(Duration::from_secs(1));
    // act as the signer app: parse the URI, send "connect" result = secret,
    // then answer get_public_key, all over the relay
    let parsed = nostr::nips::nip46::NostrConnectUri::parse(&uri).unwrap();
    let client_pk = match &parsed {
        nostr::nips::nip46::NostrConnectUri::Client { public_key, .. } => *public_key,
        _ => panic!(),
    };
    let secret = parsed.secret().unwrap().to_string();
    let signer = user.clone();
    let url2 = url.clone();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async move {
            use futures_util::{SinkExt, StreamExt};
            use nostr::nips::nip46::NostrConnectMessage;
            let (mut ws, _) = tokio_tungstenite::connect_async(url2.as_str()).await.unwrap();
            let send = |m: NostrConnectMessage| {
                let c = signer.nip44_encrypt(&client_pk, &m.as_json()).unwrap();
                EventBuilder::new(Kind::NostrConnect, c).tag(Tag::public_key(client_pk)).finalize(&signer).unwrap()
            };
            let hello = send(NostrConnectMessage::Response { id: "x1".into(), result: Some(secret), error: None });
            ws.send(tokio_tungstenite::tungstenite::Message::text(format!("[\"EVENT\",{}]", hello.as_json()))).await.unwrap();
            let req = serde_json::json!(["REQ", "s", {"kinds": [24133], "#p": [signer.public_key().to_hex()]}]).to_string();
            ws.send(tokio_tungstenite::tungstenite::Message::text(req)).await.unwrap();
            while let Some(Ok(m)) = ws.next().await {
                let tokio_tungstenite::tungstenite::Message::Text(t) = m else { continue };
                let v: serde_json::Value = serde_json::from_str(t.as_str()).unwrap();
                if v[0] != "EVENT" { continue; }
                let ev = Event::from_json(v[2].to_string()).unwrap();
                let plain = signer.nip44_decrypt(&ev.pubkey, &ev.content).unwrap();
                if let Ok(NostrConnectMessage::Request { id, method, .. }) = NostrConnectMessage::from_json(&plain) {
                    if method == nostr::nips::nip46::NostrConnectMethod::GetPublicKey {
                        let r = send(NostrConnectMessage::Response { id, result: Some(signer.public_key().to_hex()), error: None });
                        ws.send(tokio_tungstenite::tungstenite::Message::text(format!("[\"EVENT\",{}]", r.as_json()))).await.unwrap();
                    }
                }
            }
        });
    });
    let session = e.wait_nostrconnect().unwrap();
    assert!(!session.is_empty());
    assert_eq!(e.my_pubkey().unwrap(), user.public_key().to_hex());
}

/// Bunker on plain ws://127.0.0.1 (like a signer app on the same phone), and the
/// relay going away and coming back (VPN reconnect): signing must recover.
#[test]
#[ignore]
fn bunker_localhost_ws_reconnects() {
    let port = 4869 + 100 + (std::process::id() % 200) as u16;
    let url = format!("ws://127.0.0.1:{port}");
    let mut relay = Kill(Command::new(nak()).args(["serve", "--port", &port.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    std::thread::sleep(Duration::from_secs(1));
    let user = Keys::generate();
    let spawn_bunker = |sec: &str| {
        let mut b = Command::new(nak()).args(["bunker", "--sec", sec, "-s", "s3cret", &url]).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let err = b.stderr.take().unwrap();
        let out = b.stdout.take().unwrap();
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        for r in [Box::new(err) as Box<dyn std::io::Read + Send>, Box::new(out)] {
            let tx = tx.clone();
            std::thread::spawn(move || {
                for l in BufReader::new(r).lines().map_while(Result::ok) {
                    let _ = tx.send(l);
                }
            });
        }
        (Kill(b), rx)
    };
    let (bunker, rx) = spawn_bunker(&user.secret_key().to_secret_hex());
    let mut uri = String::new();
    while let Ok(l) = rx.recv_timeout(Duration::from_secs(10)) {
        if let Some(i) = l.find("bunker://") {
            uri = l[i..].split_whitespace().next().unwrap().to_string();
            break;
        }
    }
    let uri = if uri.contains("secret=") { uri } else { format!("{uri}&secret=s3cret") };
    assert!(uri.contains("127.0.0.1"), "{uri}");
    let dir = std::env::temp_dir().join(format!("nosnya-46l-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.set_observer(Arc::new(Nop));
    e.set_fallback_relays(vec![format!("{url}/")]);
    e.configure_cluster(false);
    e.clone().start();
    e.login_bunker(uri).unwrap();
    assert_eq!(e.my_pubkey().unwrap(), user.public_key().to_hex());

    // the relay goes away and comes back on the same address; the signer
    // (which remembers us, like a real signer app) reconnects too
    let _ = relay.0.kill();
    let _ = relay.0.wait();
    std::thread::sleep(Duration::from_secs(2));
    relay = Kill(Command::new(nak()).args(["serve", "--port", &port.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    std::thread::sleep(Duration::from_secs(6));
    e.post_note("つなぎ直したあとの投稿".into(), None).unwrap();
    for _ in 0..80 {
        if e.signing_status().waiting == 0 { break; }
        std::thread::sleep(Duration::from_millis(250));
    }
    let st = e.signing_status();
    assert!(st.last_error.is_none() && st.waiting == 0, "{:?} waiting {}", st.last_error, st.waiting);
    std::thread::sleep(Duration::from_millis(800));
    let q = Command::new(nak()).args(["req", "-k", "1", "-a", &user.public_key().to_hex(), &url]).output().unwrap();
    assert!(String::from_utf8_lossy(&q.stdout).contains("つなぎ直したあとの投稿"));
    drop(bunker);
    drop(relay);
}
