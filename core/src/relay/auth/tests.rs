use super::*;
use crate::relay::{ConnState, RelayPool};
use crate::store::Store;
use futures_util::{SinkExt, StreamExt};
use nostr::prelude::Keys;
use serde_json::json;
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_tungstenite::{accept_async, tungstenite::Message, WebSocketStream};

const REQUIRED: &str = "auth-required: only its author may publish this";

/// A relay whose every answer is written by the test.
struct Relay {
    listener: TcpListener,
    url: String,
}
impl Relay {
    async fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/", listener.local_addr().unwrap());
        Self { listener, url }
    }
    async fn accept(&self) -> Conn {
        let (tcp, _) = timeout(Duration::from_secs(20), self.listener.accept()).await.expect("a connection").unwrap();
        Conn(accept_async(tcp).await.unwrap())
    }
}

struct Conn(WebSocketStream<TcpStream>);
impl Conn {
    async fn send(&mut self, v: Value) {
        self.0.send(Message::text(v.to_string())).await.unwrap();
    }
    async fn challenge(&mut self, c: &str) {
        self.send(json!(["AUTH", c])).await;
    }
    async fn ok(&mut self, id: &Value, accepted: bool, reason: &str) {
        self.send(json!(["OK", id, accepted, reason])).await;
    }
    /// The next EVENT or AUTH.
    async fn next(&mut self) -> (String, Value) {
        timeout(Duration::from_secs(8), async {
            loop {
                let Some(Ok(Message::Text(t))) = self.0.next().await else { panic!("closed") };
                let v: Value = serde_json::from_str(&t).unwrap();
                if v[0] == "EVENT" || v[0] == "AUTH" { return (v[0].as_str().unwrap().into(), v[1].clone()); }
            }
        }).await.expect("a message")
    }
    async fn event(&mut self) -> Value {
        let (kind, v) = self.next().await;
        assert_eq!(kind, "EVENT", "{v}");
        v
    }
    async fn auth(&mut self) -> Value {
        let (kind, v) = self.next().await;
        assert_eq!(kind, "AUTH", "{v}");
        v
    }
    /// The next REQ or AUTH, whole.
    async fn asked(&mut self) -> Value {
        timeout(Duration::from_secs(8), async {
            loop {
                let Some(Ok(Message::Text(t))) = self.0.next().await else { panic!("closed") };
                let v: Value = serde_json::from_str(&t).unwrap();
                if v[0] == "REQ" || v[0] == "AUTH" { return v; }
            }
        }).await.expect("a request")
    }
    async fn refuse(&mut self, req: &Value) {
        self.send(json!(["CLOSED", req[1], "auth-required: members only"])).await;
    }
    /// Everything sent before this is answered: nothing else is on its way.
    async fn quiet(&mut self) {
        self.0.send(Message::Ping("sync".into())).await.unwrap();
        timeout(Duration::from_secs(8), async {
            loop {
                match self.0.next().await.unwrap().unwrap() {
                    Message::Pong(_) => return,
                    Message::Text(t) => assert!(!t.starts_with("[\"EVENT\"") && !t.starts_with("[\"AUTH\"") && !t.starts_with("[\"REQ\""), "{t}"),
                    _ => {}
                }
            }
        }).await.expect("a pong")
    }
}

fn pool(me: &Keys) -> Arc<RelayPool> {
    let dir = std::env::temp_dir().join(format!("nosnya-auth-{}", Keys::generate().public_key()));
    let store = Store::open(dir.to_str().unwrap(), 64 << 20).unwrap();
    let pool = RelayPool::new(tokio::runtime::Handle::current(), Arc::new(store), Arc::new(|| {}));
    *pool.auth.keys.lock().unwrap() = Some(Signer::Local(me.clone()));
    Arc::new(pool)
}

async fn eventually(mut done: impl FnMut() -> bool) {
    timeout(Duration::from_secs(20), async {
        while !done() { tokio::time::sleep(Duration::from_millis(5)).await; }
    }).await.expect("in time");
}

async fn connected(pool: &RelayPool, relay: &Relay) -> Conn {
    pool.set_relays(std::slice::from_ref(&relay.url));
    let conn = relay.accept().await;
    eventually(|| pool.statuses().iter().all(|s| s.state == ConnState::Connected)).await;
    conn
}

