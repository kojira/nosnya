//! Web Push against a mock push server on loopback. The phone's half of the key
//! agreement is done by `openssl`, independently of the code under test.
use super::*;
use axum::{body::Bytes, http::HeaderMap, response::IntoResponse, routing::post, Json, Router};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use nostr::prelude::{EventBuilder, FinalizeEvent, Kind, Tag};
use ring::{aead, hmac};
use serde_json::{json, Value};
use std::{
    io::Write,
    net::SocketAddr,
    process::{Command, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};
use tokio::{net::TcpListener, time::timeout};
use web_push::{encrypt, fit, public, retry_after, Lane, Outcome, Policy, Sender, BODY_MAX};

const LOCAL: Policy = Policy { local: true };
const STRICT: Policy = Policy { local: false };

fn b64(s: &str) -> Vec<u8> {
    URL_SAFE_NO_PAD.decode(s).unwrap()
}
fn openssl(args: &[&str], input: &[u8]) -> Vec<u8> {
    let mut child = Command::new("openssl")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("openssl on PATH");
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "openssl {args:?}");
    out.stdout
}
fn ec_key() -> String {
    let args =
        "genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 -pkeyopt ec_param_enc:named_curve";
    let args: Vec<_> = args.split(' ').collect();
    String::from_utf8(openssl(&args, b"")).unwrap()
}
struct Phone {
    key: std::path::PathBuf,
    public: Vec<u8>,
    auth: Vec<u8>,
}
impl Drop for Phone {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.key);
    }
}
impl Phone {
    fn new() -> Self {
        let name = Keys::generate().public_key().to_hex();
        let key = std::env::temp_dir().join(format!("nosnya-web-push-{name}.pem"));
        std::fs::write(&key, ec_key()).unwrap();
        let der = openssl(
            &[
                "pkey",
                "-in",
                key.to_str().unwrap(),
                "-pubout",
                "-outform",
                "DER",
            ],
            b"",
        );
        Self {
            key,
            public: der[der.len() - 65..].to_vec(),
            auth: hex::decode(&name[..32]).unwrap(),
        }
    }
    fn at(&self, endpoint: &str) -> Value {
        json!({"endpoint":endpoint,"p256dh":URL_SAFE_NO_PAD.encode(&self.public),"auth":URL_SAFE_NO_PAD.encode(&self.auth)})
    }
    /// RFC 8291 from the receiving side, written out with plain HMAC.
    fn open(&self, body: &[u8]) -> Value {
        assert!(body.len() <= BODY_MAX);
        let (salt, rest) = body.split_at(16);
        assert_eq!(rest[..5], [0, 0, 16, 0, 65]);
        let (sender, sealed) = rest[5..].split_at(65);
        let mut spki = b64("MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE");
        spki.extend(&sender[1..]);
        let peer = self.key.with_extension("peer");
        std::fs::write(&peer, spki).unwrap();
        let shared = openssl(
            &[
                "pkeyutl",
                "-derive",
                "-inkey",
                self.key.to_str().unwrap(),
                "-peerform",
                "DER",
                "-peerkey",
                peer.to_str().unwrap(),
            ],
            b"",
        );
        std::fs::remove_file(peer).unwrap();
        let mac = |key: &[u8], data: &[&[u8]]| {
            hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), &data.concat())
        };
        let prk = mac(&self.auth, &[&shared]);
        let ikm = mac(
            prk.as_ref(),
            &[b"WebPush: info\0", &self.public, sender, &[1]],
        );
        let prk = mac(salt, &[ikm.as_ref()]);
        let key = mac(prk.as_ref(), &[b"Content-Encoding: aes128gcm\0", &[1]]);
        let nonce = mac(prk.as_ref(), &[b"Content-Encoding: nonce\0", &[1]]);
        let key = aead::UnboundKey::new(&aead::AES_128_GCM, &key.as_ref()[..16]).unwrap();
        let mut text = sealed.to_vec();
        let text = aead::LessSafeKey::new(key)
            .open_in_place(
                aead::Nonce::try_assume_unique_for_key(&nonce.as_ref()[..12]).unwrap(),
                aead::Aad::empty(),
                &mut text,
            )
            .unwrap();
        let end = text.iter().rposition(|c| *c != 0).unwrap();
        assert_eq!(text[end], 2);
        serde_json::from_slice(&text[..end]).unwrap()
    }
}

