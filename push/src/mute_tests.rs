use super::*;
use nostr::prelude::{EventBuilder, FinalizeEvent, Kind, Tag};
use serde_json::{json, Value};

const PROMO: &str = "NEW YEAR GAME — WIN ETH! Join now https://example.com/play";

struct Phone {
    app: App,
    rx: mpsc::Receiver<delivery::Job>,
    dev: Keys,
    user: Keys,
    seq: u64,
}
impl Phone {
    /// Registers with `extra` merged into the settings.
    fn new(extra: Value) -> Self {
        let (queue, rx) = mpsc::channel(256);
        let app = App::new(
            Connection::open_in_memory().unwrap(),
            Keys::generate(),
            queue,
        )
        .unwrap();
        let mut phone = Self {
            app,
            rx,
            dev: Keys::generate(),
            user: Keys::generate(),
            seq: 0,
        };
        assert!(phone.register(extra));
        phone
    }
    fn send(&self, body: &str, challenge: Option<String>) -> Option<String> {
        let service = self.app.keys.public_key();
        let revision = digest(service, self.dev.public_key(), body);
        let proof = EventBuilder::new(Kind::Custom(REQUEST), revision)
            .finalize(&self.user)
            .unwrap();
        let request = Request {
            body: body.into(),
            proof: Some(proof.as_json()),
            challenge,
        };
        let event = seal(&self.dev, service, REQUEST, &request).unwrap();
        let reply = self.app.control(&event)?;
        Some(open::<Ack>(&self.dev, &reply, RESPONSE)?.status)
    }
    fn register(&mut self, extra: Value) -> bool {
        self.seq += 1;
        let mut settings =
            json!({"token":hash("token"),"session":hash("session"),"language":"ja","channels":[]});
        for (k, v) in extra.as_object().unwrap() {
            settings[k] = v.clone();
        }
        let body = json!({"seq":self.seq,"nonce":hash(self.seq.to_string()),"settings":settings})
            .to_string();
        let mut status = self.send(&body, None);
        if status.as_deref() == Some("pending") {
            let code = self.rx.try_recv().unwrap().verification.unwrap().1;
            status = self.send(&body, Some(code));
        }
        status.as_deref() == Some("ok")
    }
    fn revoke(&mut self) {
        self.seq += 1;
        let body = json!({"seq":self.seq,"nonce":hash("bye")}).to_string();
        assert_eq!(self.send(&body, None).as_deref(), Some("ok"));
    }
    fn me(&self) -> String {
        self.user.public_key().to_hex()
    }
    fn follow(&self, people: &[&Keys]) {
        let list = EventBuilder::new(Kind::ContactList, "")
            .tags(people.iter().map(|k| Tag::public_key(k.public_key())))
            .finalize(&self.user)
            .unwrap();
        self.app.receive(list).unwrap();
    }
    fn count(&self, sql: &str) -> i64 {
        let db = self.app.db.lock().unwrap();
        db.query_row(sql, [], |r| r.get(0)).unwrap()
    }
    /// (unread total, inbox rows)
    fn counted(&self) -> (i64, i64) {
        (
            self.count("SELECT total FROM badge"),
            self.count("SELECT count(*) FROM inbox"),
        )
    }
    fn notifies(&self, event: Event) -> bool {
        self.app.receive(event).unwrap() == 1
    }
}
fn event(k: &Keys, kind: u16, text: &str, tags: &[&[&str]]) -> Event {
    EventBuilder::new(Kind::from(kind), text)
        .tags(tags.iter().map(|t| Tag::parse(t.iter().copied()).unwrap()))
        .finalize(k)
        .unwrap()
}

#[test]
fn muted_words_stop_every_reason_and_are_not_counted() {
    let author = Keys::generate();
    let room = hash("room");
    let reasons = json!({"channels":[room],"keywords":{"eth":false},"authors":{author.public_key().to_hex():3}});
    let mut phone = Phone::new(reasons.clone());
    let me = phone.me();
    let other = Keys::generate();
    let root = hash("root");
    // `n` keeps the ids apart
    let posts = |n: &str| {
        let text = format!("{PROMO} {n}");
        [
            event(
                &other,
                1,
                &text.replace("ETH", "it"),
                &[&["e", &root], &["p", &me]],
            ),
            event(&other, 1, &text.replace("ETH", "it"), &[&["p", &me]]),
            event(
                &other,
                42,
                &text.replace("ETH", "it"),
                &[&["e", &room, "", "root"]],
            ),
            event(&author, 1, &text.replace("ETH", "it"), &[]),
            event(&other, 1, &text, &[]),
        ]
    };
    for post in posts("before") {
        assert!(phone.notifies(post));
    }
    assert_eq!(phone.counted(), (5, 1));
    let mut muted = reasons;
    muted["muted_words"] = json!(["new year game"]);
    assert!(phone.register(muted));
    for post in posts("after") {
        assert!(!phone.notifies(post));
    }
    assert_eq!(phone.counted(), (5, 1));
    assert!(phone.notifies(event(&other, 1, "happy new year", &[&["p", &me]])));
}

