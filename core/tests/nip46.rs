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
    let sent = e.post_note("bunker から投稿".into(), None, None, false, None).unwrap();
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
    e2.post_note("復元後の投稿".into(), None, None, false, None).unwrap();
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
    e.post_note("つなぎ直したあとの投稿".into(), None, None, false, None).unwrap();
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

/// Publishes a follow list of `n` random pubkeys for `user` on `url`.
fn seed_follow_list(url: &str, user: &Keys, n: usize) -> Event {
    let tags: Vec<Tag> = (0..n).map(|_| Tag::public_key(Keys::generate().public_key())).collect();
    let list = EventBuilder::new(Kind::ContactList, "").tags(tags).finalize(user).unwrap();
    let mut c = Command::new(nak()).args(["event", url]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    {
        use std::io::Write;
        c.stdin.take().unwrap().write_all(list.as_json().as_bytes()).unwrap();
    }
    c.wait().unwrap();
    list
}

/// Follow lists on the relay for `pubkey`.
fn follow_lists(url: &str, pubkey: &str) -> Vec<Event> {
    let q = Command::new(nak()).args(["req", "-k", "3", "-a", pubkey, url]).output().unwrap();
    String::from_utf8_lossy(&q.stdout).lines().filter_map(|l| Event::from_json(l).ok()).collect()
}

fn engine_logged_in(url: &str, uri: String, tag: &str) -> (Arc<Engine>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("nosnya-46{tag}-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.set_observer(Arc::new(Nop));
    e.set_fallback_relays(vec![format!("{url}/")]);
    e.configure_cluster(false);
    e.clone().start();
    e.login_bunker(uri).unwrap();
    (e, dir)
}

fn wait_following(e: &Engine, me: &str, n: usize) {
    for _ in 0..40 {
        if e.profile(me.to_string()).following == Some(n as u32) { break; }
        std::thread::sleep(Duration::from_millis(250));
    }
    assert_eq!(e.profile(me.to_string()).following, Some(n as u32));
}

/// A signer that reads only the original NIP-44 v2 format (plaintext up to
/// 65535 bytes, like older signer apps): a bigger request gets no answer.
/// Returns its bunker URI.
fn spawn_classic_signer(url: &str, user: &Keys) -> String {
    use nostr::nips::nip46::{NostrConnectMessage, NostrConnectRequest, ResponseResult};
    let signer = user.clone();
    let url2 = url.to_string();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async move {
            use futures_util::{SinkExt, StreamExt};
            use tokio_tungstenite::tungstenite::Message;
            let (mut ws, _) = tokio_tungstenite::connect_async(url2.as_str()).await.unwrap();
            let req = serde_json::json!(["REQ", "s", {"kinds": [24133], "#p": [signer.public_key().to_hex()]}]).to_string();
            ws.send(Message::text(req)).await.unwrap();
            while let Some(Ok(m)) = ws.next().await {
                let Message::Text(t) = m else { continue };
                let v: serde_json::Value = serde_json::from_str(t.as_str()).unwrap();
                if v[0] != "EVENT" { continue; }
                let ev = Event::from_json(v[2].to_string()).unwrap();
                let Ok(plain) = signer.nip44_decrypt(&ev.pubkey, &ev.content) else { continue };
                if plain.len() > 65535 { continue; }
                let Ok(NostrConnectMessage::Request { id, method, params }) = NostrConnectMessage::from_json(&plain) else { continue };
                let result = match NostrConnectRequest::from_message(method, params).unwrap() {
                    NostrConnectRequest::Connect { .. } => ResponseResult::Ack,
                    NostrConnectRequest::GetPublicKey => ResponseResult::GetPublicKey(signer.public_key()),
                    NostrConnectRequest::SignEvent(u) => ResponseResult::SignEvent(Box::new(signer.sign_event(u).unwrap())),
                    _ => continue,
                };
                let r = NostrConnectMessage::response(id, nostr::nips::nip46::NostrConnectResponse::with_result(result));
                let c = signer.nip44_encrypt(&ev.pubkey, &r.as_json()).unwrap();
                let out = EventBuilder::new(Kind::NostrConnect, c).tag(Tag::public_key(ev.pubkey)).finalize(&signer).unwrap();
                ws.send(Message::text(format!("[\"EVENT\",{}]", out.as_json()))).await.unwrap();
            }
        });
    });
    std::thread::sleep(Duration::from_secs(1));
    format!("bunker://{}?relay={}", user.public_key().to_hex(), url)
}