fn note(keys: &Keys, text: &str, protected: bool) -> Event {
    let b = EventBuilder::new(Kind::TextNote, text);
    if protected { b.tag(Tag::parse(["-"]).unwrap()) } else { b }.finalize(keys).unwrap()
}

fn publish(pool: &Arc<RelayPool>, event: &Event) {
    pool.publish_signed(event, &event.as_json());
}

fn check(auth: &Value, keys: &Keys, url: &str, challenge: &str) {
    let e: Event = serde_json::from_value(auth.clone()).unwrap();
    e.verify().unwrap();
    assert_eq!(e.pubkey, keys.public_key());
    assert_eq!(auth["kind"], 22242);
    assert_eq!(auth["tags"], json!([["relay", url], ["challenge", challenge]]));
    assert!(e.created_at.as_secs().abs_diff(nostr::prelude::Timestamp::now().as_secs()) < 60);
}

#[tokio::test]
async fn logs_in_when_refused_and_sends_again() {
    let (me, relay) = (Keys::generate(), Relay::new().await);
    let pool = pool(&me);
    let mut c = connected(&pool, &relay).await;
    c.challenge("old").await;
    // the newest challenge counts
    c.challenge("abc \"quoted\"").await;
    c.quiet().await;
    let post = note(&me, "protected", true);
    publish(&pool, &post);
    assert_eq!(c.event().await, json!(post));
    c.ok(&json!(post.id), false, REQUIRED).await;
    let auth = c.auth().await;
    check(&auth, &me, &relay.url, "abc \"quoted\"");
    assert!(pool.accepted_by(&post.id.to_hex()).is_empty());
    c.ok(&auth["id"], true, "").await;
    assert_eq!(c.event().await, json!(post));
    c.ok(&json!(post.id), true, "").await;
    eventually(|| pool.accepted_by(&post.id.to_hex()) == [relay.url.clone()]).await;
    assert_eq!((pool.unsent(), pool.take_undelivered()), (0, 0));
    // the login itself is neither stored nor counted as a post
    assert!(pool.accepted_by(auth["id"].as_str().unwrap()).is_empty());
    assert!(pool.store.event_json(auth["id"].as_str().unwrap()).is_none());
}

#[tokio::test]
async fn challenge_may_come_after_the_refusal() {
    let (me, relay) = (Keys::generate(), Relay::new().await);
    let pool = pool(&me);
    let mut c = connected(&pool, &relay).await;
    let post = note(&me, "protected", true);
    publish(&pool, &post);
    c.event().await;
    c.ok(&json!(post.id), false, REQUIRED).await;
    c.quiet().await;
    c.challenge("late").await;
    let auth = c.auth().await;
    check(&auth, &me, &relay.url, "late");
    c.ok(&auth["id"], true, "").await;
    assert_eq!(c.event().await, json!(post));
}

#[tokio::test]
async fn posts_share_one_login() {
    let (me, relay) = (Keys::generate(), Relay::new().await);
    let pool = pool(&me);
    let mut c = connected(&pool, &relay).await;
    c.challenge("one").await;
    let posts: Vec<Event> = (0..3).map(|i| note(&me, &format!("post {i}"), true)).collect();
    for p in &posts { publish(&pool, p); }
    for p in &posts { assert_eq!(c.event().await, json!(p)); }
    c.ok(&json!(posts[0].id), false, REQUIRED).await;
    c.ok(&json!(posts[1].id), false, REQUIRED).await;
    let auth = c.auth().await;
    c.ok(&auth["id"], true, "").await;
    assert_eq!(c.event().await, json!(posts[0]));
    assert_eq!(c.event().await, json!(posts[1]));
    // refused before the relay saw the login: sent again without another one
    c.ok(&json!(posts[2].id), false, REQUIRED).await;
    assert_eq!(c.event().await, json!(posts[2]));
    // still refused after the login: over
    c.ok(&json!(posts[2].id), false, REQUIRED).await;
    c.quiet().await;
    eventually(|| pool.take_undelivered() == 1).await;
}

