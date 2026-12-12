use super::*;
use axum::Json;
use futures_util::{SinkExt, StreamExt};
use nostr::prelude::{EventBuilder, FinalizeEvent, Keys, Kind, Tag};
use serde_json::{json, Value};
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use tokio::{
    net::TcpListener,
    time::{sleep, timeout},
};
use tokio_tungstenite::{connect_async, tungstenite::Message};

const ENDPOINT: &str = "https://example.invalid/register";
fn proof(k: &Keys, body: &[u8], time: u64) -> String {
    let event = EventBuilder::new(Kind::Custom(27235), "")
        .tag(Tag::parse(["u", ENDPOINT]).unwrap())
        .tag(Tag::parse(["method", "POST"]).unwrap())
        .tag(Tag::parse(["payload", &hash(body)]).unwrap())
        .custom_created_at(Timestamp::from(time))
        .finalize(k)
        .unwrap();
    format!("Nostr {}", STANDARD.encode(event.as_json()))
}
fn registration(ch: &str) -> Value {
    json!({"token":hash("test-token"),"secret":hash("test-secret"),"channels":[ch],"language":"ja","nonce":hash("test-nonce")})
}
fn app(cap: usize) -> (App, mpsc::Receiver<delivery::Job>) {
    let (queue, rx) = mpsc::channel(cap);
    (
        App::new(
            Connection::open_in_memory().unwrap(),
            ENDPOINT.into(),
            queue,
        )
        .unwrap(),
        rx,
    )
}
fn message(k: &Keys, ch: &str, text: &str) -> Event {
    EventBuilder::new(Kind::ChannelMessage, text)
        .tag(Tag::parse(["e", ch, "", "root"]).unwrap())
        .finalize(k)
        .unwrap()
}
#[test]
fn signature_replay_rotation_and_filters() {
    let (a, mut rx) = app(8);
    let k = Keys::generate();
    let other = Keys::generate();
    let ch = hash("room");
    let reg = registration(&ch);
    let data = reg.to_string();
    let b = data.as_bytes();
    let auth = proof(&k, b, now());
    assert!(a.register(&proof(&k, b, now() - 90), b).is_err());
    assert!(a.register(&auth, &[b, b" "].concat()).is_err());
    a.register(&auth, b).unwrap();
    assert!(a.register(&auth, b).is_err());
    assert_eq!(a.receive(message(&k, &ch, "own")).unwrap(), 0);
    let old = EventBuilder::new(Kind::ChannelMessage, "old")
        .tag(Tag::parse(["e", &ch, "", "root"]).unwrap())
        .custom_created_at(Timestamp::from(now() - 200))
        .finalize(&other)
        .unwrap();
    assert_eq!(a.receive(old).unwrap(), 0);
    let valid = message(&other, &ch, "only signed");
    let tampered = valid.as_json().replace("only signed", "edited");
    if let Ok(e) = Event::from_json(tampered) {
        assert_eq!(a.receive(e).unwrap(), 0);
    }
    assert_eq!(a.receive(valid).unwrap(), 1);
    let job = rx.try_recv().unwrap();
    let mut updated = reg;
    updated["token"] = json!(hash("rotated"));
    updated["channels"] = json!([]);
    let bytes = updated.to_string();
    a.register(&proof(&other, bytes.as_bytes(), now()), bytes.as_bytes())
        .unwrap();
    let rows: i64 =
        a.db.lock()
            .unwrap()
            .query_row(
                "SELECT count(*) FROM device WHERE revision=?",
                [job.revision],
                |r| r.get(0),
            )
            .unwrap();
    assert_eq!(rows, 0);
    assert_eq!(a.receive(message(&k, &ch, "removed channel")).unwrap(), 0);
    for (target, count) in [(&k, 0), (&other, 1)] {
        let e = EventBuilder::new(Kind::TextNote, "mention")
            .tag(Tag::parse(["p", &target.public_key().to_hex()]).unwrap())
            .finalize(&Keys::generate())
            .unwrap();
        assert_eq!(a.receive(e).unwrap(), count);
    }
}