/// `nak bunker` reads the extended NIP-44 format (nips#1907): a follow list
/// whose request is over 65535 bytes is signed, and keeps every old entry.
#[test]
#[ignore]
fn follow_large_list_extended_nip44_signer() {
    let port = 13300 + (std::process::id() % 200) as u16;
    let url = format!("ws://127.0.0.1:{port}");
    let _relay = Kill(Command::new(nak()).args(["serve", "--port", &port.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    std::thread::sleep(Duration::from_secs(1));
    let user = Keys::generate();
    let me = user.public_key().to_hex();
    let old = seed_follow_list(&url, &user, 1100);
    let mut b = Command::new(nak()).args(["bunker", "--sec", &user.secret_key().to_secret_hex(), "-s", "s3cret", &url]).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    for r in [Box::new(b.stderr.take().unwrap()) as Box<dyn std::io::Read + Send>, Box::new(b.stdout.take().unwrap())] {
        let tx = tx.clone();
        std::thread::spawn(move || {
            for l in BufReader::new(r).lines().map_while(Result::ok) {
                let _ = tx.send(l);
            }
        });
    }
    let _bunker = Kill(b);
    let mut uri = String::new();
    while let Ok(l) = rx.recv_timeout(Duration::from_secs(10)) {
        if let Some(i) = l.find("bunker://") {
            uri = l[i..].split_whitespace().next().unwrap().to_string();
            break;
        }
    }
    let (e, dir) = engine_logged_in(&url, uri, "ext");
    wait_following(&e, &me, 1100);
    let target = Keys::generate().public_key().to_hex();
    e.set_following(target.clone(), true).unwrap();
    for _ in 0..80 {
        if e.signing_status().waiting == 0 { break; }
        std::thread::sleep(Duration::from_millis(250));
    }
    assert!(e.signing_status().last_error.is_none(), "{:?}", e.signing_status().last_error);
    assert!(e.profile(target.clone()).followed_by_me);
    std::thread::sleep(Duration::from_millis(800));
    let lists = follow_lists(&url, &me);
    assert_eq!(lists.len(), 1);
    let new = &lists[0];
    assert_eq!(new.tags.len(), 1101);
    assert!(old.tags.iter().all(|t| new.tags.contains(t)), "every old follow kept");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A signer limited to the original NIP-44 format: a normal follow list is
/// signed; one over 65535 bytes ends in the no-answer error, never stays
/// "waiting", and never replaces the published list.
#[test]
#[ignore]
fn follow_large_list_classic_nip44_signer_fails_visibly() {
    for (n, fits) in [(100usize, true), (1100, false)] {
        let port = 13550 + (std::process::id() % 200) as u16 + n as u16 % 7;
        let url = format!("ws://127.0.0.1:{port}");
        let _relay = Kill(Command::new(nak()).args(["serve", "--port", &port.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
        std::thread::sleep(Duration::from_secs(1));
        let user = Keys::generate();
        let me = user.public_key().to_hex();
        let old = seed_follow_list(&url, &user, n);
        let uri = spawn_classic_signer(&url, &user);
        let (e, dir) = engine_logged_in(&url, uri, &format!("cl{n}"));
        wait_following(&e, &me, n);
        let target = Keys::generate().public_key().to_hex();
        e.set_following(target.clone(), true).unwrap();
        assert_eq!(e.signing_status().waiting, 1);
        // the request times out after nosnya_core::nip46::REQUEST_TIMEOUT (60 s)
        for _ in 0..300 {
            if e.signing_status().waiting == 0 { break; }
            std::thread::sleep(Duration::from_millis(250));
        }
        let st = e.signing_status();
        assert_eq!(st.waiting, 0);
        std::thread::sleep(Duration::from_millis(800));
        let lists = follow_lists(&url, &me);
        assert_eq!(lists.len(), 1);
        if fits {
            assert!(st.last_error.is_none(), "{:?}", st.last_error);
            assert!(e.profile(target).followed_by_me);
            assert_eq!(lists[0].tags.len(), n + 1);
        } else {
            let msg = st.last_error.unwrap_or_default();
            assert_eq!(msg, "署名アプリから応答がありません");
            assert!(!e.profile(target).followed_by_me);
            assert_eq!(lists[0].id, old.id, "only the original list");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// What the scripted signer does with the next `sign_event`.
#[derive(Clone)]
enum Answer {
    Sign,
    Error(&'static str),
    Silent,
    AuthUrlThenSign,
}

/// A signer on `url` that answers `connect` / `get_public_key` and takes
/// `sign_event` answers from `script` (then signs). Returns its bunker URI.
fn spawn_scripted_signer(url: &str, user: &Keys, script: Arc<std::sync::Mutex<std::collections::VecDeque<Answer>>>) -> String {
    use nostr::nips::nip46::{NostrConnectMessage, NostrConnectRequest, NostrConnectResponse, ResponseResult};
    let signer = user.clone();
    let url2 = url.to_string();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async move {
            use futures_util::{SinkExt, StreamExt};
            use tokio_tungstenite::tungstenite::Message;
            let (mut ws, _) = tokio_tungstenite::connect_async(url2.as_str()).await.unwrap();
            let req = serde_json::json!(["REQ", "s", {"kinds": [24133], "#p": [signer.public_key().to_hex()]}]).to_string();
            ws.send(Message::text(req)).await.unwrap();
            let wrap = |to: PublicKey, m: NostrConnectMessage| {
                let c = signer.nip44_encrypt(&to, &m.as_json()).unwrap();
                let out = EventBuilder::new(Kind::NostrConnect, c).tag(Tag::public_key(to)).finalize(&signer).unwrap();
                Message::text(format!("[\"EVENT\",{}]", out.as_json()))
            };
            while let Some(Ok(m)) = ws.next().await {
                let Message::Text(t) = m else { continue };
                let v: serde_json::Value = serde_json::from_str(t.as_str()).unwrap();
                if v[0] != "EVENT" { continue; }
                let ev = Event::from_json(v[2].to_string()).unwrap();
                let Ok(plain) = signer.nip44_decrypt(&ev.pubkey, &ev.content) else { continue };
                let Ok(NostrConnectMessage::Request { id, method, params }) = NostrConnectMessage::from_json(&plain) else { continue };
                let res = match NostrConnectRequest::from_message(method, params).unwrap() {
                    NostrConnectRequest::Connect { .. } => NostrConnectResponse::with_result(ResponseResult::Ack),
                    NostrConnectRequest::GetPublicKey => NostrConnectResponse::with_result(ResponseResult::GetPublicKey(signer.public_key())),
                    NostrConnectRequest::SignEvent(u) => {
                        let answer = script.lock().unwrap().pop_front().unwrap_or(Answer::Sign);
                        match answer {
                            Answer::Sign => NostrConnectResponse::with_result(ResponseResult::SignEvent(Box::new(signer.sign_event(u).unwrap()))),
                            Answer::Error(e) => NostrConnectResponse::with_error(e),
                            Answer::Silent => continue,
                            Answer::AuthUrlThenSign => {
                                let auth = NostrConnectResponse::new(Some(ResponseResult::AuthUrl), Some("https://signer.invalid/approve".into()));
                                ws.send(wrap(ev.pubkey, NostrConnectMessage::response(id.clone(), auth))).await.unwrap();
                                tokio::time::sleep(Duration::from_secs(2)).await;
                                NostrConnectResponse::with_result(ResponseResult::SignEvent(Box::new(signer.sign_event(u).unwrap())))
                            }
                        }
                    }
                    _ => continue,
                };
                ws.send(wrap(ev.pubkey, NostrConnectMessage::response(id, res))).await.unwrap();
            }
        });
    });
    std::thread::sleep(Duration::from_secs(1));
    format!("bunker://{}?relay={}", user.public_key().to_hex(), url)
}

/// Waits until no remote signing is pending; returns the last error.
fn wait_signed(e: &Engine, secs: u64) -> Option<String> {
    for _ in 0..secs * 4 {
        if e.signing_status().waiting == 0 { break; }
        std::thread::sleep(Duration::from_millis(250));
    }
    let st = e.signing_status();
    assert_eq!(st.waiting, 0, "still waiting after {secs} s");
    st.last_error
}

fn notes_on(url: &str, pubkey: &str) -> String {
    let q = Command::new(nak()).args(["req", "-k", "1", "-a", pubkey, url]).output().unwrap();
    String::from_utf8_lossy(&q.stdout).into_owned()
}

/// A refused profile (the signer does not allow kind 0), a request the signer
/// never answers and an auth_url challenge: each ends visibly, and the next
/// post is signed without restarting.
#[test]
#[ignore]
fn remote_sign_recovers_after_refusal_silence_and_auth_url() {
    let port = 13800 + (std::process::id() % 200) as u16;
    let url = format!("ws://127.0.0.1:{port}");
    let _relay = Kill(Command::new(nak()).args(["serve", "--port", &port.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    std::thread::sleep(Duration::from_secs(1));
    let user = Keys::generate();
    let me = user.public_key().to_hex();
    let script = Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new()));
    let uri = spawn_scripted_signer(&url, &user, script.clone());
    let (e, dir) = engine_logged_in(&url, uri, "rec");
    let profile = |name: &str| nosnya_core::engine::EditableProfile { name: name.into(), display_name: String::new(), about: String::new(), picture: String::new(), banner: String::new(), website: String::new(), nip05: String::new(), lud16: String::new(), birth_year: 0, birth_month: 0, birth_day: 0 };

    // the profile save waits for the signer and reports the refusal
    script.lock().unwrap().push_back(Answer::Error("sign_event: kind 0 is not permitted"));
    let err = e.update_profile(profile("refused")).unwrap_err().to_string();
    assert_eq!(err, "署名アプリでこの種類の署名が許可されていません（kind 0）");
    assert_eq!(e.signing_status().last_error.as_deref(), Some(err.as_str()));
    assert_eq!(e.signing_status().waiting, 0);
    e.post_note("拒否のあとの投稿".into(), None, None, false, None).unwrap();
    assert_eq!(wait_signed(&e, 10), None, "a success clears the old error");

    // an approved profile is signed before update_profile returns
    e.update_profile(profile("signed")).unwrap();
    assert_eq!(e.signing_status().waiting, 0);

    // a denial
    script.lock().unwrap().push_back(Answer::Error("denied"));
    e.post_note("断られる投稿".into(), None, None, false, None).unwrap();
    assert_eq!(wait_signed(&e, 10).as_deref(), Some("署名アプリで拒否されました"));

    // no answer at all: times out, then the next post goes through
    script.lock().unwrap().push_back(Answer::Silent);
    e.post_note("返事のない投稿".into(), None, None, false, None).unwrap();
    assert_eq!(wait_signed(&e, 75).as_deref(), Some("署名アプリから応答がありません"));
    e.post_note("時間切れのあとの投稿".into(), None, None, false, None).unwrap();
    assert_eq!(wait_signed(&e, 10), None);

    // auth_url: shown while that request waits, gone once it is answered
    script.lock().unwrap().push_back(Answer::AuthUrlThenSign);
    e.post_note("承認ページを開く投稿".into(), None, None, false, None).unwrap();
    let mut seen = false;
    for _ in 0..40 {
        if e.signer_auth_url().is_some() { seen = true; break; }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(seen, "auth_url offered while waiting");
    assert_eq!(wait_signed(&e, 10), None);
    assert_eq!(e.signer_auth_url(), None, "no stale approval link");

    std::thread::sleep(Duration::from_millis(800));
    let got = notes_on(&url, &me);
    for t in ["拒否のあとの投稿", "時間切れのあとの投稿", "承認ページを開く投稿"] {
        assert!(got.contains(t), "{t} missing");
    }
    assert!(!got.contains("断られる投稿") && !got.contains("返事のない投稿"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// TCP proxy to `upstream`. `cut()` turns every open connection into a black
/// hole (bytes are read and dropped, nothing is closed: a half-open path after
/// sleep or a network change); connections made afterwards pass normally.
struct HalfOpenProxy {
    port: u16,
    epoch: Arc<std::sync::atomic::AtomicU64>,
}
impl HalfOpenProxy {
    fn start(upstream: u16) -> Self {
        use std::sync::atomic::Ordering;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let epoch = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let ep = epoch.clone();
        std::thread::spawn(move || {
            for down in listener.incoming().map_while(Result::ok) {
                let up = std::net::TcpStream::connect(("127.0.0.1", upstream)).unwrap();
                let born = ep.load(Ordering::Acquire);
                for (mut from, mut to) in [(down.try_clone().unwrap(), up.try_clone().unwrap()), (up, down)] {
                    let ep = ep.clone();
                    std::thread::spawn(move || {
                        use std::io::{Read, Write};
                        let mut buf = [0u8; 16384];
                        while let Ok(n) = from.read(&mut buf) {
                            if n == 0 { break; }
                            if ep.load(Ordering::Acquire) == born && to.write_all(&buf[..n]).is_err() { break; }
                        }
                    });
                }
            }
        });
        HalfOpenProxy { port, epoch }
    }
    fn cut(&self) {
        self.epoch.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    }
}

/// The signer connection dies without a close (half-open). A post made then is
/// still signed: the dead connection is found by ping, replaced, and the
/// waiting request is sent again. Coming back to the foreground
/// (`retry_relays`) checks at once.
#[test]
#[ignore]
fn remote_sign_survives_half_open_signer_connection() {
    let port = 14050 + (std::process::id() % 200) as u16;
    let direct = format!("ws://127.0.0.1:{port}");
    let _relay = Kill(Command::new(nak()).args(["serve", "--port", &port.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    std::thread::sleep(Duration::from_secs(1));
    let proxy = HalfOpenProxy::start(port);
    let user = Keys::generate();
    let me = user.public_key().to_hex();
    let script = Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new()));
    // the signer sits on the relay directly; the app reaches it through the proxy
    let uri = spawn_scripted_signer(&direct, &user, script).replace(&direct, &format!("ws://127.0.0.1:{}", proxy.port));
    let dir = std::env::temp_dir().join(format!("nosnya-46half-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.set_observer(Arc::new(Nop));
    e.set_fallback_relays(vec![format!("{direct}/")]);
    e.configure_cluster(false);
    e.clone().start();
    e.login_bunker(uri).unwrap();

    // found by the regular ping
    proxy.cut();
    let started = std::time::Instant::now();
    e.post_note("半開きのあとの投稿".into(), None, None, false, None).unwrap();
    assert_eq!(wait_signed(&e, 45), None);
    println!("signed after a silent cut in {:?}", started.elapsed());

    // found at once when the app comes back
    proxy.cut();
    let started = std::time::Instant::now();
    e.post_note("戻ったときの投稿".into(), None, None, false, None).unwrap();
    e.retry_relays();
    assert_eq!(wait_signed(&e, 20), None);
    assert!(started.elapsed() < Duration::from_secs(15), "{:?}", started.elapsed());

    std::thread::sleep(Duration::from_millis(800));
    let got = notes_on(&direct, &me);
    assert!(got.contains("半開きのあとの投稿") && got.contains("戻ったときの投稿"));
    let _ = std::fs::remove_dir_all(&dir);
}
