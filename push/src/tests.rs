use super::*;
use axum::{routing::post, Json, Router};
use futures_util::{SinkExt, StreamExt};
use nostr::prelude::{EventBuilder, FinalizeEvent, Keys, Kind, Tag, Timestamp};
use serde_json::{json, Value};
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use tokio::{
    net::TcpListener,
    time::{sleep, timeout},
};
use tokio_tungstenite::{connect_async, tungstenite::Message};

fn now() -> u64 {
    Timestamp::now().as_secs()
}
fn millis() -> u64 {
    clock::Clock::default().millis()
}
fn app(cap: usize) -> (App, mpsc::Receiver<delivery::Job>) {
    let (queue, rx) = mpsc::channel(cap);
    (
        App::new(
            Connection::open_in_memory().unwrap(),
            Keys::generate(),
            queue,
        )
        .unwrap(),
        rx,
    )
}
fn settings(ch: &str, seq: u64) -> String {
    json!({"seq":seq,"nonce":hash(seq.to_string()),"settings":{"token":hash("token"),"language":"ja","channels":[ch]}}).to_string()
}
fn request(app: &App, dev: &Keys, user: &Keys, body: &str, answer: Option<String>) -> Event {
    let service = app.keys.public_key();
    let proof = EventBuilder::new(
        Kind::Custom(REQUEST),
        digest(service, dev.public_key(), body),
    )
    .finalize(user)
    .unwrap();
    seal(
        dev,
        service,
        REQUEST,
        &Request {
            body: body.into(),
            proof: Some(proof.as_json()),
            challenge: answer,
        },
    )
    .unwrap()
}
fn check(app: &App, dev: &Keys, e: &Event) -> Option<String> {
    let reply = app.control(e)?;
    assert_eq!(reply.pubkey, app.keys.public_key());
    let ack = open::<Ack>(dev, &reply, RESPONSE)?;
    assert_eq!(ack.event, e.id.to_hex());
    Some(ack.status)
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
    let dev = Keys::generate();
    let body = settings(&ch, 1);
    let event = request(&a, &dev, &k, &body, None);
    for value in [
        hash("token"),
        ch.clone(),
        k.public_key().to_hex(),
        hash("1"),
    ] {
        assert!(!event.as_json().contains(&value));
    }
    assert!(open::<Request>(&other, &event, REQUEST).is_none());
    let mut bad = event.clone();
    bad.content.push('x');
    assert!(a.control(&bad).is_none());
    let expired = EventBuilder::new(Kind::Custom(REQUEST), event.content.clone())
        .tags(event.tags.clone())
        .custom_created_at(Timestamp::from(now() - 90))
        .finalize(&dev)
        .unwrap();
    assert!(a.control(&expired).is_none());
    let mut injected = open::<Request>(&a.keys, &event, REQUEST).unwrap();
    injected.body = settings(&ch, 2);
    assert!(a
        .control(&seal(&dev, a.keys.public_key(), REQUEST, &injected).unwrap())
        .is_none());
    assert_eq!(check(&a, &dev, &event).unwrap(), "pending");
    let code = rx.try_recv().unwrap().verification.unwrap().1;
    assert_eq!(
        check(&a, &dev, &request(&a, &dev, &k, &body, Some(hash("wrong")))).unwrap(),
        "pending"
    );
    assert_eq!(a.receive(message(&other, &ch, "unverified")).unwrap(), 0);
    let answer = request(&a, &dev, &k, &body, Some(code.clone()));
    assert!(!answer.as_json().contains(&code));
    assert_eq!(check(&a, &dev, &answer).unwrap(), "ok");
    assert_eq!(check(&a, &dev, &event).unwrap(), "ok");
    assert!(rx.try_recv().is_err());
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
    let updated=json!({"seq":2,"nonce":hash("2"),"settings":{"token":hash("rotated"),"channels":[],"language":"en"}}).to_string();
    assert_eq!(
        check(&a, &dev, &request(&a, &dev, &other, &updated, None)).unwrap(),
        "pending"
    );
    let code = rx.try_recv().unwrap().verification.unwrap().1;
    assert_eq!(
        check(&a, &dev, &request(&a, &dev, &other, &updated, Some(code))).unwrap(),
        "ok"
    );
    assert!(a.control(&answer).is_none());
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
    assert_eq!(reqs.len(), 52);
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
async fn local_three_relays_ephemeral_and_apns() {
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
    let k = Keys::generate();
    let dev = Keys::generate();
    let sender = Keys::generate();
    let ch = hash("channel");
    let body = settings(&ch, 1);
    let exchange = |i: usize, e: Event, body: String| {
        let service = app.keys.public_key();
        let dev = dev.clone();
        let url = relays[i].1.clone();
        async move {
            let revision = digest(service, dev.public_key(), &body);
            let (ws, _) = connect_async(url).await.unwrap();
            timeout(
                Duration::from_secs(3),
                transport::exchange(ws, &e, &dev, service, &revision),
            )
            .await
            .unwrap()
            .unwrap()
        }
    };
    sleep(Duration::from_millis(500)).await;
    let injected=json!({"seq":1,"nonce":hash("1"),"relays":[format!("ws://{}/",outside.local_addr().unwrap())]}).to_string();
    assert!(app
        .control(&request(&app, &dev, &k, &injected, None))
        .is_none());
    let start = request(&app, &dev, &k, &body, None);
    let (a, b, c) = tokio::join!(
        exchange(0, start.clone(), body.clone()),
        exchange(1, start.clone(), body.clone()),
        exchange(2, start.clone(), body.clone())
    );
    assert_eq!([a, b, c], ["pending", "pending", "pending"]);
    let payload = timeout(Duration::from_secs(2), received.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(payload["pushNonce"], hash("1"));
    let answer = request(
        &app,
        &dev,
        &k,
        &body,
        Some(payload["challenge"].as_str().unwrap().into()),
    );
    // Drop the first ACK entirely; a new envelope with the same body must succeed.
    publish(&relays[0].1, &answer).await;
    sleep(Duration::from_millis(550)).await;
    assert_eq!(
        exchange(1, request(&app, &dev, &k, &body, None), body.clone()).await,
        "ok"
    );
    let session = hash("rich");
    let update = json!({"nonce":hash("2"),"seq":2,"settings":{"session":session,"language":"ja","token":hash("token"),"channels":[ch]}}).to_string();
    assert_eq!(
        exchange(2, request(&app, &dev, &k, &update, None), update).await,
        "ok"
    );
    sleep(Duration::from_millis(550)).await;
    let event = EventBuilder::new(Kind::ChannelMessage, "チャットの本文")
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
    assert_eq!(payload["aps"]["badge"], 1);
    assert_eq!(payload["aps"]["alert"], "チャットの本文");
    assert_eq!(payload["channel"], ch);
    assert_eq!(payload["event"], event.id.to_hex());
    for (index, (_, url)) in relays.iter().enumerate() {
        let e = message(&sender, &ch, &format!("only {index}"));
        publish(url, &e).await;
        let p = timeout(Duration::from_secs(3), received.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(p["event"], e.id.to_hex());
        assert_eq!(p["aps"]["badge"], index + 2);
    }
    assert!(timeout(Duration::from_millis(250), outside.accept())
        .await
        .is_err());
    let cutoff = millis();
    let receipt =
        json!({"nonce":hash("seen"),"seq":cutoff,"read":{"session":session,"through_ms":cutoff}})
            .to_string();
    let seen = seal(
        &dev,
        app.keys.public_key(),
        REQUEST,
        &Request {
            body: receipt.clone(),
            proof: None,
            challenge: None,
        },
    )
    .unwrap();
    assert_eq!(exchange(0, seen.clone(), receipt.clone()).await, "ok");
    sleep(Duration::from_millis(5)).await;
    let original = hash("original");
    for (i, (kind, body, alert)) in [
        (1, "返信本文", "返信本文"),
        (7, "🥳", "🥳"),
        (7, ":cat:", ":cat:"),
        (6, "embedded", "リポストされました"),
        (16, "", "リポストされました"),
    ]
    .into_iter()
    .enumerate()
    {
        let e = EventBuilder::new(Kind::from(kind), body)
            .tag(Tag::parse(["e", &original]).unwrap())
            .tag(Tag::parse(["p", &k.public_key().to_hex()]).unwrap())
            .finalize(&sender)
            .unwrap();
        for (_, url) in &relays {
            publish(url, &e).await;
        }
        let payload = timeout(Duration::from_secs(3), received.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            payload["event"],
            if kind == 1 {
                e.id.to_hex()
            } else {
                original.clone()
            }
        );
        if kind == 7 {
            use nostr::prelude::ToBech32;
            let short = sender.public_key().to_bech32().unwrap();
            assert_eq!(payload["aps"]["alert"]["title"], &short[..16]);
            assert_eq!(payload["aps"]["alert"]["body"], alert);
        } else {
            assert_eq!(payload["aps"]["alert"], alert);
        }
        assert_eq!(payload["aps"]["badge"], i + 1);
        assert_eq!(payload["revision"], session);
        assert_eq!(exchange(1, seen.clone(), receipt.clone()).await, "ok");
    }
    // A watched author need not mention the recipient or be followed.
    let watched = Keys::generate();
    let author = watched.public_key().to_hex();
    let watch = |seq, flags| {
        json!({"seq":seq,"nonce":hash("watch"),"settings":{"token":hash("token"),"channels":[ch],"language":"ja","session":session,"keywords":{"HELLO":false},"authors":{(author.clone()):flags}}}).to_string()
    };
    let edit = watch(3, 0);
    let encrypted = request(&app, &dev, &k, &edit, None);
    assert!(!encrypted.as_json().contains(&author));
    assert_eq!(exchange(0, encrypted, edit).await, "ok");
    sleep(Duration::from_millis(650)).await;
    let profile = EventBuilder::new(Kind::Metadata, r#"{"display_name":"Cat"}"#)
        .finalize(&watched)
        .unwrap();
    publish(&relays[0].1, &profile).await;
    sleep(Duration::from_millis(150)).await;
    let post = EventBuilder::new(Kind::TextNote, "hello")
        .finalize(&watched)
        .unwrap();
    let quote = EventBuilder::new(Kind::TextNote, "quote")
        .tag(Tag::parse(["q", &original]).unwrap())
        .tag(Tag::parse(["p", &k.public_key().to_hex()]).unwrap())
        .finalize(&watched)
        .unwrap();
    let reply = |s| {
        EventBuilder::new(Kind::TextNote, s)
            .tag(Tag::parse(["e", &original, "", "reply"]).unwrap())
            .finalize(&watched)
            .unwrap()
    };
    let other_room = hash("other channel");
    for e in [reply("skip"), message(&watched, &other_room, "skip")] {
        publish(&relays[0].1, &e).await;
    }
    for (e, n) in [(&post, 6), (&quote, 7)] {
        for (_, url) in &relays {
            publish(url, e).await;
        }
        let p = timeout(Duration::from_secs(3), received.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(p["aps"]["alert"], format!("Cat: {}", e.content));
        assert_eq!(p["aps"]["badge"], n);
        assert_eq!(p["event"], e.id.to_hex());
    }
    let query=json!({"nonce":hash("fetch"),"seq":1,"inbox":{"session":session,"owner":k.public_key().to_hex(),"revision":digest(app.keys.public_key(),dev.public_key(),&watch(3,0))}}).to_string();
    assert_eq!(
        exchange(0, request(&app, &dev, &k, &query, None), query).await,
        format!("inbox:{}", post.id.to_hex())
    );
    for (seq, flags, event, skip) in [
        (
            4,
            1,
            reply("answer"),
            message(&watched, &other_room, "no chat"),
        ),
        (
            5,
            2,
            message(&watched, &other_room, "chat"),
            reply("no reply"),
        ),
    ] {
        let edit = watch(seq, flags);
        assert_eq!(
            exchange(0, request(&app, &dev, &k, &edit, None), edit).await,
            "ok"
        );
        sleep(Duration::from_millis(650)).await;
        publish(&relays[0].1, &skip).await;
        publish(&relays[1].1, &event).await;
        let p = timeout(Duration::from_secs(3), received.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(p["aps"]["alert"], format!("Cat: {}", event.content));
        assert_eq!(p["event"], event.id.to_hex());
        assert_eq!(p["aps"]["badge"], seq + 4);
    }
    // A normal mention: resolve the actual actor on the existing sockets, not
    // the author of the recipient's original post. No image host is contacted.
    let mut change: Value = serde_json::from_str(&watch(6, 0)).unwrap();
    change["settings"]["images"] = json!(true);
    let edit = change.to_string();
    assert_eq!(
        exchange(0, request(&app, &dev, &k, &edit, None), edit).await,
        "ok"
    );
    sleep(Duration::from_millis(650)).await;
    let actor = Keys::generate();
    let profile = EventBuilder::new(
        Kind::Metadata,
        r#"{"display_name":"Friend","picture":"https://example.invalid/friend.png"}"#,
    )
    .finalize(&actor)
    .unwrap();
    publish(&relays[0].1, &profile).await;
    let image = EventBuilder::new(
        Kind::TextNote,
        "https://example.invalid/first.jpg https://example.invalid/last.png",
    )
    .tag(Tag::public_key(k.public_key()))
    .finalize(&actor)
    .unwrap();
    publish(&relays[0].1, &image).await;
    let p = timeout(Duration::from_secs(3), received.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(p["aps"]["mutable-content"], 1);
    assert_eq!(p["aps"]["alert"]["body"], "画像");
    assert_eq!(p["event"], image.id.to_hex());
    assert_eq!(p["media"]["avatar"], "https://example.invalid/friend.png");
    assert_eq!(p["media"]["image"], "https://example.invalid/first.jpg");
    assert!(p.to_string().len() <= 4096);
    let warning = EventBuilder::new(Kind::TextNote, "https://example.invalid/warning.png")
        .tag(Tag::public_key(k.public_key()))
        .tag(Tag::parse(["content-warning", "sensitive"]).unwrap())
        .finalize(&actor)
        .unwrap();
    publish(&relays[1].1, &warning).await;
    let p = timeout(Duration::from_secs(3), received.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(p.get("media").is_none());
    assert_eq!(p["aps"]["alert"], "新着があります");
    assert!(!p.to_string().contains("warning.png"));
    // p-only delivery: no watched author, keyword or channel. Same public
    // reply text for kind 1 and 42, even when an attachment cannot be fetched.
    for (seq, lang, images) in [(7, "ja", false), (8, "en", true)] {
        let edit=json!({"nonce":hash(seq.to_string()),"seq":seq,"settings":{"token":hash("token"),"channels":[],"language":lang,"session":session,"images":images}}).to_string();
        assert_eq!(
            exchange(1, request(&app, &dev, &k, &edit, None), edit).await,
            "ok"
        );
        sleep(Duration::from_millis(650)).await;
        for (kind, body, expected) in [
            (
                1,
                "返信本文 https://example.invalid/missing.jpg",
                "返信本文",
            ),
            (
                42,
                "返信本文 https://example.invalid/missing.jpg",
                "返信本文",
            ),
            (
                42,
                "https://example.invalid/only.jpg",
                if lang == "ja" { "画像" } else { "Image" },
            ),
            (7, "🥳", "🥳"),
            (
                6,
                "embedded",
                if lang == "ja" {
                    "リポストされました"
                } else {
                    "Your post was reposted"
                },
            ),
        ] {
            let e = EventBuilder::new(Kind::from(kind), body)
                .tag(Tag::public_key(k.public_key()))
                .tag(Tag::parse(["e", &hash(seq.to_string()), "", "root"]).unwrap())
                .finalize(&actor)
                .unwrap();
            publish(&relays[0].1, &e).await;
            let p = timeout(Duration::from_secs(3), received.recv())
                .await
                .unwrap()
                .unwrap();
            let alert = &p["aps"]["alert"];
            assert_eq!(alert.get("body").unwrap_or(alert), expected);
            if kind == 7 {
                assert_eq!(alert["title"], "Friend");
                if images {
                    assert_eq!(p["media"]["name"], alert["title"]);
                }
            }
            if !images {
                assert!(p.get("media").is_none());
            }
        }
    }
    // Image opt-out must not disable on-demand metadata for a new reactor.
    let plain=json!({"nonce":hash("9"),"seq":9,"settings":{"token":hash("token"),"channels":[],"language":"ja","session":session,"images":false}}).to_string();
    assert_eq!(
        exchange(0, request(&app, &dev, &k, &plain, None), plain).await,
        "ok"
    );
    sleep(Duration::from_millis(650)).await;
    let new_actor = Keys::generate();
    let metadata = EventBuilder::new(
        Kind::Metadata,
        r#"{"display_name":"新しい人","name":"alias"}"#,
    )
    .finalize(&new_actor)
    .unwrap();
    publish(&relays[0].1, &metadata).await;
    let reaction = EventBuilder::new(Kind::Reaction, "+")
        .tag(Tag::public_key(k.public_key()))
        .tag(Tag::parse(["e", &original]).unwrap())
        .finalize(&new_actor)
        .unwrap();
    publish(&relays[1].1, &reaction).await;
    let p = timeout(Duration::from_secs(3), received.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(p["aps"]["alert"], json!({"title":"新しい人","body":"👍"}));
    assert!(p.get("media").is_none());
    assert_eq!(p["event"], original);
    let revoke = json!({"nonce":hash("10"),"seq":10}).to_string();
    let cancel = seal(
        &dev,
        app.keys.public_key(),
        REQUEST,
        &Request {
            body: revoke.clone(),
            proof: None,
            challenge: None,
        },
    )
    .unwrap();
    assert_eq!(exchange(0, cancel.clone(), revoke).await, "ok");
    assert_eq!(check(&app, &dev, &cancel).unwrap(), "ok");
    assert!(app.control(&answer).is_none());
    assert!(app.control(&seen).is_none());
    assert!(app.control(&start).is_none());
    assert_eq!(app.subscriptions().unwrap().len(), 1);
    sleep(Duration::from_millis(500)).await;
    publish(&relays[0].1, &message(&sender, &ch, "revoked")).await;
    assert!(timeout(Duration::from_millis(650), received.recv())
        .await
        .is_err());
}

#[test]
fn content_warning_hides_the_text_in_the_alert() {
    let k = Keys::generate();
    for (kind, tags) in [
        (
            Kind::TextNote,
            vec![Tag::parse(["content-warning", "spoiler"]).unwrap()],
        ),
        (
            Kind::ChannelMessage,
            vec![Tag::parse(["content-warning"]).unwrap()],
        ),
    ] {
        let e = EventBuilder::new(kind, "secret plot")
            .tags(tags)
            .finalize(&k)
            .unwrap();
        let p = delivery::Preview::new(&e, false).author("Cat".into());
        assert_eq!(p.alert(true), "Cat: 注意書きのある投稿");
        assert_eq!(p.alert(false), "Cat: Post with a content warning");
    }
    let plain = EventBuilder::new(Kind::TextNote, "hello")
        .finalize(&k)
        .unwrap();
    assert_eq!(delivery::Preview::new(&plain, false).alert(true), "hello");
}

#[test]
fn expired_challenge_and_same_sequence_conflict() {
    let (a, mut rx) = app(4);
    let k = Keys::generate();
    let dev = Keys::generate();
    let body = settings(&hash("one"), 1);
    let pending = request(&a, &dev, &k, &body, None);
    assert_eq!(check(&a, &dev, &pending).unwrap(), "pending");
    let code = rx.try_recv().unwrap().verification.unwrap().1;
    let conflict = request(&a, &dev, &k, &settings(&hash("two"), 1), None);
    assert!(a.control(&conflict).is_none());
    a.db.lock()
        .unwrap()
        .execute("UPDATE cursor SET expires=0", [])
        .unwrap();
    assert!(a
        .control(&request(&a, &dev, &k, &body, Some(code)))
        .is_none());
    assert_eq!(a.subscriptions().unwrap().len(), 1);
}

#[tokio::test]
async fn client_does_not_trust_relay_ok_or_unmatched_ack() {
    use tokio_tungstenite::accept_async;
    let (a, _) = app(4);
    let k = Keys::generate();
    let dev = Keys::generate();
    let body = settings(&hash("one"), 1);
    let req = request(&a, &dev, &k, &body, None);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/", listener.local_addr().unwrap());
    let pubkey = a.keys.public_key();
    let device = dev.public_key();
    let rev = digest(pubkey, device, &body);
    let revision = rev.clone();
    let server = tokio::spawn(async move {
        let mut ws = accept_async(listener.accept().await.unwrap().0)
            .await
            .unwrap();
        let frame = ws.next().await.unwrap().unwrap();
        let sub: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
        assert_eq!(sub[0], "REQ");
        assert_eq!(sub[2]["#p"][0], device.to_hex());
        assert_eq!(sub[2]["authors"][0], pubkey.to_hex());
        ws.send(Message::Text(json!(["EOSE", "ack"]).to_string().into()))
            .await
            .unwrap();
        let sent = ws.next().await.unwrap().unwrap();
        let envelope: Value = serde_json::from_str(sent.to_text().unwrap()).unwrap();
        let event = envelope[1]["id"].as_str().unwrap().to_string();
        ws.send(Message::Text(
            json!(["OK", event, true, ""]).to_string().into(),
        ))
        .await
        .unwrap();
        let other = Keys::generate();
        let mut ack = Ack {
            ids: None,
            event,
            revision,
            status: "ok".into(),
        };
        for i in 0..3 {
            if i == 1 {
                ack.revision = hash("wrong");
            }
            if i == 2 {
                ack.revision = rev.clone();
                ack.event = hash("wrong");
            }
            let reply = seal(
                if i == 0 { &other } else { &a.keys },
                device,
                RESPONSE,
                &ack,
            )
            .unwrap();
            ws.send(Message::Text(
                format!(r#"["EVENT","ack",{}]"#, reply.as_json()).into(),
            ))
            .await
            .unwrap();
        }
        ws.close(None).await.unwrap();
    });
    let (ws, _) = connect_async(url).await.unwrap();
    let expected = digest(pubkey, device, &body);
    assert!(timeout(
        Duration::from_secs(3),
        transport::exchange(ws, &req, &dev, pubkey, &expected)
    )
    .await
    .unwrap()
    .is_none());
    server.await.unwrap();
}

#[test]
fn private_groups_legacy_and_badge_lifetime() {
    let (app, mut rx) = app(16);
    let sender = Keys::generate();
    let user = Keys::generate();
    let dev = Keys::generate();
    let session = hash("session");
    let ch = hash("room");
    let start = settings(&ch, 1);
    let _ = app.control(&request(&app, &dev, &user, &start, None));
    let answer = rx.try_recv().unwrap().verification.unwrap().1;
    assert_eq!(
        check(
            &app,
            &dev,
            &request(&app, &dev, &user, &start, Some(answer))
        )
        .unwrap(),
        "ok"
    );
    let owner = user.public_key().to_hex();
    let reaction = |text: &str| {
        EventBuilder::new(Kind::Reaction, text)
            .tag(Tag::parse(["e", &ch]).unwrap())
            .tag(Tag::parse(["p", &owner]).unwrap())
            .finalize(&sender)
            .unwrap()
    };
    assert_eq!(app.receive(reaction("old")).unwrap(), 0);
    let edit = |seq| {
        json!({"nonce":hash("edit"),"seq":seq,"settings":{"token":hash("token"),"session":session,"channels":[],"language":"en"}}).to_string()
    };
    assert_eq!(
        check(&app, &dev, &request(&app, &dev, &user, &edit(2), None)).unwrap(),
        "ok"
    );
    for kind in [1, 7, 42, 6, 16, 9, 11, 14, 4, 1059] {
        let mut builder = EventBuilder::new(Kind::from(kind), "not for APNs")
            .tag(Tag::parse(["e", &ch, "", "root"]).unwrap())
            .tag(Tag::parse(["p", &owner]).unwrap());
        if matches!(kind, 1 | 6 | 7 | 16 | 42) {
            builder = builder.tag(Tag::parse(["h", "group"]).unwrap());
        }
        assert_eq!(app.receive(builder.finalize(&sender).unwrap()).unwrap(), 0);
    }
    let ancestor = EventBuilder::new(Kind::Reaction, "+")
        .tag(Tag::parse(["p", &owner]).unwrap())
        .tag(Tag::parse(["p", &hash("actual")]).unwrap())
        .tag(Tag::parse(["e", &ch]).unwrap())
        .finalize(&sender)
        .unwrap();
    assert_eq!(app.receive(ancestor).unwrap(), 0);
    assert_eq!(app.receive(reaction("+")).unwrap(), 1);
    assert_eq!(
        check(&app, &dev, &request(&app, &dev, &user, &edit(3), None)).unwrap(),
        "ok"
    );
    let wrong=json!({"nonce":hash("receipt"),"seq":4,"read":{"session":hash("wrong"),"through_ms":millis()}}).to_string();
    assert!(app
        .control(&request(&app, &dev, &user, &wrong, None))
        .is_none());
    let db = app.db.lock().unwrap();
    assert_eq!(
        db.query_row("SELECT total FROM badge", [], |r| r.get::<_, i32>(0))
            .unwrap(),
        1
    );
    db.execute("DELETE FROM device", []).unwrap();
    assert_eq!(
        db.query_row("SELECT count(*) FROM unread", [], |r| r.get::<_, i32>(0))
            .unwrap(),
        0
    );
}
#[test]
fn encrypted_keywords_contacts_and_inbox() {
    let (app, mut rx) = app(32);
    let user = Keys::generate();
    let dev = Keys::generate();
    let author = Keys::generate();
    let stranger = Keys::generate();
    let s = hash("session");
    let register = |seq: u64, words: Value| {
        json!({"seq":seq,"nonce":hash(seq.to_string()),"settings":{"token":hash("tok"),"session":s,"language":"ja","channels":[],"keywords":words}}).to_string()
    };
    let body = register(1, json!({"privateword":true,"openword":false}));
    let req = request(&app, &dev, &user, &body, None);
    assert!(!req.as_json().contains("privateword"));
    assert_eq!(check(&app, &dev, &req).unwrap(), "pending");
    let code = rx.try_recv().unwrap().verification.unwrap().1;
    assert_eq!(
        check(&app, &dev, &request(&app, &dev, &user, &body, Some(code))).unwrap(),
        "ok"
    );
    assert!(!app.subscriptions().unwrap().join("").contains("openword"));
    let post = |k: &Keys, t: &str| EventBuilder::new(Kind::TextNote, t).finalize(k).unwrap();
    assert_eq!(
        app.receive(post(&author, "privateword unknown")).unwrap(),
        0
    );
    let list = EventBuilder::new(Kind::ContactList, "")
        .tag(Tag::public_key(author.public_key()))
        .finalize(&user)
        .unwrap();
    app.receive(list).unwrap();
    assert_eq!(app.receive(post(&author, "privateWORD")).unwrap(), 1);
    assert_eq!(app.receive(post(&stranger, "privateword")).unwrap(), 0);
    assert_eq!(app.receive(post(&stranger, "openWORD")).unwrap(), 1);
    let both = EventBuilder::new(Kind::TextNote, "privateword openword")
        .tag(Tag::public_key(user.public_key()))
        .finalize(&author)
        .unwrap();
    assert_eq!(app.receive(both.clone()).unwrap(), 1);
    assert_eq!(app.receive(both).unwrap(), 0);
    let inbox = |data: &str| {
        let query=json!({"nonce":hash("inbox"),"seq":1,"inbox":{"owner":user.public_key().to_hex(),"session":s,"revision":digest(app.keys.public_key(),dev.public_key(),data)}}).to_string();
        let reply = app.control(&request(&app, &dev, &user, &query, None))?;
        open::<Ack>(&dev, &reply, RESPONSE)?.ids
    };
    assert_eq!(inbox(&body).unwrap().len(), 3);
    assert!(app
        .control(&request(
            &app,
            &dev,
            &user,
            &register(2, json!({"a":false,"b":false,"c":false,"d":false})),
            None
        ))
        .is_none());
    let edit = register(3, json!({}));
    assert_eq!(
        check(&app, &dev, &request(&app, &dev, &user, &edit, None)).unwrap(),
        "ok"
    );
    assert!(inbox(&body).is_none());
    assert!(inbox(&edit).unwrap().is_empty());
}
#[test]
fn muted_prefixes_stop_replies_reactions_keywords_and_inbox() {
    let (app, mut rx) = app(32);
    let user = Keys::generate();
    let dev = Keys::generate();
    let muted = Keys::generate();
    let other = Keys::generate();
    let owner = user.public_key().to_hex();
    let s = hash("session");
    let prefix = muted.public_key().to_hex()[..MUTED_PREFIX_LEN].to_owned();
    let register = |seq: u64, prefixes: Value| {
        json!({"seq":seq,"nonce":hash(seq.to_string()),"settings":{"token":hash("tok"),"session":s,"language":"ja","channels":[],"keywords":{"word":false},"muted_prefixes":prefixes}}).to_string()
    };
    let body = register(1, json!([prefix]));
    let req = request(&app, &dev, &user, &body, None);
    assert!(!req.as_json().contains(&prefix));
    assert_eq!(check(&app, &dev, &req).unwrap(), "pending");
    let code = rx.try_recv().unwrap().verification.unwrap().1;
    assert_eq!(
        check(&app, &dev, &request(&app, &dev, &user, &body, Some(code))).unwrap(),
        "ok"
    );
    let counter = std::cell::Cell::new(0u32);
    let next = || {
        counter.set(counter.get() + 1);
        counter.get().to_string()
    };
    let reply = |k: &Keys| {
        EventBuilder::new(Kind::TextNote, hash(next()))
            .tag(Tag::parse(["e", &hash("root")]).unwrap())
            .tag(Tag::parse(["p", &owner]).unwrap())
            .finalize(k)
            .unwrap()
    };
    let reaction = |k: &Keys| {
        EventBuilder::new(Kind::Reaction, hash(next()))
            .tag(Tag::parse(["e", &hash("root")]).unwrap())
            .tag(Tag::parse(["p", &owner]).unwrap())
            .finalize(k)
            .unwrap()
    };
    let keyword = |k: &Keys| {
        EventBuilder::new(Kind::TextNote, format!("word {}", next()))
            .finalize(k)
            .unwrap()
    };
    for k in [&muted, &other] {
        let expected = usize::from(k.public_key() == other.public_key());
        assert_eq!(app.receive(reply(k)).unwrap(), expected);
        assert_eq!(app.receive(reaction(k)).unwrap(), expected);
        assert_eq!(app.receive(keyword(k)).unwrap(), expected);
    }
    let inbox: i64 = app
        .db
        .lock()
        .unwrap()
        .query_row("SELECT count(*) FROM inbox", [], |r| r.get(0))
        .unwrap();
    assert_eq!(inbox, 1);
    for bad in [
        json!(["ABCDEF0123456789"]),
        json!([muted.public_key().to_hex()]),
        json!(vec![prefix.clone(); MUTED_MAX + 1]),
    ] {
        assert!(app
            .control(&request(&app, &dev, &user, &register(2, bad), None))
            .is_none());
    }
    // Legacy apps omit the field: the registration clears the list.
    let legacy = json!({"seq":3,"nonce":hash("3"),"settings":{"token":hash("tok"),"session":s,"language":"ja","channels":[]}}).to_string();
    assert_eq!(
        check(&app, &dev, &request(&app, &dev, &user, &legacy, None)).unwrap(),
        "ok"
    );
    assert_eq!(app.receive(reply(&muted)).unwrap(), 1);
    assert_eq!(
        check(
            &app,
            &dev,
            &request(&app, &dev, &user, &register(4, json!([prefix])), None)
        )
        .unwrap(),
        "ok"
    );
    assert_eq!(app.receive(reply(&muted)).unwrap(), 0);
    assert_eq!(
        check(
            &app,
            &dev,
            &request(&app, &dev, &user, &register(5, json!([])), None)
        )
        .unwrap(),
        "ok"
    );
    assert_eq!(app.receive(reply(&muted)).unwrap(), 1);
}
#[test]
fn muted_table_is_added_to_an_existing_database() {
    let path = std::env::temp_dir().join(format!(
        "nosnya-push-muted-{}.sqlite",
        hash(now().to_string())
    ));
    let db = Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE device(key TEXT PRIMARY KEY,token TEXT UNIQUE NOT NULL,owner TEXT NOT NULL,lang TEXT NOT NULL,since INTEGER NOT NULL,revision TEXT NOT NULL);
 INSERT INTO device VALUES('k','t','o','ja',0,'r');").unwrap();
    drop(db);
    let (queue, _rx) = mpsc::channel(1);
    let app = App::new(Connection::open(&path).unwrap(), Keys::generate(), queue).unwrap();
    let db = app.db.lock().unwrap();
    assert_eq!(
        db.query_row("SELECT count(*) FROM device", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM muted", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM muted_word", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM clock_alert", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    drop(db);
    let _ = std::fs::remove_file(path);
}
