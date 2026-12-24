//! Fake time servers on loopback. Offsets come from a pretended device clock
//! and passed-in instants, never from waiting.
use super::*;
use alarm::Alarm;
use clock::{agreed, measure, ntp, parse, Clock};
use nostr::prelude::{EventBuilder, FinalizeEvent, Kind, Tag, Timestamp};
use serde_json::{json, Value};
use std::{sync::atomic::Ordering, time::Duration};
use tokio::{net::UdpSocket, time::Instant};

const LONG: Duration = Duration::from_secs(60);

fn app_with(db: Connection) -> (App, mpsc::Receiver<delivery::Job>) {
    let (queue, rx) = mpsc::channel(16);
    (App::new(db, Keys::generate(), queue).unwrap(), rx)
}
fn app() -> (App, mpsc::Receiver<delivery::Job>) {
    app_with(Connection::open_in_memory().unwrap())
}
fn device(app: &App, key: &str, owner: &str, lang: &str) {
    let db = app.db.lock().unwrap();
    db.execute(
        "INSERT INTO device VALUES(?1,?1,?2,?3,0,'r')",
        [key, owner, lang],
    )
    .unwrap();
    db.execute("INSERT INTO topic VALUES(?,?)", [&format!("p{owner}"), key])
        .unwrap();
    db.execute(
        "INSERT INTO badge(key,session,total) VALUES(?,'s',3)",
        [key],
    )
    .unwrap();
}
fn true_ms() -> i64 {
    Clock::default().millis() as i64
}
fn reply(request: &[u8], time: i64) -> [u8; 48] {
    let mut r = [0; 48];
    r[0] = 0x24;
    r[1] = 2;
    r[24..32].copy_from_slice(&request[40..48]);
    r[32..40].copy_from_slice(&ntp(time).to_be_bytes());
    r[40..].copy_from_slice(&ntp(time).to_be_bytes());
    r
}
/// Answers with true time plus `error`; None stays silent. With `junk`, invalid
/// replies and one from another port come first.
async fn server(error: Option<i64>, junk: bool) -> String {
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let address = socket.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        let stranger = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let mut request = [0; 64];
        while let Ok((n, from)) = socket.recv_from(&mut request).await {
            assert_eq!(n, 48);
            assert_eq!(request[0], 0x23);
            let Some(error) = error else { continue };
            if junk {
                let wrong = reply(&request, true_ms() + 9_000_000);
                stranger.send_to(&wrong, from).await.unwrap();
                for (at, value) in [(0, 0x23), (1, 0), (24, !wrong[24])] {
                    let mut bad = wrong;
                    bad[at] = value;
                    socket.send_to(&bad, from).await.unwrap();
                }
                socket.send_to(&wrong[..47], from).await.unwrap();
            }
            socket
                .send_to(&reply(&request, true_ms() + error), from)
                .await
                .unwrap();
        }
    });
    address
}
fn near(found: Option<i64>, expected: i64) {
    let found = found.expect("no agreed offset");
    assert!(found.abs_diff(expected) < 400, "{found} vs {expected}");
}

#[test]
fn replies_are_validated() {
    let mut request = [0; 48];
    request[40..].copy_from_slice(b"originTS");
    let nonce = *b"originTS";
    let sent = 1_790_000_000_000;
    // 100 ms there and back: the server's time belongs to the middle.
    let good = reply(&request, sent + 25_050);
    assert_eq!(parse(&good, nonce, sent, sent + 100), Some(25_000));
    let ahead = reply(&request, sent - 299_950);
    assert_eq!(parse(&ahead, nonce, sent, sent + 100), Some(-300_000));
    // The 32-bit seconds wrap in February 2036.
    let era = 2_085_978_495_900;
    let wrapped = reply(&request, era + 25_050);
    near(parse(&wrapped, nonce, era, era + 100), 25_000);
    for (at, value) in [
        (0, 0x23), // client mode
        (0, 0x25), // broadcast mode
        (0, 0xe4), // server not synchronized
        (0, 0x0c), // version 1
        (1, 0),    // kiss of death
        (1, 16),   // unsynchronized stratum
        (31, 0),   // someone else's request
    ] {
        let mut bad = good;
        bad[at] = value;
        assert_eq!(parse(&bad, nonce, sent, sent + 100), None, "{at} {value}");
    }
    for zero in [32, 40] {
        let mut bad = good;
        bad[zero..zero + 8].fill(0);
        assert_eq!(parse(&bad, nonce, sent, sent + 100), None);
    }
    for length in [0, 1, 47] {
        assert_eq!(parse(&good[..length], nonce, sent, sent + 100), None);
    }
}

#[test]
fn only_close_answers_are_adopted() {
    assert_eq!(agreed(&mut []), None);
    assert_eq!(agreed(&mut [25_000]), None);
    assert_eq!(agreed(&mut [25_000, 0]), None);
    assert_eq!(agreed(&mut [25_000, 90_000, 25_200]), Some(25_100));
    assert_eq!(agreed(&mut [-300_000, 0, -300_010]), Some(-300_005));
}