#[test]
fn muted_words_match_like_the_app() {
    let phone = Phone::new(json!({"muted_words":["懸賞","airdrop","été"]}));
    let me = phone.me();
    let k = Keys::generate();
    for (text, shown) in [
        ("年末の懸賞です", false),
        ("Free AIRDROPS", false),
        ("L'ÉTÉ", false),
        ("こんにちは", true),
    ] {
        assert_eq!(phone.notifies(event(&k, 1, text, &[&["p", &me]])), shown);
    }
}

#[test]
fn reactions_and_reposts_follow_the_notification_screen() {
    let muted = Keys::generate();
    let prefix = muted_prefix(&muted.public_key().to_hex()).to_owned();
    let phone = Phone::new(
        json!({"muted_words":["spoiler","🎰"],"muted_prefixes":[prefix],"hide_stranger_links":true}),
    );
    let me = phone.me();
    phone.follow(&[]);
    let k = Keys::generate();
    let linked = |kind, text: &str, id: &str| event(&k, kind, text, &[&["e", id], &["p", &me]]);
    let root = hash("root");
    assert!(phone.notifies(linked(7, "+", &root)));
    assert!(!phone.notifies(linked(7, "🎰", &root)));
    assert!(phone.notifies(linked(6, "", &root)));
    for (author, text, shown) in [
        (&phone.user, "my https://example.com post", true),
        (&phone.user, "a \"SPOILER\"", false),
        (&muted, "hello", false),
    ] {
        let original = event(author, 1, text, &[]);
        let repost = linked(6, &original.as_json(), &original.id.to_hex());
        assert_eq!(phone.notifies(repost), shown, "{text}");
    }
}

#[test]
fn links_from_strangers_need_the_setting_and_the_follow_list() {
    let friend = Keys::generate();
    let stranger = Keys::generate();
    let mut phone = Phone::new(json!({"hide_stranger_links":true,"keywords":{"eth":false}}));
    let me = phone.me();
    let root = hash("root");
    assert!(phone.app.subscriptions().unwrap()[1].contains(&me));
    let promo = |k: &Keys, n: &str| event(k, 1, &format!("{PROMO} {n}"), &[&["p", &me]]);
    // The list has not arrived: nobody is lost.
    assert!(phone.notifies(promo(&stranger, "no list")));
    phone.follow(&[&friend]);
    let before = phone.counted();
    assert!(!phone.notifies(promo(&stranger, "mention")));
    // A keyword match in a reply to someone else is hidden in the app as well.
    let reply = event(&stranger, 1, PROMO, &[&["e", &root]]);
    assert!(!phone.notifies(reply));
    assert_eq!(phone.counted(), before);
    assert!(phone.notifies(promo(&friend, "friend")));
    assert!(phone.notifies(event(&stranger, 1, "nice", &[&["p", &me]])));
    // Not a reply or mention: the keyword still finds it.
    assert!(phone.notifies(event(&stranger, 1, PROMO, &[])));
    // Following them later is enough.
    let list = EventBuilder::new(Kind::ContactList, "")
        .tag(Tag::public_key(stranger.public_key()))
        .custom_created_at(nostr::prelude::Timestamp::from(phone.app.clock.now() + 5))
        .finalize(&phone.user)
        .unwrap();
    phone.app.receive(list).unwrap();
    assert!(phone.notifies(promo(&stranger, "followed")));
    assert!(!phone.notifies(promo(&friend, "unfollowed")));
    // Off, as sent by the app and by older apps: no list is read any more.
    assert!(phone.register(json!({})));
    assert!(phone.notifies(promo(&friend, "off")));
    let requests = phone.app.subscriptions().unwrap().join("");
    assert!(!requests.contains(r#""kinds":[3]"#));
    assert!(phone.app.follows.lock().unwrap().is_empty());
}

#[test]
fn muted_words_are_bounded_replaced_and_removed() {
    let words = "SELECT count(*) FROM muted_word";
    let mut phone = Phone::new(json!({"muted_words":["one","two"],"hide_stranger_links":true}));
    assert_eq!(phone.count(words), 2);
    let requests = phone.app.subscriptions().unwrap().join("");
    assert!(!requests.contains("one") && !requests.contains("two"));
    for bad in [
        json!([""]),
        json!(["x".repeat(MUTED_WORD_LEN + 1)]),
        json!(vec!["x"; MUTED_WORDS_MAX + 1]),
    ] {
        assert!(!phone.register(json!({"muted_words":bad})));
    }
    assert_eq!(phone.count(words), 2);
    assert!(phone.register(json!({"muted_words":["three"]})));
    assert_eq!(phone.count(words), 1);
    // Another account on the same phone.
    phone.user = Keys::generate();
    let db = phone.app.db.clone();
    db.lock()
        .unwrap()
        .execute("DELETE FROM cooldown", [])
        .unwrap();
    assert!(phone.register(json!({})));
    assert_eq!(phone.count(words), 0);
    assert!(phone.register(json!({"muted_words":["four"],"hide_stranger_links":true})));
    phone.revoke();
    assert_eq!(phone.count(words), 0);
    assert_eq!(phone.count("SELECT count(*) FROM topic"), 0);
}