fn app_on(db: Connection, keys: Keys) -> (App, mpsc::Receiver<delivery::Job>) {
    let (queue, rx) = mpsc::channel(4096);
    let mut app = App::new(db, keys, queue).unwrap();
    app.web_push = Some(LOCAL);
    (app, rx)
}
fn memory() -> (App, mpsc::Receiver<delivery::Job>) {
    app_on(Connection::open_in_memory().unwrap(), Keys::generate())
}
fn settings(web_push: Value) -> Value {
    json!({"token":"","web_push":web_push,"language":"ja","channels":[],"session":hash("session"),"images":true})
}
fn iphone() -> Value {
    json!({"token":hash("iphone"),"language":"ja","channels":[],"session":hash("session")})
}
fn status(
    app: &App,
    dev: &Keys,
    user: &Keys,
    seq: u64,
    settings: Option<&Value>,
    answer: Option<String>,
) -> Option<String> {
    let mut body = json!({"seq":seq,"nonce":hash(seq.to_string())});
    if let Some(settings) = settings {
        body["settings"] = settings.clone();
    }
    let body = body.to_string();
    let service = app.keys.public_key();
    let proof = settings.map(|_| {
        let text = digest(service, dev.public_key(), &body);
        EventBuilder::new(Kind::Custom(REQUEST), text)
            .finalize(user)
            .unwrap()
            .as_json()
    });
    let request = Request {
        body,
        proof,
        challenge: answer,
    };
    let reply = app.control(&seal(dev, service, REQUEST, &request).unwrap())?;
    Some(open::<Ack>(dev, &reply, RESPONSE)?.status)
}
/// Registers without a push provider: the code is taken from the queue.
fn register(
    app: &App,
    rx: &mut mpsc::Receiver<delivery::Job>,
    (dev, user): (&Keys, &Keys),
    seq: u64,
    settings: &Value,
) {
    let first = status(app, dev, user, seq, Some(settings), None);
    assert_eq!(first.unwrap(), "pending");
    let code = rx.try_recv().unwrap().verification.unwrap().1;
    let second = status(app, dev, user, seq, Some(settings), Some(code));
    assert_eq!(second.unwrap(), "ok");
}
fn mention(to: &Keys, text: &str) -> Event {
    EventBuilder::new(Kind::TextNote, text)
        .tag(Tag::public_key(to.public_key()))
        .finalize(&Keys::generate())
        .unwrap()
}
fn count(app: &App, table: &str) -> i64 {
    let sql = format!("SELECT count(*) FROM {table}");
    let db = app.db.lock().unwrap();
    db.query_row(&sql, [], |r| r.get(0)).unwrap()
}

