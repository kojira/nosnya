use super::*;
use crate::{relay::ConnState, store::Store};
use nostr::prelude::*;
use serde_json::{json, Value};
use tokio::sync::mpsc;

#[test]
fn only_public_addresses() {
    for addr in ["127.0.0.1", "192.168.1.2", "100.64.0.1", "169.254.169.254", "10.0.0.1", "172.17.0.2", "0.0.0.0", "224.0.0.1", "::1", "::ffff:127.0.0.1", "fd11::1", "fe80::1", "64:ff9b::7f00:1", "2002:7f00:1::"] {
        assert!(!public_ip(addr.parse().unwrap()), "{addr}");
    }
    assert!(public_ip("1.1.1.1".parse().unwrap()));
    assert!(public_ip("2606:4700:4700::1111".parse().unwrap()));
}

struct Mock {
    url: String,
    messages: mpsc::UnboundedReceiver<Value>,
}
impl Mock {
    async fn start(lists: Vec<Event>) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/", listener.local_addr().unwrap());
        let (tx, messages) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let tx = tx.clone();
                let lists = lists.clone();
                tokio::spawn(async move {
                    let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
                    while let Some(Ok(Message::Text(t))) = ws.next().await {
                        let msg: Value = serde_json::from_str(&t).unwrap();
                        if msg[0] == "REQ" {
                            for list in &lists {
                                let response = json!(["EVENT", msg[1], list]);
                                ws.send(Message::text(response.to_string())).await.unwrap();
                            }
                            ws.send(Message::text(json!(["EOSE", msg[1]]).to_string())).await.unwrap();
                        } else if msg[0] == "EVENT" {
                            let ok = json!(["OK", msg[1]["id"], true, ""]);
                            let _ = ws.send(Message::text(ok.to_string())).await;
                        }
                        let _ = tx.send(msg);
                    }
                });
            }
        });
        Self { url, messages }
    }

    async fn next(&mut self, command: &str) -> Value {
        timeout(Duration::from_secs(5), async {
            loop {
                let v = self.messages.recv().await.unwrap();
                if v[0] == command { break v; }
                assert_eq!(v[0], "CLOSE");
            }
        }).await.unwrap()
    }
}

fn pool() -> Arc<RelayPool> {
    let dir = std::env::temp_dir().join(format!("nosnya-route-{}", Keys::generate().public_key()));
    let store = Store::open(dir.to_str().unwrap(), 64 << 20).unwrap();
    Arc::new(RelayPool::new(tokio::runtime::Handle::current(), Arc::new(store), Arc::new(|| {})))
}

async fn connect(pool: &RelayPool, urls: &[String]) {
    pool.set_relays(urls);
    timeout(Duration::from_secs(4), async {
        while pool.statuses().iter().any(|s| s.state != ConnState::Connected) { sleep(Duration::from_millis(10)).await; }
    }).await.unwrap();
}

#[tokio::test]
async fn disjoint_reply_routes_cache_and_deduplicate() {
    let pool = pool();
    let me = Keys::generate();
    let recipients = [Keys::generate(), Keys::generate()];
    let mut inbox = Mock::start(vec![]).await;
    let mut reader = Mock::start(vec![]).await;
    let lists = recipients.iter().map(|k| EventBuilder::new(Kind::RelayList, "")
        .tag(Tag::parse(["r", &inbox.url, "read"]).unwrap())
        .tag(Tag::parse(["r", inbox.url.trim_end_matches('/')]).unwrap())
        .tag(Tag::parse(["r", &reader.url, "write"]).unwrap())
        .finalize(k).unwrap()).collect();
    let mut writer = Mock::start(lists).await;
    let ours = EventBuilder::new(Kind::RelayList, "")
        .tag(Tag::parse(["r", &reader.url, "read"]).unwrap())
        .tag(Tag::parse(["r", &writer.url, "write"]).unwrap())
        .finalize(&me).unwrap();
    pool.store.ingest_own_event(&ours.as_json()).unwrap();
    let urls = [writer.url.clone(), reader.url.clone()];
    connect(&pool, &urls).await;
    for kind in [Kind::TextNote, Kind::ChannelMessage] {
        let mut builder = EventBuilder::new(kind, "reply");
        for k in &recipients { builder = builder.tag(Tag::public_key(k.public_key())); }
        let post = builder.finalize(&me).unwrap();
        assert_eq!(pool.publish_signed(&post, &post.as_json()), vec![writer.url.clone()]);
        assert_eq!(writer.next("EVENT").await[1], json!(post));
        assert_eq!(writer.next("EVENT").await[1], json!(ours));
        if kind == Kind::TextNote {
            let req = writer.next("REQ").await;
            assert_eq!(req[2]["authors"].as_array().unwrap().len(), 2);
            assert_eq!(req[2]["kinds"], json!([10002]));
            reader.next("REQ").await;
        }
        assert_eq!(inbox.next("EVENT").await[1], json!(post));
        assert_eq!(inbox.next("EVENT").await[1], json!(ours));
    }
    assert_eq!(pool.urls().len(), 2);
    sleep(Duration::from_millis(100)).await;
    for relay in [&mut inbox, &mut reader, &mut writer] {
        while let Ok(v) = relay.messages.try_recv() { assert_eq!(v[0], "CLOSE"); }
    }
}

