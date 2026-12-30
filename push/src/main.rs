//! Outbound relay subscriptions, APNs and Web Push only. No inbound server.
mod alarm;
mod clock;
mod delivery;
mod envelope;
mod keywords;
mod media;
#[path = "../../core/src/mute_rules.rs"]
mod mute_rules;
#[cfg(test)]
mod mute_tests;
mod mutes;
// The app also uses the device-clock versions of open and seal.
#[cfg(test)]
mod clock_tests;
#[allow(dead_code)]
#[path = "../../core/src/push_wire.rs"]
mod push_wire;
mod relay;
#[cfg(test)]
mod tests;
#[cfg(test)]
#[path = "../../core/src/push_exchange.rs"]
mod transport;
mod web_push;
#[cfg(test)]
mod web_push_tests;
use base64::{engine::general_purpose::STANDARD, Engine};
use nostr::prelude::Event;
use nostr::prelude::Keys;
use push_wire::*;
use reqwest::StatusCode;
use rusqlite::OptionalExtension;
use rusqlite::{params, Connection};

use sha2::{Digest, Sha256};
use std::{
    env,
    sync::{Arc, Mutex},
};
use tokio::sync::{mpsc, watch};

// The monitoring set is server policy, independent of user NIP-65 routing.
const TEST_RELAYS: [&str; 3] = [
    "ws://127.0.0.1:17881/",
    "ws://127.0.0.1:17882/",
    "ws://127.0.0.1:17883/",
];

/// Posts are current for two minutes either way. The future side keeps them
/// arriving when this clock is slow and could not be corrected.
const WINDOW: u64 = 120;

