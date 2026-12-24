//! Fake time servers on loopback. Offsets come from a pretended device clock
//! and passed-in instants, never from waiting.
use super::*;
use clock::{agreed, measure, ntp, parse, Clock};
use nostr::prelude::{EventBuilder, FinalizeEvent, Kind, Tag, Timestamp};
use serde_json::json;
use std::{sync::atomic::Ordering, time::Duration};
use tokio::net::UdpSocket;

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
