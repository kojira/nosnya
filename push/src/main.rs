//! Outbound relay subscriptions and APNs only. No inbound server.
mod delivery;
#[path = "../../core/src/push_wire.rs"]
mod push_wire;
mod relay;
#[cfg(test)]
mod tests;
#[cfg(test)]
#[path = "../../core/src/push_exchange.rs"]
mod transport;
use base64::{engine::general_purpose::STANDARD, Engine};
use nostr::prelude::Keys;
use nostr::prelude::{Event, Timestamp};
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

fn now() -> u64 {
    Timestamp::now().as_secs()
}
fn hash(data: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(data))
}
fn id(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}
#[derive(Clone)]
struct App {
    db: Arc<Mutex<Connection>>,
    keys: Keys,
    changed: watch::Sender<u64>,
    queue: mpsc::Sender<delivery::Job>,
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
 CREATE INDEX IF NOT EXISTS seen_expiry ON seen(expires);")?;
        Ok(Self {
            db: Arc::new(Mutex::new(db)),
            keys,
            changed: watch::channel(0).0,
            queue,
        })
    }
    fn notify(&self) {
        self.changed.send_modify(|x| *x = x.wrapping_add(1));
    }
    /// The device key proves installation continuity even after account logout.
    /// The nested signature proves account ownership without exposing APNs data to a remote signer.
    fn control(&self, event: &Event) -> Option<Event> {
        let r = open::<Request>(&self.keys, event, REQUEST)?;
        let change: Change = serde_json::from_str(&r.body).ok()?;
        if !id(&change.nonce) || change.seq == 0 || change.seq > i64::MAX as u64 {
            return None;
        }
        let key = hash(event.pubkey.to_hex());
        let revision = digest(self.keys.public_key(), event.pubkey, &r.body);
        let owner = if let Some(ref settings) = change.settings {
            if !(32..=512).contains(&settings.token.len())
                || !settings.token.len().is_multiple_of(2)
                || hex::decode(&settings.token).is_err()
                || settings.channels.len() > 256
                || !settings.channels.iter().all(|s| id(s))
                || !matches!(settings.language.as_str(), "ja" | "en")
            {
                return None;
            }
            let proof = Event::from_json(r.proof?).ok()?;
            if !fresh(&proof, REQUEST) || !proof.tags.is_empty() || proof.content != revision {
                return None;
            }
            Some(proof.pubkey.to_hex())
        } else {
            None
        };
        let status = self
            .apply(&key, &revision, change, owner, r.challenge)
            .ok()??;
        seal(
            &self.keys,
            event.pubkey,
            RESPONSE,
            &Ack {
                event: event.id.to_hex(),
                revision,
                status: status.to_owned(),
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
        let t = now();
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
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
            let token = settings.token.to_ascii_lowercase();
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
                    verification: Some((token, code)),
                });
                return Ok(Some("pending"));
            }
            // A successful challenge also permits a reinstalled app to reclaim its token.
            tx.execute(
                "DELETE FROM device WHERE key=? OR token=?",
                params![key, token],
            )?;
            tx.execute(
                "INSERT INTO device VALUES(?,?,?,?,?,?)",
                params![key, token, owner, settings.language, t, revision],
            )?;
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
    let secret = std::fs::read_to_string(env::var("PUSH_KEY_FILE").expect("set PUSH_KEY_FILE"))
        .expect("cannot read service key");
    let keys = Keys::parse(secret.trim()).unwrap_or_else(|_| panic!("invalid service key"));
    let delivery = delivery::Destination::configured().expect("invalid APNs configuration");
    let (queue, rx) = mpsc::channel(4096);
    let app = App::new(
        Connection::open("registrations.sqlite").expect("cannot open database"),
        keys,
        queue,
    )
    .expect("cannot initialize database");
    let relays = if delivery.is_mock() {
        TEST_RELAYS
    } else {
        RELAYS
    };
    for relay in relays {
        tokio::spawn(relay::run(app.clone(), relay.to_owned()));
    }
    delivery::dispatch(app, rx, delivery).await;
}