#[tokio::test]
async fn fallback_and_offline_replay_only_to_writer() {
    let pool = pool();
    let me = Keys::generate();
    let mut reader = Mock::start(vec![]).await;
    let mut writer = Mock::start(vec![]).await;
    let urls = [writer.url.clone(), reader.url.clone()];
    connect(&pool, &urls).await;
    let post = EventBuilder::new(Kind::TextNote, "fallback").finalize(&me).unwrap();
    assert_eq!(pool.publish_signed(&post, &post.as_json()).len(), 2);
    for relay in [&mut reader, &mut writer] { assert_eq!(relay.next("EVENT").await[1], json!(post)); }
    let ours = EventBuilder::new(Kind::RelayList, "")
        .tag(Tag::parse(["r", &reader.url, "read"]).unwrap())
        .tag(Tag::parse(["r", &writer.url]).unwrap()).finalize(&me).unwrap();
    pool.store.ingest_own_event(&ours.as_json()).unwrap();
    let reply = EventBuilder::new(Kind::ChannelMessage, "missing list").tag(Tag::public_key(Keys::generate().public_key())).finalize(&me).unwrap();
    pool.publish_signed(&reply, &reply.as_json());
    assert_eq!(writer.next("EVENT").await[1], json!(reply));
    assert_eq!(writer.next("EVENT").await[1], json!(ours));
    reader.next("REQ").await;
    writer.next("REQ").await;
    sleep(Duration::from_millis(100)).await;
    // Force a new connection after queueing without starting any sockets.
    pool.set_relays(&[]);
    let queued = EventBuilder::new(Kind::TextNote, "replay").finalize(&me).unwrap();
    pool.set_relays(&urls);
    assert!(pool.publish_signed(&queued, &queued.as_json()).is_empty());
    assert_eq!(writer.next("EVENT").await[1], json!(queued));
    sleep(Duration::from_millis(100)).await;
    while let Ok(v) = reader.messages.try_recv() { assert_eq!(v[0], "CLOSE"); }
}

#[tokio::test]
async fn poll_response_goes_to_write_and_poll_relays() {
    let pool = pool();
    let me = Keys::generate();
    let mut reader = Mock::start(vec![]).await;
    let mut writer = Mock::start(vec![]).await;
    let mut poll_relay = Mock::start(vec![]).await;
    let ours = EventBuilder::new(Kind::RelayList, "")
        .tag(Tag::parse(["r", &reader.url, "read"]).unwrap())
        .tag(Tag::parse(["r", &writer.url, "write"]).unwrap())
        .finalize(&me).unwrap();
    pool.store.ingest_own_event(&ours.as_json()).unwrap();
    connect(&pool, &[writer.url.clone(), reader.url.clone()]).await;
    let vote = EventBuilder::new(Kind::PollResponse, "").tag(Tag::parse(["response", "a"]).unwrap()).finalize(&me).unwrap();
    assert_eq!(pool.publish_poll_response(&vote, &vote.as_json(), &[poll_relay.url.clone(), "https://no.example".into()]), vec![writer.url.clone()]);
    assert_eq!(writer.next("EVENT").await[1], json!(vote));
    assert_eq!(poll_relay.next("EVENT").await[1], json!(vote));
    sleep(Duration::from_millis(100)).await;
    while let Ok(v) = reader.messages.try_recv() { assert_eq!(v[0], "CLOSE"); }
}