/// Status and more headers.
type Answer = (u16, Vec<(&'static str, String)>);
/// What the push server and Apple received.
struct Mock {
    base: String,
    push: mpsc::Receiver<(String, HeaderMap, Bytes)>,
    apple: mpsc::Receiver<Value>,
    answer: Arc<Mutex<Answer>>,
}
async fn mock() -> Mock {
    let (push_tx, push) = mpsc::channel(4096);
    let (apple_tx, apple) = mpsc::channel(4096);
    let answer = Arc::new(Mutex::<Answer>::new((201, vec![])));
    let reply = answer.clone();
    let router = Router::new()
        .route(
            "/up/{name}",
            post(
                move |axum::extract::Path(name): axum::extract::Path<String>,
                      headers: HeaderMap,
                      body: Bytes| async move {
                    push_tx.send((name, headers, body)).await.unwrap();
                    let (code, more) = reply.lock().unwrap().clone();
                    let mut answer = StatusCode::from_u16(code).unwrap().into_response();
                    for (name, value) in more {
                        answer.headers_mut().insert(name, value.parse().unwrap());
                    }
                    answer
                },
            ),
        )
        .route(
            "/3/device/{token}",
            post(move |Json(v): Json<Value>| async move {
                apple_tx.send(v).await.unwrap();
                StatusCode::OK
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    Mock {
        base,
        push,
        apple,
        answer,
    }
}
fn nowhere() -> Arc<dyn Fn(String) -> Vec<SocketAddr> + Send + Sync> {
    Arc::new(|_| vec![])
}
fn start(app: &App, rx: mpsc::Receiver<delivery::Job>, mock: &Mock, vapid: &str) {
    let mut dest = delivery::Destination::mock(mock.base.clone());
    dest.web_push = Some(Sender::new(vapid, LOCAL, nowhere()).unwrap());
    tokio::spawn(delivery::dispatch(app.clone(), rx, dest));
}
async fn next<T>(rx: &mut mpsc::Receiver<T>) -> T {
    let next = timeout(Duration::from_secs(10), rx.recv()).await;
    next.unwrap().unwrap()
}
async fn until(what: impl Fn() -> bool) {
    let wait = async {
        while !what() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(Duration::from_secs(10), wait).await.unwrap();
}

#[test]
fn encryption_matches_the_example_of_rfc_8291() {
    let sender = b64(
        "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8",
    );
    let secret = b64("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs");
    let device = b64(
        "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
    );
    let body = encrypt(
        (sender.try_into().unwrap(), secret.try_into().unwrap()),
        &device.try_into().unwrap(),
        &b64("BTBZMqHH6r4Tts7J_aSIgg").try_into().unwrap(),
        b64("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap(),
        b"When I grow up, I want to be a watermelon",
        0,
    );
    assert_eq!(
        URL_SAFE_NO_PAD.encode(body.unwrap()),
        "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
    );
}

#[tokio::test]
async fn registration_challenge_and_notification_reach_the_phone_only() {
    let (app, rx) = memory();
    let mut mock = mock().await;
    let vapid = ec_key();
    start(&app, rx, &mock, &vapid);
    let phone = Phone::new();
    let (dev, user, sender) = (Keys::generate(), Keys::generate(), Keys::generate());
    let room = hash("room");
    let mut mine = settings(phone.at(&format!("{}/up/me", mock.base)));
    mine["channels"] = json!([room]);
    let first = status(&app, &dev, &user, 1, Some(&mine), None);
    assert_eq!(first.unwrap(), "pending");
    let (name, headers, body) = next(&mut mock.push).await;
    assert_eq!(name, "me");
    assert_eq!(headers["ttl"], "60");
    let challenge = phone.open(&body);
    assert_eq!(challenge["pushNonce"], hash("1"));
    let code = challenge["challenge"].as_str().unwrap().to_owned();
    let second = status(&app, &dev, &user, 1, Some(&mine), Some(code));
    assert_eq!(second.unwrap(), "ok");

    let post = EventBuilder::new(Kind::ChannelMessage, "本文")
        .tag(Tag::parse(["e", &room, "", "root"]).unwrap())
        .finalize(&sender)
        .unwrap();
    assert_eq!(app.receive(post.clone()).unwrap(), 1);
    let (_, headers, body) = next(&mut mock.push).await;
    assert_eq!(headers["ttl"], "120");
    assert_eq!(headers["urgency"], "high");
    assert_eq!(headers["content-encoding"], "aes128gcm");
    // the length says little about the text
    assert_eq!(body.len(), 86 + 512 + 16);
    let shown = phone.open(&body);
    assert_eq!(shown["aps"]["alert"], "本文");
    assert!(shown["aps"].get("badge").is_none());
    assert_eq!(shown["event"], post.id.to_hex());
    assert_eq!(shown["channel"], room);
    assert_eq!(shown["revision"], hash("session"));
    assert!(
        app.clock
            .now()
            .abs_diff(shown["expires"].as_u64().unwrap() - 120)
            <= 5
    );

    // RFC 8292: signed for this push server only, with the key that the app knows
    let vapid = headers["authorization"].to_str().unwrap();
    let (token, key) = vapid
        .strip_prefix("vapid t=")
        .unwrap()
        .split_once(", k=")
        .unwrap();
    let (signed, signature) = token.rsplit_once('.').unwrap();
    ring::signature::UnparsedPublicKey::new(&ring::signature::ECDSA_P256_SHA256_FIXED, b64(key))
        .verify(signed.as_bytes(), &b64(signature))
        .unwrap();
    let claims: Value = serde_json::from_slice(&b64(signed.split_once('.').unwrap().1)).unwrap();
    assert_eq!(claims["aud"], mock.base);
    let left = claims["exp"].as_u64().unwrap() - app.clock.now();
    assert!((43_000..=43_200).contains(&left));

    // the operator's notice may wait a day for the phone
    let at = tokio::time::Instant::now();
    let mut alarm = alarm::Alarm::new(at);
    let admin = user.public_key().to_hex();
    for _ in 0..2 {
        alarm.measured(&app, Some(&admin), 25_000, at).unwrap();
    }
    let (_, headers, body) = next(&mut mock.push).await;
    assert_eq!(headers["ttl"], "86400");
    let notice = phone.open(&body);
    assert_eq!(notice["revision"], hash("session"));
    assert!(notice.get("event").is_none());
    assert!(mock.apple.try_recv().is_err());
}

#[tokio::test]
async fn only_404_and_410_remove_the_registration_and_redirects_are_not_followed() {
    let vapid = ec_key();
    for (code, kept) in [
        (404, 0),
        (410, 0),
        (307, 1),
        (400, 1),
        (403, 1),
        (413, 1),
        (429, 1),
        (500, 1),
        (507, 1),
    ] {
        let (app, mut rx) = memory();
        let mut mock = mock().await;
        let (dev, user) = (Keys::generate(), Keys::generate());
        let mine = settings(Phone::new().at(&format!("{}/up/me", mock.base)));
        register(&app, &mut rx, (&dev, &user), 1, &mine);
        let elsewhere = vec![("location", format!("{}/up/elsewhere", mock.base))];
        *mock.answer.lock().unwrap() = (code, elsewhere);
        start(&app, rx, &mock, &vapid);
        app.receive(mention(&user, "hi")).unwrap();
        assert_eq!(next(&mut mock.push).await.0, "me");
        if kept == 0 {
            until(|| count(&app, "device") == 0).await;
        } else {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(count(&app, "web_push"), kept, "after {code}");
        assert_eq!(count(&app, "device"), kept, "after {code}");
        assert!(mock.push.try_recv().is_err(), "{code} was followed");
    }
}

#[test]
fn addresses_inside_a_network_are_not_public() {
    for ip in [
        "0.0.0.0",
        "10.1.2.3",
        "100.64.0.1",
        "100.100.100.100",
        "100.127.255.255",
        "127.0.0.1",
        "127.9.9.9",
        "169.254.169.254",
        "172.16.0.1",
        "172.31.255.255",
        "192.0.0.1",
        "192.0.2.1",
        "192.88.99.1",
        "192.168.1.1",
        "198.18.0.1",
        "198.19.255.255",
        "198.51.100.1",
        "203.0.113.1",
        "224.0.0.1",
        "240.0.0.1",
        "255.255.255.255",
        "::",
        "::1",
        "::127.0.0.1",
        "::ffff:127.0.0.1",
        "::ffff:192.168.1.1",
        "::ffff:8.8.8.8",
        "64:ff9b::7f00:1",
        "64:ff9b:1::1",
        "100::1",
        "2001::1",
        "2001:db8::1",
        "2002:7f00:1::",
        "2002:c0a8:101::1",
        "2400:1::5efe:192.168.1.1",
        "2400:1::200:5efe:10.0.0.1",
        "3fff::1",
        "fc00::1",
        "fd7a:115c:a1e0::1",
        "fe80::1",
        "fec0::1",
        "ff02::1",
    ] {
        assert!(!public(ip.parse().unwrap()), "{ip}");
    }
    for ip in [
        "1.1.1.1",
        "8.8.8.8",
        "100.63.255.255",
        "100.128.0.1",
        "172.15.0.1",
        "172.32.0.1",
        "192.0.1.1",
        "198.17.0.1",
        "223.255.255.255",
        "2606:4700:4700::1111",
        "2a01:4f8::1",
        "2001:4860:4860::8888",
    ] {
        assert!(public(ip.parse().unwrap()), "{ip}");
    }
}

#[test]
fn unsafe_endpoints_are_refused_at_registration() {
    let (mut app, mut rx) = memory();
    app.web_push = Some(STRICT);
    let phone = Phone::new();
    let (dev, user) = (Keys::generate(), Keys::generate());
    let refused = |to: Value| status(&app, &dev, &user, 1, Some(&settings(to)), None).is_none();
    for url in [
        "",
        "x",
        "http://push.example/up",
        "ftp://push.example/",
        "file:///etc/passwd",
        "https://127.0.0.1/",
        "https://2130706433/",
        "https://0x7f.1/",
        "https://[::1]/",
        "https://[::ffff:7f00:1]/",
        "https://8.8.8.8/",
        "https://user@push.example/",
        "https://user:pass@push.example/",
        "https://:pass@push.example/",
        "https://push.example/#x",
        "https://push.example/a b",
        "https://push.example/\n",
        "https://push.example/é",
        "https://push.example:22/",
        "https://push.example:80/",
        &format!("https://push.example/{}", "a".repeat(1024)),
    ] {
        assert!(refused(phone.at(url)), "{url}");
    }
    let good = phone.at("https://push.example/up?up=1");
    for (field, bad) in [
        ("p256dh", json!("")),
        ("p256dh", json!(URL_SAFE_NO_PAD.encode([4; 65]))),
        ("p256dh", json!(URL_SAFE_NO_PAD.encode(&phone.public[..64]))),
        ("auth", json!(URL_SAFE_NO_PAD.encode([1; 15]))),
        ("auth", json!("AAAAAAAAAAAAAAAAAAAAAA==")),
        ("extra", json!(1)),
    ] {
        let mut to = good.clone();
        to[field] = bad;
        assert!(refused(to), "{field}");
    }
    // one kind of address at a time
    let mut both = settings(good.clone());
    both["token"] = json!(hash("iphone"));
    assert!(status(&app, &dev, &user, 1, Some(&both), None).is_none());
    let mut neither = iphone();
    neither["token"] = json!("");
    assert!(status(&app, &dev, &user, 1, Some(&neither), None).is_none());
    assert!(rx.try_recv().is_err());
    register(&app, &mut rx, (&dev, &user), 1, &settings(good));
}

#[tokio::test]
async fn a_name_that_leads_inside_is_never_connected_to() {
    let inside = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = inside.local_addr().unwrap();
    let to = |url: String| serde_json::from_value::<WebPush>(Phone::new().at(&url)).unwrap();
    let clock = clock::Clock::default();
    let vapid = ec_key();
    let public: SocketAddr = "8.8.8.8:0".parse().unwrap();
    let mapped: SocketAddr = "[::ffff:127.0.0.1]:0".parse().unwrap();
    let loopback = SocketAddr::new(at.ip(), 0);
    // One bad address among good ones is enough: which one gets used is not ours to say.
    for found in [vec![loopback], vec![public, loopback], vec![mapped], vec![]] {
        let sender = Sender::new(&vapid, STRICT, Arc::new(move |_| found.clone())).unwrap();
        let to = to(format!("https://push.example:{}/up", at.port()));
        let ticket = sender.enter(&to.endpoint, false).unwrap();
        assert!(!sender.send(&ticket, &clock, &to, "{}", 0).await);
    }
    let sender = Sender::new(&vapid, STRICT, nowhere()).unwrap();
    assert!(sender.enter(&format!("https://{at}/"), false).is_none());
    assert!(sender
        .enter(&format!("http://push.example:{}/", at.port()), false)
        .is_none());
    let reached = timeout(Duration::from_millis(200), inside.accept()).await;
    assert!(reached.is_err());

    // The connection goes to the address that was looked up, and that happens once.
    let mut mock = mock().await;
    let port = mock.base.rsplit_once(':').unwrap().1.to_owned();
    let lookups = Arc::new(AtomicUsize::new(0));
    let counted = lookups.clone();
    let lookup = move |name: String| {
        assert_eq!(name, "push.example");
        match counted.fetch_add(1, Ordering::Relaxed) {
            0 => vec![loopback],
            _ => vec![],
        }
    };
    let sender = Sender::new(&vapid, LOCAL, Arc::new(lookup)).unwrap();
    let to = to(format!("http://push.example:{port}/up/me"));
    let ticket = sender.enter(&to.endpoint, false).unwrap();
    assert!(!sender.send(&ticket, &clock, &to, "{}", 0).await);
    assert_eq!(next(&mut mock.push).await.0, "me");
    assert_eq!(lookups.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn a_silent_push_server_holds_up_neither_apple_nor_other_push_servers() {
    let (app, mut rx) = memory();
    let mut mock = mock().await;
    let silent = TcpListener::bind("127.0.0.2:0").await;
    // macOS has only 127.0.0.1 by default; another name for it is another host as well.
    let silent = match silent {
        Ok(l) => l,
        Err(_) => TcpListener::bind("127.0.0.1:0").await.unwrap(),
    };
    let port = silent.local_addr().unwrap().port();
    let user = Keys::generate();
    let phone = Phone::new();
    for n in 0..20 {
        let to = phone.at(&format!("http://silent.example:{port}/up/{n}"));
        register(&app, &mut rx, (&Keys::generate(), &user), 1, &settings(to));
    }
    let to = phone.at(&format!("{}/up/me", mock.base));
    register(&app, &mut rx, (&Keys::generate(), &user), 1, &settings(to));
    register(&app, &mut rx, (&Keys::generate(), &user), 1, &iphone());
    let mut dest = delivery::Destination::mock(mock.base.clone());
    let at = SocketAddr::new(silent.local_addr().unwrap().ip(), 0);
    let lookup = Arc::new(move |_| vec![at]);
    dest.web_push = Some(Sender::new(&ec_key(), LOCAL, lookup).unwrap());
    tokio::spawn(delivery::dispatch(app.clone(), rx, dest));
    let start = tokio::time::Instant::now();
    for n in 0..5 {
        let post = mention(&user, &n.to_string());
        assert_eq!(app.receive(post).unwrap(), 22);
        assert_eq!(next(&mut mock.push).await.0, "me");
        next(&mut mock.apple).await;
    }
    // before the first request to the silent one has run into its time limit
    assert!(start.elapsed() < Duration::from_secs(9));
    assert_eq!(count(&app, "device"), 22);
}

#[tokio::test(start_paused = true)]
async fn each_destination_has_its_own_limits() {
    let url = |s: &str| reqwest::Url::parse(s).unwrap();
    let (a, a2, b) = (
        url("https://a.example/1"),
        url("https://a.example/2"),
        url("https://b.example/1"),
    );
    // turns
    let lane = Arc::new(Lane::new(3, 2, 8, 4));
    let tickets: Vec<_> = (0..4).map(|_| lane.enter(&a).unwrap()).collect();
    assert!(lane.enter(&a2).is_none(), "too many wait for this host");
    let first = tickets[0].turn().await.unwrap();
    let _second = tickets[1].turn().await.unwrap();
    assert!(tickets[2].turn().await.is_none(), "gives up after a while");
    let other = lane.enter(&b).unwrap();
    assert!(other.turn().await.is_some(), "the other host is free");
    drop(first);
    assert!(tickets[3].turn().await.is_some());
    drop(tickets);
    assert!(lane.enter(&a2).is_some());

    // pace of one endpoint
    let lane = Arc::new(Lane::new(8, 8, 4096, 1024));
    assert_eq!((0..100).filter(|_| lane.enter(&a).is_some()).count(), 30);
    assert!(lane.enter(&a2).is_some());
    tokio::time::advance(Duration::from_secs(4)).await;
    assert_eq!((0..100).filter(|_| lane.enter(&a).is_some()).count(), 2);

    // Retry-After holds one endpoint only, and a day at most
    let lane = Arc::new(Lane::new(8, 8, 4096, 1024));
    let wait = |s| Outcome::Refused(Some(Duration::from_secs(s)));
    lane.enter(&a).unwrap().done(wait(600));
    lane.enter(&b).unwrap().done(wait(u64::MAX));
    assert!(lane.enter(&a2).is_some());
    tokio::time::advance(Duration::from_secs(599)).await;
    assert!(lane.enter(&a).is_none());
    tokio::time::advance(Duration::from_secs(2)).await;
    assert!(lane.enter(&a).is_some());
    tokio::time::advance(Duration::from_secs(86400)).await;
    assert!(lane.enter(&b).is_some());

    // refused without a time: a pause for this endpoint, growing to a minute
    let lane = Arc::new(Lane::new(8, 8, 4096, 1024));
    for pause in [15, 30, 60, 60] {
        lane.enter(&a).unwrap().done(Outcome::Refused(None));
        tokio::time::advance(Duration::from_secs(pause - 1)).await;
        assert!(lane.enter(&a).is_none());
        assert!(lane.enter(&a2).is_some());
        tokio::time::advance(Duration::from_secs(2)).await;
    }
    // no answer three times: the host rests
    let lane = Arc::new(Lane::new(8, 8, 4096, 1024));
    for n in 0..3 {
        let one = url(&format!("https://a.example/{n}"));
        lane.enter(&one).unwrap().done(Outcome::Unreachable);
    }
    assert!(lane.enter(&url("https://a.example/9")).is_none());
    assert!(lane.enter(&b).is_some());
    tokio::time::advance(Duration::from_secs(16)).await;
    assert!(lane.enter(&url("https://a.example/9")).is_some());
}

#[test]
fn retry_after_is_seconds_or_a_date() {
    let read = |s: &str| {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("retry-after", s.parse().unwrap());
        retry_after(&headers, 784_111_777 - 60).map(|d| d.as_secs())
    };
    assert_eq!(read("120"), Some(120));
    // the example of RFC 9110
    assert_eq!(read("Sun, 06 Nov 1994 08:49:37 GMT"), Some(60));
    assert_eq!(read("Sun, 06 Nov 1994 08:00:00 GMT"), Some(0));
    assert_eq!(
        read("Thu, 29 Feb 1996 00:00:00 GMT"),
        Some(825_552_000 - 784_111_717)
    );
    for bad in [
        "",
        "-1",
        "soon",
        "Sun, 06 Foo 1994 08:49:37 GMT",
        "Sun, 99 Nov 1994 08:49:37 GMT",
        "a b c d e GMT",
    ] {
        assert_eq!(read(bad), None, "{bad}");
    }
}

#[test]
fn over_the_limit_pictures_go_first_then_the_text() {
    let url = |n: usize| format!("https://example.invalid/{}", "a".repeat(n));
    let payload = |text: usize, avatar: usize, image: usize| json!({"aps":{"alert":{"title":"Cat","body":"b".repeat(text)}},"event":hash("e"),"media":{"name":"Cat","avatar":url(avatar),"image":url(image)}});
    let fitted = |payload: Value| -> Value {
        let text = fit(payload, "generic").unwrap();
        assert!(86 + text.len() + 17 <= BODY_MAX);
        serde_json::from_str(&text).unwrap()
    };
    let whole = payload(1500, 900, 900);
    assert_eq!(fitted(whole.clone()), whole);
    let no_image = fitted(payload(2500, 900, 900));
    assert_eq!(no_image["media"]["image"], Value::Null);
    assert_eq!(no_image["media"]["avatar"], url(900));
    let no_pictures = fitted(payload(3500, 900, 900));
    assert_eq!(no_pictures["media"]["avatar"], Value::Null);
    assert_eq!(no_pictures["aps"]["alert"]["body"], "b".repeat(3500));
    let no_text = fitted(payload(5000, 900, 900));
    assert_eq!(no_text["aps"]["alert"], "generic");
    assert_eq!(no_text["event"], hash("e"));
}

#[test]
fn without_a_vapid_key_android_is_refused_and_apns_works() {
    let (mut app, mut rx) = memory();
    app.web_push = None;
    let (dev, user) = (Keys::generate(), Keys::generate());
    let mine = settings(Phone::new().at("https://push.example/up"));
    assert!(status(&app, &dev, &user, 1, Some(&mine), None).is_none());
    register(&app, &mut rx, (&dev, &user), 1, &iphone());
    assert_eq!(count(&app, "web_push"), 0);
    assert!(Sender::new("", STRICT, nowhere()).is_none());
    // iOS and older apps send exactly what they did before
    let old: Settings = serde_json::from_value(iphone()).unwrap();
    assert!(!serde_json::to_string(&old).unwrap().contains("web_push"));
}

#[test]
fn a_new_endpoint_needs_a_challenge_and_leaves_with_the_installation() {
    let (app, mut rx) = memory();
    let phone = Phone::new();
    let (old, new, user) = (Keys::generate(), Keys::generate(), Keys::generate());
    let first = settings(phone.at("https://push.example/1"));
    register(&app, &mut rx, (&old, &user), 1, &first);
    app.db
        .lock()
        .unwrap()
        .execute("DELETE FROM cooldown", [])
        .unwrap();
    // reinstalled: another installation key, the same endpoint
    register(&app, &mut rx, (&new, &user), 1, &first);
    assert_eq!(count(&app, "device"), 1);
    register(
        &app,
        &mut rx,
        (&new, &user),
        2,
        &settings(phone.at("https://push.example/2")),
    );
    assert_eq!(count(&app, "web_push"), 1);
    // only new keys for the known endpoint: nothing to prove again
    let keys = settings(Phone::new().at("https://push.example/2"));
    assert_eq!(
        status(&app, &new, &user, 3, Some(&keys), None).unwrap(),
        "ok"
    );
    let stored: String = app
        .db
        .lock()
        .unwrap()
        .query_row("SELECT p256dh FROM web_push", [], |r| r.get(0))
        .unwrap();
    assert_eq!(json!(stored), keys["web_push"]["p256dh"]);
    assert_eq!(status(&app, &new, &user, 4, None, None).unwrap(), "ok");
    for table in ["device", "web_push", "badge", "topic"] {
        assert_eq!(count(&app, table), 0, "{table}");
    }
}

/// The statements of the version before Web Push, on a database with both kinds of devices.
#[test]
fn the_previous_version_still_works_with_the_database() {
    let name = Keys::generate().public_key().to_hex();
    let path = std::env::temp_dir().join(format!("nosnya-web-push-{name}.sqlite"));
    let keys = Keys::generate();
    let (android, apple, user) = (Keys::generate(), Keys::generate(), Keys::generate());
    let endpoint = "https://push.example/up";
    let mine = settings(Phone::new().at(endpoint));
    {
        let (app, mut rx) = app_on(Connection::open(&path).unwrap(), keys.clone());
        register(&app, &mut rx, (&android, &user), 1, &mine);
        register(&app, &mut rx, (&apple, &user), 1, &iphone());
    }
    {
        let old = Connection::open(&path).unwrap();
        old.execute_batch("PRAGMA foreign_keys=ON").unwrap();
        old.execute("INSERT INTO device VALUES(?,?,?,?,?,?) ON CONFLICT(key) DO UPDATE SET token=excluded.token", params!["new", hash("new"), "o", "ja", 0, "r"]).unwrap();
        old.execute("DELETE FROM device WHERE key='new'", [])
            .unwrap();
        let sent = |dev: &Keys| -> String {
            let key = hash(dev.public_key().to_hex());
            old.query_row("SELECT token FROM device WHERE key=?", [key], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(sent(&apple), hash("iphone"));
        // not hexadecimal: no APNs token, and it does not give away the endpoint
        assert_eq!(sent(&android), format!("webpush:{}", hash(endpoint)));
    }
    let (app, _rx) = app_on(Connection::open(&path).unwrap(), keys);
    assert_eq!(count(&app, "device"), 2);
    let again = status(&app, &android, &user, 2, Some(&mine), None);
    assert_eq!(again.unwrap(), "ok", "no new challenge");
    drop(app);
    let _ = std::fs::remove_file(path);
}