/// Nothing but `auth-required:` to an event of ours or to a request is answered:
/// not a challenge, not a refused forward. A login ends with its connection.
#[tokio::test]
async fn logs_in_only_when_an_event_of_ours_requires_it() {
    let (me, relay) = (Keys::generate(), Relay::new().await);
    let pool = pool(&me);
    let mut c = connected(&pool, &relay).await;
    c.challenge("who are you").await;
    c.quiet().await;
    let forwarded = note(&Keys::generate(), "someone else's", false);
    assert_eq!(pool.forward_connected(&forwarded.as_json()), 1);
    assert_eq!(c.event().await, json!(forwarded));
    c.ok(&json!(forwarded.id), false, REQUIRED).await;
    c.quiet().await;
    let accepted = note(&me, "accepted", false);
    publish(&pool, &accepted);
    assert_eq!(c.event().await, json!(accepted));
    c.ok(&json!(accepted.id), true, "").await;
    c.quiet().await;
    let reaction = EventBuilder::new(Kind::Reaction, "+").finalize(&me).unwrap();
    publish(&pool, &reaction);
    assert_eq!(c.event().await, json!(reaction));
    c.ok(&json!(reaction.id), false, REQUIRED).await;
    let auth = c.auth().await;
    check(&auth, &me, &relay.url, "who are you");
    c.ok(&auth["id"], true, "").await;
    assert_eq!(c.event().await, json!(reaction));
    c.ok(&json!(reaction.id), true, "").await;
    eventually(|| pool.unsent() == 0).await;
    drop(c);
    let mut c = relay.accept().await;
    c.challenge("back again").await;
    c.quiet().await;
}

/// As before logins existed: it stays unsent. But it asks for no more signatures.
#[tokio::test]
async fn ordinary_post_without_a_login_stays_unsent() {
    let (me, relay) = (Keys::generate(), Relay::new().await);
    let pool = pool(&me);
    let mut c = connected(&pool, &relay).await;
    c.challenge("a").await;
    let post = note(&me, "ordinary", false);
    publish(&pool, &post);
    c.event().await;
    c.ok(&json!(post.id), false, REQUIRED).await;
    let auth = c.auth().await;
    c.ok(&auth["id"], false, "restricted: not you").await;
    c.quiet().await;
    assert_eq!((pool.unsent(), pool.take_undelivered()), (1, 0));
    drop(c);
    let mut c = relay.accept().await;
    c.challenge("b").await;
    assert_eq!(c.event().await, json!(post));
    c.ok(&json!(post.id), false, REQUIRED).await;
    c.quiet().await;
}

#[tokio::test]
async fn failed_login_is_not_repeated() {
    let (me, relay) = (Keys::generate(), Relay::new().await);
    let pool = pool(&me);
    let mut c = connected(&pool, &relay).await;
    c.challenge("no").await;
    let post = note(&me, "protected", true);
    publish(&pool, &post);
    c.event().await;
    c.ok(&json!(post.id), false, REQUIRED).await;
    let auth = c.auth().await;
    c.ok(&auth["id"], false, "restricted: not you").await;
    eventually(|| pool.take_undelivered() == 1).await;
    // said once
    assert_eq!((pool.take_undelivered(), pool.unsent()), (0, 0));
    c.challenge("again").await;
    let next = note(&me, "next", true);
    publish(&pool, &next);
    assert_eq!(c.event().await, json!(next));
    c.ok(&json!(next.id), false, REQUIRED).await;
    c.quiet().await;
    eventually(|| pool.take_undelivered() == 1).await;
}

#[tokio::test]
async fn refusal_is_final_and_does_not_pause_the_relay() {
    let (me, relay) = (Keys::generate(), Relay::new().await);
    let pool = pool(&me);
    let mut c = connected(&pool, &relay).await;
    let post = note(&me, "protected", true);
    publish(&pool, &post);
    c.event().await;
    c.ok(&json!(post.id), false, "blocked: event marked as protected").await;
    eventually(|| pool.take_undelivered() == 1).await;
    assert!(pool.accepted_by(&post.id.to_hex()).is_empty());
    let ordinary = note(&me, "ordinary", false);
    publish(&pool, &ordinary);
    assert_eq!(c.event().await, json!(ordinary));
    c.ok(&json!(ordinary.id), true, "").await;
    drop(c);
    // not sent again on the next connection
    relay.accept().await.quiet().await;
}