fn hash(data: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(data))
}
/// The key prefix devices list in `muted_prefixes`.
fn muted_prefix(pubkey: &str) -> &str {
    &pubkey[..MUTED_PREFIX_LEN]
}
fn apns_token(s: &str) -> bool {
    (32..=512).contains(&s.len()) && s.len().is_multiple_of(2) && hex::decode(s).is_ok()
}
fn id(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

#[derive(Clone)]
struct App {
    clock: clock::Clock,
    db: Arc<Mutex<Connection>>,
    keys: Keys,
    profiles: Arc<Mutex<media::Profiles>>,
    lookups: tokio::sync::broadcast::Sender<String>,
    follows: keywords::Contacts,
    changed: watch::Sender<u64>,
    queue: mpsc::Sender<delivery::Job>,
    /// Without a VAPID key Android registrations are refused, not kept unserved.
    web_push: Option<web_push::Policy>,
}
impl App {
    fn new(
        db: Connection,
        keys: Keys,
        queue: mpsc::Sender<delivery::Job>,
    ) -> rusqlite::Result<Self> {
        db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA secure_delete=ON;
 CREATE TABLE IF NOT EXISTS device(key TEXT PRIMARY KEY,token TEXT UNIQUE NOT NULL,owner TEXT NOT NULL,lang TEXT NOT NULL,since INTEGER NOT NULL,revision TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS topic(target TEXT,key TEXT REFERENCES device ON DELETE CASCADE,PRIMARY KEY(target,key));
 CREATE INDEX IF NOT EXISTS by_key ON topic(key);
 CREATE TABLE IF NOT EXISTS cursor(key TEXT PRIMARY KEY,seq INTEGER NOT NULL,digest TEXT NOT NULL,challenge TEXT,expires INTEGER NOT NULL);
 CREATE TABLE IF NOT EXISTS cooldown(token_hash TEXT PRIMARY KEY,until INTEGER NOT NULL);
 CREATE TABLE IF NOT EXISTS seen(id TEXT PRIMARY KEY,expires INTEGER);
 CREATE TABLE IF NOT EXISTS badge(key TEXT PRIMARY KEY REFERENCES device ON DELETE CASCADE,session TEXT NOT NULL,through_ms INTEGER NOT NULL DEFAULT 0,total INTEGER NOT NULL DEFAULT 0);
 CREATE TABLE IF NOT EXISTS unread(key TEXT REFERENCES badge ON DELETE CASCADE,at_ms INTEGER,n INTEGER NOT NULL,PRIMARY KEY(key,at_ms));
 CREATE TABLE IF NOT EXISTS keyword(key TEXT REFERENCES device ON DELETE CASCADE,word TEXT,limited INTEGER,started INTEGER,PRIMARY KEY(key,word));
 CREATE TABLE IF NOT EXISTS inbox(key TEXT REFERENCES device ON DELETE CASCADE,id TEXT,created INTEGER,PRIMARY KEY(key,id));
 CREATE TABLE IF NOT EXISTS muted(key TEXT REFERENCES device ON DELETE CASCADE,prefix TEXT,PRIMARY KEY(key,prefix));
 CREATE TABLE IF NOT EXISTS muted_word(key TEXT REFERENCES device ON DELETE CASCADE,word TEXT,PRIMARY KEY(key,word));
 CREATE TABLE IF NOT EXISTS web_push(key TEXT PRIMARY KEY REFERENCES device ON DELETE CASCADE,endpoint TEXT NOT NULL,p256dh TEXT NOT NULL,auth TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS clock_alert(one INTEGER PRIMARY KEY CHECK(one=1),behind INTEGER NOT NULL,at INTEGER NOT NULL);
 CREATE INDEX IF NOT EXISTS seen_expiry ON seen(expires);")?;
        let clock = clock::Clock::default();
        Ok(Self {
            db: Arc::new(Mutex::new(db)),
            keys,
            follows: Default::default(),
            profiles: Arc::new(Mutex::new(media::Profiles::new(clock.clone()))),
            clock,
            lookups: tokio::sync::broadcast::channel(512).0,
            changed: watch::channel(0).0,
            queue,
            web_push: None,
        })
    }
    fn notify(&self) {
        self.changed.send_modify(|x| *x = x.wrapping_add(1));
    }
    /// The device key proves installation continuity even after account logout.
    /// The nested signature proves account ownership without exposing APNs data to a remote signer.
    fn control(&self, event: &Event) -> Option<Event> {
        let r = envelope::open::<Request>(&self.keys, event, REQUEST, self.clock.now())?;
        let change: Change = serde_json::from_str(&r.body).ok()?;
        if !id(&change.nonce) || change.seq == 0 || change.seq > i64::MAX as u64 {
            return None;
        }
        let key = hash(event.pubkey.to_hex());
        let revision = digest(self.keys.public_key(), event.pubkey, &r.body);
        if let Some(inbox) = change.inbox {
            if change.settings.is_some() || change.read.is_some() {
                return None;
            }
            let ids = self.inbox(&key, inbox).ok()??;
            return envelope::seal(
                &self.keys,
                event.pubkey,
                RESPONSE,
                self.clock.now(),
                &Ack {
                    event: event.id.to_hex(),
                    revision,
                    status: "ok".into(),
                    ids: Some(ids),
                },
            );
        }
        let owner = if let Some(ref settings) = change.settings {
            if settings.session.as_ref().is_some_and(|s| !id(s))
                || !match &settings.web_push {
                    Some(to) => {
                        settings.token.is_empty() && self.web_push.is_some_and(|p| p.accepts(to))
                    }
                    None => apns_token(&settings.token),
                }
                || settings.keywords.len() > 3
                || (!settings.keywords.is_empty() && settings.session.is_none())
                || settings.keywords.keys().any(|s| {
                    s.is_empty()
                        || s.len() > 192
                        || s.trim() != s
                        || s.chars().any(char::is_control)
                })
                || settings.authors.len() > 128
                || (!settings.authors.is_empty() && settings.session.is_none())
                || settings
                    .authors
                    .iter()
                    .any(|(k, flags)| !id(k) || *flags > 3)
                || settings.muted_prefixes.len() > MUTED_MAX
                || settings.muted_prefixes.iter().any(|p| {
                    p.len() != MUTED_PREFIX_LEN
                        || !p
                            .bytes()
                            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                })
                || settings.muted_words.len() > MUTED_WORDS_MAX
                || settings
                    .muted_words
                    .iter()
                    .any(|w| w.is_empty() || w.len() > MUTED_WORD_LEN)
                || settings.channels.len() > 256
                || !settings.channels.iter().all(|s| id(s))
                || !matches!(settings.language.as_str(), "ja" | "en")
            {
                return None;
            }
            let proof = Event::from_json(r.proof?).ok()?;
            if !envelope::fresh(&proof, REQUEST, self.clock.now())
                || !proof.tags.is_empty()
                || proof.content != revision
            {
                return None;
            }
            Some(proof.pubkey.to_hex())
        } else {
            None
        };
        let status = self
            .apply(&key, &revision, change, owner, r.challenge)
            .ok()??;
        envelope::seal(
            &self.keys,
            event.pubkey,
            RESPONSE,
            self.clock.now(),
            &Ack {
                event: event.id.to_hex(),
                revision,
                status: status.to_owned(),
                ids: None,
            },
        )
    }
    fn apply(
        &self,
        key: &str,
        revision: &str,
        change: Change,
        owner: Option<String>,
        answer: Option<String>,
    ) -> rusqlite::Result<Option<&'static str>> {
        let t = self.clock.now();
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        // Installation-authenticated read receipts are independent of registration sequence.
        // A lost reply can be retried without clearing messages received since the tap.
        if let Some(read) = change.read {
            if change.settings.is_some()
                || !id(&read.session)
                || read.through_ms > self.clock.millis() + 60_000
            {
                return Ok(None);
            }
            let through = read.through_ms.min(self.clock.millis());
            if tx.execute("UPDATE badge SET through_ms=max(through_ms,?1),total=total-(SELECT coalesce(sum(n),0) FROM unread WHERE key=?2 AND at_ms<=?1) WHERE key=?2 AND session=?3", params![through,key,read.session])? != 1 { return Ok(None); }
            tx.execute(
                "DELETE FROM unread WHERE key=? AND at_ms<=?",
                params![key, through],
            )?;
            tx.commit()?;
            return Ok(Some("ok"));
        }
        let cursor = tx
            .query_row(
                "SELECT seq,digest,challenge,expires FROM cursor WHERE key=?",
                [key],
                |r| {
                    Ok((
                        r.get::<_, u64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, u64>(3)?,
                    ))
                },
            )
            .optional()?;
        let mut verified = false;
        if let Some((seq, prior, challenge, expires)) = cursor {
            if seq > change.seq || (seq == change.seq && prior != revision) {
                return Ok(None);
            }
            if seq == change.seq {
                if let Some(code) = challenge {
                    if expires >= t {
                        if answer.as_ref().is_none_or(|a| hash(a) != code) {
                            return Ok(Some("pending"));
                        }
                        verified = true;
                    }
                } else {
                    // Lost ACK: never reapply an edit or resurrect a removed device.
                    let active = tx
                        .prepare("SELECT 1 FROM device WHERE key=? AND revision=?")?
                        .exists(params![key, revision])?;
                    return Ok((active == change.settings.is_some()).then_some("ok"));
                }
            }
        }
        let seq = change.seq;
        if let (Some(settings), Some(owner)) = (change.settings, owner) {
            let (token, route) = match settings.web_push {
                Some(to) => (
                    format!("{}{}", web_push::PLACEHOLDER, hash(&to.endpoint)),
                    delivery::Route::WebPush(to),
                ),
                None => {
                    let token = settings.token.to_ascii_lowercase();
                    (token.clone(), delivery::Route::Apns(token))
                }
            };
            if !verified
                && !tx
                    .prepare("SELECT 1 FROM device WHERE key=? AND token=? AND owner=?")?
                    .exists(params![key, token, owner])?
            {
                use ring::rand::SecureRandom;
                let mut random = [0; 32];
                if ring::rand::SystemRandom::new().fill(&mut random).is_err() {
                    return Ok(None);
                }
                let code = hex::encode(random);
                let Ok(slot) = self.queue.try_reserve() else {
                    return Ok(None);
                };
                tx.execute("DELETE FROM cooldown WHERE until<=?", [t])?;
                if tx.execute(
                    "INSERT OR IGNORE INTO cooldown VALUES(?,?)",
                    params![hash(&token), t + 15],
                )? == 0
                {
                    return Ok(None);
                }
                tx.execute(
                    "INSERT OR REPLACE INTO cursor VALUES(?,?,?,?,?)",
                    params![key, seq, revision, hash(&code), t + 60],
                )?;
                tx.commit()?;
                slot.send(delivery::Job {
                    key: key.into(),
                    revision: revision.into(),
                    event: change.nonce,
                    channel: None,
                    reactor: None,
                    media: None,
                    preview: delivery::Preview::Generic,
                    received: 0,
                    verification: Some((route, code)),
                });
                return Ok(Some("pending"));
            }
            // A successful challenge also permits a reinstalled app to reclaim its token.
            tx.execute(
                "DELETE FROM device WHERE (key=?1 AND owner<>?3) OR (key<>?1 AND token=?2)",
                params![key, token, owner],
            )?;
            tx.execute(
                "INSERT INTO device VALUES(?,?,?,?,?,?) ON CONFLICT(key) DO UPDATE SET token=excluded.token,lang=excluded.lang,revision=excluded.revision",
                params![key, token, owner, settings.language, t, revision],
            )?;
            tx.execute("DELETE FROM web_push WHERE key=?", [key])?;
            if let delivery::Route::WebPush(to) = &route {
                tx.execute(
                    "INSERT INTO web_push VALUES(?,?,?,?)",
                    params![key, to.endpoint, to.p256dh, to.auth],
                )?;
            }
            tx.execute("DELETE FROM topic WHERE key=?", [key])?;
            tx.execute("DELETE FROM muted WHERE key=?", [key])?;
            for prefix in &settings.muted_prefixes {
                tx.execute(
                    "INSERT OR IGNORE INTO muted VALUES(?,?)",
                    params![key, prefix],
                )?;
            }
            tx.execute("DELETE FROM muted_word WHERE key=?", [key])?;
            for word in &settings.muted_words {
                tx.execute(
                    "INSERT OR IGNORE INTO muted_word VALUES(?,?)",
                    params![key, word],
                )?;
            }
            if settings.hide_stranger_links {
                tx.execute("INSERT INTO topic VALUES(?,?)", params![mutes::LINKS, key])?;
            }
            tx.execute(
                "DELETE FROM badge WHERE key=? AND session IS NOT ?",
                params![key, settings.session],
            )?;
            if let Some(ref session) = settings.session {
                tx.execute(
                    "INSERT OR IGNORE INTO badge(key,session) VALUES(?,?)",
                    params![key, session],
                )?;
            }
            if !keywords::replace(&tx, key, &owner, settings.keywords, t)? {
                return Ok(None);
            }
            if settings.images && settings.session.is_some() {
                tx.execute("INSERT INTO topic VALUES('images',?)", [key])?;
            }
            for (author, flags) in settings.authors {
                for (prefix, required) in [("a", 0), ("r", 1), ("c", 2)] {
                    if required == 0 || flags & required != 0 {
                        tx.execute(
                            "INSERT INTO topic VALUES(?,?)",
                            params![format!("{prefix}{author}"), key],
                        )?;
                    }
                }
            }
            for target in std::iter::once(format!("p{owner}"))
                .chain(settings.channels.into_iter().map(|s| format!("e{s}")))
            {
                tx.execute(
                    "INSERT OR IGNORE INTO topic VALUES(?,?)",
                    params![target, key],
                )?;
            }
        } else {
            tx.execute("DELETE FROM device WHERE key=?", [key])?;
        }
        tx.execute(
            "INSERT OR REPLACE INTO cursor VALUES(?,?,?,NULL,0)",
            params![key, seq, revision],
        )?;
        tx.commit()?;
        self.notify();
        Ok(Some("ok"))
    }
}
#[tokio::main]
async fn main() {
    if env::args().nth(1).as_deref() == Some("--check-clock") {
        std::process::exit(i32::from(!clock::check().await));
    }
    let secret = std::fs::read_to_string(env::var("PUSH_KEY_FILE").expect("set PUSH_KEY_FILE"))
        .expect("cannot read service key");
    let keys = Keys::parse(secret.trim()).unwrap_or_else(|_| panic!("invalid service key"));
    let delivery = delivery::Destination::configured().expect("invalid APNs configuration");
    let (queue, rx) = mpsc::channel(4096);
    let mut app = App::new(
        Connection::open("registrations.sqlite").expect("cannot open database"),
        keys,
        queue,
    )
    .expect("cannot initialize database");
    app.web_push = delivery.web_push.as_ref().map(|w| w.policy);
    let relays = if delivery.is_mock() {
        TEST_RELAYS
    } else {
        RELAYS
    };
    for relay in relays {
        tokio::spawn(relay::run(app.clone(), relay.to_owned()));
    }
    let admin = env::var("PUSH_ADMIN_PUBKEY")
        .ok()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    if admin.as_ref().is_some_and(|s| !id(s)) {
        eprintln!("PUSH_ADMIN_PUBKEY is not a hex public key; clock alerts are only logged");
    }
    tokio::spawn(clock::run(app.clone(), admin.filter(|s| id(s))));
    let cleanup = app.clone();
    tokio::spawn(async move {
        loop {
            cleanup.profiles.lock().unwrap().expire(cleanup.clock.now());
            let _ = cleanup.db.lock().unwrap().execute(
                "DELETE FROM inbox WHERE created<=?",
                [keywords::cutoff(cleanup.clock.now())],
            );
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        }
    });
    delivery::dispatch(app, rx, delivery).await;
}