#[test]
fn indexed_fanout_is_bounded() {
    let (app, mut rx) = app(4096);
    let ch = hash("popular");
    {
        let mut db = app.db.lock().unwrap();
        let tx = db.transaction().unwrap();
        for i in 0..10000 {
            let key = hash(i.to_string());
            tx.execute(
                "INSERT INTO device VALUES(?,?,?,'ja',0,?)",
                params![key, key, key, key],
            )
            .unwrap();
            tx.execute(
                "INSERT INTO topic VALUES(?,?)",
                params![format!("p{key}"), key],
            )
            .unwrap();
            if i < 3000 {
                tx.execute(
                    "INSERT INTO topic VALUES(?,?)",
                    params![format!("e{ch}"), key],
                )
                .unwrap();
            }
        }
        tx.commit().unwrap();
    }
    let reqs = app.subscriptions().unwrap();
    assert_eq!(reqs.len(), 51);
    assert!(reqs.iter().all(|s| s.len() < 96 * 1024));
    let sender = Keys::generate();
    let e = message(&sender, &ch, "fanout");
    let start = std::time::Instant::now();
    assert_eq!(app.receive(e.clone()).unwrap(), 3000);
    println!(
        "10000 registrations, 3000 jobs queued in {:?}",
        start.elapsed()
    );
    assert_eq!(app.receive(e).unwrap(), 0);
    assert_eq!(
        app.receive(message(&sender, &ch, "backpressure")).unwrap(),
        1096
    );
    assert_eq!(rx.len(), 4096);
    while rx.try_recv().is_ok() {}
}

struct LocalRelay(Child);
impl Drop for LocalRelay {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
async fn local_relay() -> (LocalRelay, String) {
    let port = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let url = format!("ws://127.0.0.1:{port}/");
    let child = Command::new(env::var("NAK").unwrap_or_else(|_| "nak".into()))
        .args([
            "serve",
            "--hostname",
            "127.0.0.1",
            "--port",
            &port.to_string(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let guard = LocalRelay(child);
    for _ in 0..80 {
        if connect_async(&url).await.is_ok() {
            return (guard, url);
        }
        sleep(Duration::from_millis(50)).await;
    }
    panic!("local relay failed to start")
}
async fn publish(url: &str, e: &Event) {
    let (mut ws, _) = connect_async(url).await.unwrap();
    ws.send(Message::Text(
        format!(r#"["EVENT",{}]"#, e.as_json()).into(),
    ))
    .await
    .unwrap();
    let ack = timeout(Duration::from_secs(3), ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(ack.to_text().unwrap()).unwrap()[2],
        true
    );
}

/// Requires nak on PATH. Never uses a remote host, real account or APNs key.
#[tokio::test]
#[ignore]
async fn local_three_relays_http_and_apns() {
    let (app, rx) = app(16);
    let mut relays = Vec::new();
    for _ in 0..3 {
        let r = local_relay().await;
        tokio::spawn(relay::run(app.clone(), r.1.clone()));
        relays.push(r);
    }
    let outside = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (tx, mut received) = mpsc::channel(8);
    let sink = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let apns = delivery::Destination::mock(format!("http://{}", sink.local_addr().unwrap()));
    tokio::spawn(delivery::dispatch(app.clone(), rx, apns));
    let mock = Router::new().route(
        "/3/device/{token}",
        post(move |Json(v): Json<Value>| async move {
            tx.send(v).await.unwrap();
            StatusCode::OK
        }),
    );
    tokio::spawn(async move { axum::serve(sink, mock).await.unwrap() });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = app.clone().router();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let k = Keys::generate();
    let sender = Keys::generate();
    let ch = hash("channel");
    let reg = registration(&ch);
    let mut injected = reg.clone();
    injected["relays"] = json!([format!("ws://{}/", outside.local_addr().unwrap())]);
    for (body, status) in [(injected, 400), (reg.clone(), 204)] {
        let data = body.to_string();
        let auth = proof(&k, data.as_bytes(), now());
        let res = client
            .post(format!("{base}/register"))
            .header("Authorization", auth)
            .body(data)
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), status);
    }
    sleep(Duration::from_millis(550)).await;
    let event = EventBuilder::new(Kind::ChannelMessage, "not on lockscreen")
        .tag(Tag::parse(["p", &k.public_key().to_hex()]).unwrap())
        .tag(Tag::parse(["e", &ch, "", "root"]).unwrap())
        .finalize(&sender)
        .unwrap();
    for (_, url) in &relays {
        publish(url, &event).await;
    }
    let payload = timeout(Duration::from_secs(4), received.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(payload["channel"], ch);
    assert_eq!(payload["event"], event.id.to_hex());
    assert!(!payload.to_string().contains("not on lockscreen"));
    for (index, (_, url)) in relays.iter().enumerate() {
        let e = message(&sender, &ch, &format!("only {index}"));
        publish(url, &e).await;
        let p = timeout(Duration::from_secs(3), received.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(p["event"], e.id.to_hex());
    }
    assert!(timeout(Duration::from_millis(250), outside.accept())
        .await
        .is_err());
    assert_eq!(
        client
            .post(format!("{base}/revoke"))
            .json(&json!({"secret":reg["secret"]}))
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    assert!(app.subscriptions().unwrap().is_empty());
    publish(&relays[0].1, &message(&sender, &ch, "revoked")).await;
    assert!(timeout(Duration::from_millis(650), received.recv())
        .await
        .is_err());
}