#[tokio::test]
async fn one_relay_is_enough() {
    let (me, yes, no) = (Keys::generate(), Relay::new().await, Relay::new().await);
    let pool = pool(&me);
    pool.set_relays(&[yes.url.clone(), no.url.clone()]);
    let (mut a, mut b) = (yes.accept().await, no.accept().await);
    eventually(|| pool.statuses().iter().all(|s| s.state == ConnState::Connected)).await;
    let post = note(&me, "protected", true);
    publish(&pool, &post);
    a.event().await;
    b.event().await;
    b.ok(&json!(post.id), false, "blocked: protected").await;
    b.quiet().await;
    // the other one has not answered
    assert_eq!(pool.take_undelivered(), 0);
    a.ok(&json!(post.id), true, "").await;
    eventually(|| pool.unsent() == 0).await;
    assert_eq!(pool.take_undelivered(), 0);
    assert_eq!(pool.accepted_by(&post.id.to_hex()), [yes.url]);
}

#[tokio::test]
async fn new_connection_uses_its_own_challenge() {
    let (me, relay) = (Keys::generate(), Relay::new().await);
    let pool = pool(&me);
    let mut c = connected(&pool, &relay).await;
    c.challenge("first").await;
    let post = note(&me, "protected", true);
    publish(&pool, &post);
    c.event().await;
    c.ok(&json!(post.id), false, REQUIRED).await;
    check(&c.auth().await, &me, &relay.url, "first");
    drop(c);
    let mut c = relay.accept().await;
    assert_eq!(c.event().await, json!(post));
    c.ok(&json!(post.id), false, REQUIRED).await;
    // the old challenge is worth nothing here
    c.quiet().await;
    c.challenge("second").await;
    let auth = c.auth().await;
    check(&auth, &me, &relay.url, "second");
    c.ok(&auth["id"], true, "").await;
    assert_eq!(c.event().await, json!(post));
    c.ok(&json!(post.id), true, "").await;
    eventually(|| pool.unsent() == 0).await;
}

#[tokio::test]
async fn accounts_are_kept_apart() {
    let (me, other, relay) = (Keys::generate(), Keys::generate(), Relay::new().await);
    let pool = pool(&me);
    let mut c = connected(&pool, &relay).await;
    c.challenge("shared").await;
    let mine = note(&me, "mine", true);
    publish(&pool, &mine);
    c.event().await;
    c.ok(&json!(mine.id), false, REQUIRED).await;
    let auth = c.auth().await;
    c.ok(&auth["id"], true, "").await;
    c.event().await;
    c.ok(&json!(mine.id), true, "").await;
    let late = note(&me, "sent before the switch", true);
    *pool.auth.keys.lock().unwrap() = Some(Signer::Local(other.clone()));
    // the other account logs in for itself
    let theirs = note(&other, "theirs", true);
    publish(&pool, &theirs);
    assert_eq!(c.event().await, json!(theirs));
    c.ok(&json!(theirs.id), false, REQUIRED).await;
    let auth = c.auth().await;
    check(&auth, &other, &relay.url, "shared");
    c.ok(&auth["id"], true, "").await;
    assert_eq!(c.event().await, json!(theirs));
    c.ok(&json!(theirs.id), true, "").await;
    drop(c);
    // a post of the account we left is never logged in for with the current key
    publish(&pool, &late);
    let mut c = relay.accept().await;
    c.challenge("fresh").await;
    assert_eq!(c.event().await, json!(late));
    c.ok(&json!(late.id), false, REQUIRED).await;
    eventually(|| pool.take_undelivered() == 1).await;
    c.quiet().await;
}

#[tokio::test]
async fn oversized_challenge_is_ignored() {
    let me = Keys::generate();
    let mut s = Session::default();
    s.message(&json!(["AUTH", "x".repeat(MAX_CHALLENGE + 1)]).to_string());
    let held = || Held { id: "id".into(), msg: "m".into(), author: me.public_key().to_hex() };
    assert_eq!(s.required(held()), []);
    assert_eq!(s.expire(Instant::now()), []);
    assert_eq!(s.expire(s.deadline().unwrap()), [Step::Refuse("id".into())]);
    assert_eq!(s.required(held()), [Step::Refuse("id".into())]);
}