#[tokio::test]
async fn offsets_are_measured_from_agreeing_servers() {
    for skew in [-300_000, -25_000, 0, 25_000, 300_000] {
        let clock = Clock::default();
        clock.skew.store(skew, Ordering::Relaxed);
        // One liar with junk, one silent: the two good ones decide without a timeout.
        let servers = [
            server(Some(3_600_000), false).await,
            server(None, false).await,
            server(Some(0), true).await,
            server(Some(20), false).await,
        ];
        let offset = measure(&clock, &servers, LONG).await;
        near(offset, -skew);
        clock.correct(offset.unwrap());
        assert!((clock.millis() as i64).abs_diff(true_ms()) < 400);
    }
    let clock = Clock::default();
    let split = [
        server(Some(0), false).await,
        server(Some(10_000), false).await,
    ];
    assert_eq!(measure(&clock, &split, LONG).await, None);
    let lonely = [server(Some(0), false).await, server(None, false).await];
    let short = Duration::from_millis(50);
    assert_eq!(measure(&clock, &lonely, short).await, None);
    let silent = [server(None, false).await, server(None, false).await];
    assert_eq!(measure(&clock, &silent, short).await, None);
}

#[tokio::test]
async fn posts_and_registrations_arrive_with_a_wrong_device_clock() {
    let owner = hash("owner");
    let servers = [server(Some(0), false).await, server(Some(5), false).await];
    for (skew, corrected) in [
        (-25_000, false),
        (25_000, false),
        (-25_000, true),
        (25_000, true),
        (-300_000, true),
        (300_000, true),
    ] {
        let (app, mut rx) = app();
        device(&app, "k", &owner, "ja");
        app.clock.skew.store(skew, Ordering::Relaxed);
        if corrected {
            let offset = measure(&app.clock, &servers, LONG).await.unwrap();
            assert!(app.clock.correct(offset));
            assert!(!app.clock.correct(offset));
        }
        let post = EventBuilder::new(Kind::TextNote, "hi")
            .tag(Tag::parse(["p", &owner]).unwrap())
            .finalize(&Keys::generate())
            .unwrap();
        assert_eq!(app.receive(post).unwrap(), 1, "{skew} {corrected}");
        assert_eq!(rx.try_recv().unwrap().preview.alert(true), "hi");
        // An app with the right time can register.
        let (dev, user) = (Keys::generate(), Keys::generate());
        let service = app.keys.public_key();
        let body = json!({"seq":1,"nonce":hash("1"),"settings":{"token":hash("t"),"language":"ja","channels":[]}}).to_string();
        let proof = EventBuilder::new(
            Kind::Custom(REQUEST),
            digest(service, dev.public_key(), &body),
        )
        .finalize(&user)
        .unwrap();
        let request = Request {
            body,
            proof: Some(proof.as_json()),
            challenge: None,
        };
        let request = seal(&dev, service, REQUEST, &request).unwrap();
        let answer = app.control(&request).expect("registration refused");
        // The app itself checks this answer against its own, right clock.
        assert_eq!(
            open::<Ack>(&dev, &answer, RESPONSE).unwrap().status,
            "pending"
        );
    }
}

#[test]
fn a_future_post_alerts_once_for_as_long_as_it_is_accepted() {
    let (app, _rx) = app();
    let owner = hash("owner");
    device(&app, "k", &owner, "ja");
    let start = app.clock.now();
    let post = |ahead: u64| {
        EventBuilder::new(Kind::TextNote, ahead.to_string())
            .tag(Tag::parse(["p", &owner]).unwrap())
            .custom_created_at(Timestamp::from(start + ahead))
            .finalize(&Keys::generate())
            .unwrap()
    };
    assert_eq!(app.receive(post(180)).unwrap(), 0);
    let early = post(115);
    assert_eq!(app.receive(early.clone()).unwrap(), 1);
    for later in [0, 134, 136, 200, 233] {
        app.clock.correct(later * 1000);
        assert_eq!(app.receive(early.clone()).unwrap(), 0, "after {later}s");
    }
    // Long after, the memory is dropped and the post itself is too old.
    app.clock.correct(1_000_000);
    assert_eq!(app.receive(early).unwrap(), 0);
    let current = EventBuilder::new(Kind::TextNote, "later")
        .tag(Tag::parse(["p", &owner]).unwrap())
        .custom_created_at(Timestamp::from(app.clock.now()))
        .finalize(&Keys::generate())
        .unwrap();
    assert_eq!(app.receive(current).unwrap(), 1);
    let seen: i64 = app
        .db
        .lock()
        .unwrap()
        .query_row("SELECT count(*) FROM seen", [], |r| r.get(0))
        .unwrap();
    assert_eq!(seen, 1);
}