#[tokio::test]
async fn unsent_follows_a_change_of_relays() {
    let pool = pool();
    let me = Keys::generate();
    let mut writer = Mock::start(vec![]).await;
    let mut other = Mock::start(vec![]).await;
    // nothing answers there
    let dead = "ws://127.0.0.1:1/".to_string();
    pool.set_relays(std::slice::from_ref(&dead));
    let plain = EventBuilder::new(Kind::TextNote, "no list").finalize(&me).unwrap();
    pool.publish_signed(&plain, &plain.as_json());
    let ours = EventBuilder::new(Kind::RelayList, "")
        .tag(Tag::parse(["r", &writer.url, "write"]).unwrap()).finalize(&me).unwrap();
    pool.store.ingest_own_event(&ours.as_json()).unwrap();
    // in the pool but not connected yet, then left at once
    pool.set_relays(&[dead, writer.url.clone()]);
    let listed = EventBuilder::new(Kind::TextNote, "with a list").finalize(&me).unwrap();
    pool.publish_signed(&listed, &listed.as_json());
    pool.set_relays(std::slice::from_ref(&other.url));
    pool.carry_unsent();
    assert_eq!(other.next("EVENT").await[1], json!(plain));
    assert_eq!(writer.next("EVENT").await[1], json!(listed));
    timeout(Duration::from_secs(5), async {
        while pool.unsent() > 0 { sleep(Duration::from_millis(10)).await; }
    }).await.unwrap();
    while let Ok(v) = other.messages.try_recv() { assert_ne!(v[0], "EVENT"); }
}

#[tokio::test]
async fn leaving_a_relay_that_is_still_connecting_closes_it() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let pool = pool();
    pool.set_relays(&[format!("ws://{}/", listener.local_addr().unwrap())]);
    // takes the connection, never answers the handshake
    let (mut tcp, _) = listener.accept().await.unwrap();
    pool.set_relays(&[]);
    // well before the pool's own connect timeout (10 s)
    timeout(Duration::from_secs(5), async {
        let mut buf = [0; 1024];
        while tokio::io::AsyncReadExt::read(&mut tcp, &mut buf).await.is_ok_and(|n| n > 0) {}
    }).await.unwrap();
}

#[tokio::test]
async fn a_pin_list_goes_to_the_owners_write_relays_only() {
    let pool = pool();
    let (me, named) = (Keys::generate(), Keys::generate());
    let mut writer = Mock::start(vec![]).await;
    let mut reader = Mock::start(vec![]).await;
    let mut inbox = Mock::start(vec![]).await;
    let ours = EventBuilder::new(Kind::RelayList, "")
        .tag(Tag::parse(["r", &reader.url, "read"]).unwrap())
        .tag(Tag::parse(["r", &writer.url, "write"]).unwrap())
        .finalize(&me).unwrap();
    let theirs = EventBuilder::new(Kind::RelayList, "").tag(Tag::parse(["r", &inbox.url, "read"]).unwrap()).finalize(&named).unwrap();
    for list in [&ours, &theirs] { pool.store.ingest_own_event(&list.as_json()).unwrap(); }
    // the write relay is outside the pool
    connect(&pool, std::slice::from_ref(&reader.url)).await;
    let pins = EventBuilder::new(Kind::from(10001), "").tag(Tag::public_key(named.public_key())).finalize(&me).unwrap();
    pool.publish_signed(&pins, &pins.as_json());
    assert_eq!(writer.next("EVENT").await[1], json!(pins));
    sleep(Duration::from_millis(100)).await;
    for relay in [&mut reader, &mut inbox] {
        while let Ok(v) = relay.messages.try_recv() { assert_ne!(v[0], "EVENT"); }
    }
}