#[tokio::test]
async fn dropped_connections_do_not_ask_forever() {
    let mut s = Session::default();
    for i in 0..=MAX_TRIES {
        s.reconnected();
        s.message(r#"["AUTH","c"]"#);
        let steps = s.required(Held { id: "id".into(), msg: "m".into(), author: "a".into() });
        assert_eq!(matches!(steps[0], Step::Sign { .. }), i < MAX_TRIES);
    }
}

/// A write relay outside the pool, reached over a connection for this post only.
#[tokio::test]
async fn logs_in_on_a_temporary_connection() {
    let (me, relay, pooled) = (Keys::generate(), Relay::new().await, Relay::new().await);
    let pool = pool(&me);
    let list = EventBuilder::new(Kind::RelayList, "").tag(Tag::parse(["r", &relay.url, "write"]).unwrap()).finalize(&me).unwrap();
    pool.store.ingest_own_event(&list.as_json()).unwrap();
    eventually(|| pool.store.relay_metadata(&me.public_key().to_hex()).is_some()).await;
    let mut elsewhere = connected(&pool, &pooled).await;
    let post = note(&me, "protected", true);
    publish(&pool, &post);
    let mut c = relay.accept().await;
    assert_eq!(c.event().await, json!(post));
    assert_eq!(c.event().await, json!(list));
    c.ok(&json!(post.id), false, REQUIRED).await;
    c.challenge("temporary").await;
    let auth = c.auth().await;
    check(&auth, &me, &relay.url, "temporary");
    assert_eq!(pool.take_undelivered(), 0);
    c.ok(&auth["id"], true, "").await;
    assert_eq!(c.event().await, json!(post));
    c.ok(&json!(post.id), true, "").await;
    eventually(|| pool.accepted_by(&post.id.to_hex()) == [relay.url.clone()]).await;
    assert_eq!(pool.take_undelivered(), 0);
    // refused there: known, since no other relay was asked
    let post = note(&me, "refused", true);
    publish(&pool, &post);
    let mut c = relay.accept().await;
    c.event().await;
    c.ok(&json!(post.id), false, "blocked: protected").await;
    eventually(|| pool.take_undelivered() == 1).await;
    elsewhere.quiet().await;
}

/// The same for an ordinary post: asked first, logged in on a second connection.
#[tokio::test]
async fn ordinary_post_logs_in_on_a_temporary_connection() {
    let (me, relay) = (Keys::generate(), Relay::new().await);
    let pool = pool(&me);
    let list = EventBuilder::new(Kind::RelayList, "").tag(Tag::parse(["r", &relay.url, "write"]).unwrap()).finalize(&me).unwrap();
    pool.store.ingest_own_event(&list.as_json()).unwrap();
    eventually(|| pool.store.relay_metadata(&me.public_key().to_hex()).is_some()).await;
    let post = note(&me, "ordinary", false);
    publish(&pool, &post);
    let mut c = relay.accept().await;
    c.challenge("first").await;
    assert_eq!(c.event().await, json!(post));
    c.ok(&json!(post.id), false, REQUIRED).await;
    let mut c = relay.accept().await;
    c.challenge("second").await;
    assert_eq!(c.event().await, json!(post));
    assert_eq!(c.event().await, json!(list));
    c.ok(&json!(post.id), false, REQUIRED).await;
    let auth = c.auth().await;
    check(&auth, &me, &relay.url, "second");
    c.ok(&auth["id"], true, "").await;
    assert_eq!(c.event().await, json!(post));
    c.ok(&json!(post.id), true, "").await;
    eventually(|| pool.accepted_by(&post.id.to_hex()) == [relay.url.clone()]).await;
}

const WAIT: Duration = Duration::from_secs(8);

/// Live, one-shot and page requests are all sent again after one login, and
/// those who wait for them get the answer.
#[tokio::test]
async fn reads_again_after_one_login() {
    let (me, relay) = (Keys::generate(), Relay::new().await);
    let pool = pool(&me);
    let mut c = connected(&pool, &relay).await;
    c.challenge("read").await;
    pool.subscribe("feed-home", &[json!({"kinds": [1]}).to_string()]);
    let live = c.asked().await;
    c.refuse(&live).await;
    let auth = c.asked().await;
    assert_eq!(auth[0], "AUTH");
    check(&auth[1], &me, &relay.url, "read");
    // asked while the login is on its way
    let (p, q) = (pool.clone(), pool.clone());
    let once = tokio::spawn(async move { p.query_eose(&[json!({"kinds": [0]}).to_string()], WAIT).await });
    let req = c.asked().await;
    c.refuse(&req).await;
    let page = tokio::spawn(async move { q.query_pages(&[json!({"kinds": [42]}).to_string()], WAIT).await });
    let req2 = c.asked().await;
    c.refuse(&req2).await;
    let post = note(&me, "at the same time", false);
    publish(&pool, &post);
    c.event().await;
    c.ok(&json!(post.id), false, REQUIRED).await;
    c.quiet().await;
    c.ok(&auth[1]["id"], true, "").await;
    assert_eq!(c.event().await, json!(post));
    let mut again = vec![c.asked().await, c.asked().await, c.asked().await];
    again.sort_by_key(|r| r[1].to_string());
    let mut want = vec![live.clone(), req.clone(), req2.clone()];
    want.sort_by_key(|r| r[1].to_string());
    assert_eq!(again, want);
    let found = note(&Keys::generate(), "found", false);
    for r in &want {
        c.send(json!(["EVENT", r[1], found])).await;
        c.send(json!(["EOSE", r[1]])).await;
    }
    assert_eq!(once.await.unwrap(), (1, Some(found.created_at.as_secs()), 1));
    let page = page.await.unwrap();
    assert!(page[0].complete && page[0].events.len() == 1);
    // the subscription is live: what comes later is stored
    let later = note(&Keys::generate(), "later", false);
    c.send(json!(["EVENT", "feed-home", later])).await;
    eventually(|| pool.store.has_note(&later.id.to_hex())).await;
    assert!(!pool.take_late_login());
}

/// Once per request, never after `restricted:`, and nobody is kept waiting.
#[tokio::test]
async fn refused_reads_are_given_up() {
    let (me, relay) = (Keys::generate(), Relay::new().await);
    let pool = pool(&me);
    let mut c = connected(&pool, &relay).await;
    c.challenge("a").await;
    let ask = |kind: u64| {
        let pool = pool.clone();
        tokio::spawn(async move { pool.query_pages(&[json!({"kinds": [kind]}).to_string()], Duration::from_secs(60)).await })
    };
    let page = ask(1);
    let req = c.asked().await;
    c.refuse(&req).await;
    let auth = c.asked().await;
    c.ok(&auth[1]["id"], true, "").await;
    assert_eq!(c.asked().await, req);
    c.refuse(&req).await;
    let a = timeout(WAIT, page).await.expect("not kept waiting").unwrap();
    assert!(a[0].ended && !a[0].complete);
    let page = ask(42);
    let req = c.asked().await;
    c.send(json!(["CLOSED", req[1], "restricted: not for you"])).await;
    let a = timeout(WAIT, page).await.expect("not kept waiting").unwrap();
    assert!(a[0].ended && !a[0].complete);
    c.quiet().await;
}

/// A refused login ends the waiting and is not asked for again by reading, not
/// even on the next connection.
#[tokio::test]
async fn failed_login_for_reading_is_not_repeated() {
    let (me, relay) = (Keys::generate(), Relay::new().await);
    let pool = pool(&me);
    let mut c = connected(&pool, &relay).await;
    c.challenge("a").await;
    let p = pool.clone();
    let once = tokio::spawn(async move { p.query_eose(&[json!({"kinds": [1]}).to_string()], Duration::from_secs(60)).await });
    let req = c.asked().await;
    c.refuse(&req).await;
    let auth = c.asked().await;
    c.ok(&auth[1]["id"], false, "restricted: not a member").await;
    assert_eq!(timeout(WAIT, once).await.expect("not kept waiting").unwrap(), (0, None, 0));
    pool.subscribe("feed-home", &[json!({"kinds": [1]}).to_string()]);
    drop(c);
    let mut c = relay.accept().await;
    c.challenge("b").await;
    let live = c.asked().await;
    c.refuse(&live).await;
    c.quiet().await;
}

/// Without a key that can sign: refused as before, and no waiting. A key that
/// comes later brings back what was refused.
#[tokio::test]
async fn reading_without_a_key() {
    let (me, relay) = (Keys::generate(), Relay::new().await);
    let pool = pool(&me);
    let mut c = {
        *pool.auth.keys.lock().unwrap() = Some(Signer::ReadOnly(me.public_key()));
        connected(&pool, &relay).await
    };
    c.challenge("a").await;
    pool.subscribe("feed-home", &[json!({"kinds": [1]}).to_string()]);
    let live = c.asked().await;
    c.refuse(&live).await;
    c.quiet().await;
    *pool.auth.keys.lock().unwrap() = None;
    let p = pool.clone();
    let page = tokio::spawn(async move { p.query_pages(&[json!({"kinds": [1]}).to_string()], Duration::from_secs(60)).await });
    let req = c.asked().await;
    c.refuse(&req).await;
    assert!(!timeout(WAIT, page).await.expect("not kept waiting").unwrap()[0].complete);
    c.quiet().await;
    *pool.auth.keys.lock().unwrap() = Some(Signer::Local(me.clone()));
    pool.subscribe("me", &[json!({"kinds": [0]}).to_string()]);
    let mine = c.asked().await;
    c.refuse(&mine).await;
    let auth = c.asked().await;
    assert!(!pool.take_late_login());
    c.ok(&auth[1]["id"], true, "").await;
    assert_eq!([c.asked().await, c.asked().await], [live, mine]);
    // the page had ended without this relay: the lists have to ask again
    eventually(|| pool.take_late_login()).await;
    assert!(!pool.take_late_login());
}

/// EOSE and then CLOSED is one answer: the other relay is still waited for.
#[tokio::test]
async fn closing_an_answered_request_does_not_count_twice() {
    let (me, one, two) = (Keys::generate(), Relay::new().await, Relay::new().await);
    let pool = pool(&me);
    pool.set_relays(&[one.url.clone(), two.url.clone()]);
    let (mut a, mut b) = (one.accept().await, two.accept().await);
    eventually(|| pool.statuses().iter().all(|s| s.state == ConnState::Connected)).await;
    let p = pool.clone();
    let once = tokio::spawn(async move { p.query_eose(&[json!({"kinds": [1]}).to_string()], Duration::from_secs(20)).await });
    let (ra, rb) = (a.asked().await, b.asked().await);
    a.send(json!(["EOSE", ra[1]])).await;
    a.refuse(&ra).await;
    a.quiet().await;
    let found = note(&Keys::generate(), "found", false);
    b.send(json!(["EVENT", rb[1], found])).await;
    b.send(json!(["EOSE", rb[1]])).await;
    assert_eq!(once.await.unwrap(), (1, Some(found.created_at.as_secs()), 2));
}

/// Polls go to relays of their own, drawings and songs to every relay we use:
/// the user is told about them as about notes.
#[tokio::test]
async fn protected_polls_drawings_and_songs_are_followed_too() {
    let (me, relay, own) = (Keys::generate(), Relay::new().await, Relay::new().await);
    let pool = pool(&me);
    let mut c = connected(&pool, &relay).await;
    let work = |kind: u16| EventBuilder::new(Kind::Custom(kind), "").tags([Tag::parse(["d", "x"]).unwrap(), Tag::parse(["-"]).unwrap()]).finalize(&me).unwrap();
    for kind in [31892, 30078] {
        let e = work(kind);
        publish(&pool, &e);
        assert_eq!(c.event().await, json!(e));
        assert_eq!(pool.take_undelivered(), 0);
        c.ok(&json!(e.id), false, "blocked: event marked as protected").await;
        eventually(|| pool.take_undelivered() == 1).await;
    }
    // the poll's own relay asks for a login and takes it
    let poll = work(1068);
    pool.publish_poll_response(&poll, &poll.as_json(), std::slice::from_ref(&own.url));
    assert_eq!(c.event().await, json!(poll));
    c.ok(&json!(poll.id), false, "blocked: event marked as protected").await;
    let mut o = own.accept().await;
    assert_eq!(o.event().await, json!(poll));
    o.ok(&json!(poll.id), false, REQUIRED).await;
    o.challenge("poll").await;
    let auth = o.auth().await;
    check(&auth, &me, &own.url, "poll");
    assert_eq!(pool.take_undelivered(), 0);
    o.ok(&auth["id"], true, "").await;
    assert_eq!(o.event().await, json!(poll));
    o.ok(&json!(poll.id), true, "").await;
    eventually(|| pool.accepted_by(&poll.id.to_hex()) == [own.url.clone()]).await;
    assert_eq!(pool.take_undelivered(), 0);
}