#[test]
fn the_operator_is_told_once_and_again_when_fixed() {
    let path = std::env::temp_dir().join(format!(
        "nosnya-push-clock-{}.sqlite",
        Keys::generate().public_key().to_hex()
    ));
    let admin = hash("admin");
    let (app, mut rx) = app_with(Connection::open(&path).unwrap());
    device(&app, "a", &admin, "ja");
    device(&app, "b", &admin, "en");
    device(&app, "c", &hash("someone"), "ja");
    let start = Instant::now();
    let mut alarm = Alarm::new(start);
    let texts = |rx: &mut mpsc::Receiver<delivery::Job>| {
        let mut all = vec![];
        while let Ok(job) = rx.try_recv() {
            assert_ne!(job.key, "c");
            all.push(job.preview.alert(job.key == "a"));
        }
        all.sort();
        all
    };
    let mut tell = |app: &App, offset| {
        alarm
            .measured(app, Some(&admin), offset, start)
            .unwrap()
            .is_some()
    };
    // Below the limit, and one bad measurement, say nothing.
    for offset in [0, 4_900, 25_000, 3_000, 25_000] {
        assert!(!tell(&app, offset));
    }
    assert!(tell(&app, 25_400));
    assert_eq!(
        texts(&mut rx),
        [
            "The notification server's clock is about 25 seconds behind",
            "通知サーバーの時計が約 25 秒遅れています"
        ]
    );
    // The same problem, also when it nearly recovers in between.
    for offset in [25_000, 26_000, 3_000, 26_000, 26_000] {
        assert!(!tell(&app, offset));
    }
    drop(app);
    let (app, mut again) = app_with(Connection::open(&path).unwrap());
    let mut restarted = Alarm::new(start);
    for _ in 0..3 {
        let line = restarted.measured(&app, Some(&admin), 26_000, start);
        assert!(line.unwrap().is_none());
    }
    assert!(texts(&mut again).is_empty());
    // A day later it is repeated once.
    app.clock.correct(86_400_000);
    assert!(tell(&app, 30_000));
    assert!(!tell(&app, 30_000));
    assert_eq!(texts(&mut again).len(), 2);
    assert!(tell(&app, 1_000));
    assert!(!tell(&app, 0));
    assert_eq!(
        texts(&mut again),
        [
            "The notification server's clock is correct again",
            "通知サーバーの時計のずれが直りました"
        ]
    );
    // The other direction is a new problem.
    assert!(!tell(&app, -300_000));
    assert!(tell(&app, -300_000));
    assert_eq!(
        texts(&mut again)[1],
        "通知サーバーの時計が約 300 秒進んでいます"
    );
    // Without an operator only the log line remains.
    let mut quiet = Alarm::new(start);
    assert!(quiet.measured(&app, None, 0, start).unwrap().is_some());
    assert!(quiet.measured(&app, None, 9_000, start).unwrap().is_none());
    let line = quiet.measured(&app, None, 9_000, start).unwrap().unwrap();
    assert_eq!(line, "clock offset +9.0s");
    assert!(texts(&mut again).is_empty());
    let badge: i64 = app
        .db
        .lock()
        .unwrap()
        .query_row("SELECT sum(total) FROM badge", [], |r| r.get(0))
        .unwrap();
    assert_eq!(badge, 9);
    let _ = std::fs::remove_file(path);
}

#[test]
fn an_hour_without_time_is_logged_once() {
    let (app, _rx) = app();
    let start = Instant::now();
    let minute = |m: u64| start + Duration::from_secs(60 * m);
    let mut alarm = Alarm::new(start);
    assert!(alarm.failed(minute(59)).is_none());
    assert!(alarm.failed(minute(60)).is_some());
    assert!(alarm.failed(minute(600)).is_none());
    alarm.measured(&app, None, 0, minute(610)).unwrap();
    assert!(alarm.failed(minute(620)).is_none());
    assert!(alarm.failed(minute(670)).is_some());
}

#[tokio::test]
async fn the_notice_has_no_badge_or_destination() {
    use axum::{extract::Path, http::HeaderMap, routing::post, Json, Router};
    let (app, rx) = app();
    let admin = hash("admin");
    device(&app, "a", &admin, "ja");
    let (tx, mut received) = mpsc::channel(4);
    let sink = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let apns = delivery::Destination::mock(format!("http://{}", sink.local_addr().unwrap()));
    let mock = Router::new().route(
        "/3/device/{token}",
        post(
            move |Path(token): Path<String>, headers: HeaderMap, Json(body): Json<Value>| async move {
                let expires = headers["apns-expiration"].to_str().unwrap().to_owned();
                tx.send((token, expires, body)).await.unwrap();
            },
        ),
    );
    tokio::spawn(async move { axum::serve(sink, mock).await.unwrap() });
    tokio::spawn(delivery::dispatch(app.clone(), rx, apns));
    let start = Instant::now();
    let mut alarm = Alarm::new(start);
    for _ in 0..2 {
        alarm.measured(&app, Some(&admin), 25_000, start).unwrap();
    }
    let (token, expires, body) = received.recv().await.unwrap();
    assert_eq!(token, "a");
    assert!(expires.parse::<u64>().unwrap() > app.clock.now());
    assert_eq!(
        body,
        json!({"aps":{"alert":"通知サーバーの時計が約 25 秒遅れています","sound":"default"}})
    );
}
