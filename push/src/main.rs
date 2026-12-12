//! Local-only listener. Terminate TLS at the trusted reverse proxy.
mod delivery;
mod relay;
#[cfg(test)]
mod tests;
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    routing::post,
    Router,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use nostr::prelude::{Event, Timestamp};
use rusqlite::{params, Connection};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    env,
    sync::{Arc, Mutex},
};
use tokio::sync::{mpsc, watch};

// The monitoring set is server policy, independent of user NIP-65 routing.
const RELAYS: [&str; 3] = [
    "wss://x.kojira.io/",
    "wss://n.kojira.io/",
    "wss://r.kojira.io/",
];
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
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Registration {
    token: String,
    secret: String,
    channels: Vec<String>,
    language: String,
    nonce: String,
}
#[derive(Deserialize)]
struct Removal {
    secret: String,
}
#[derive(Clone)]
struct App {
    db: Arc<Mutex<Connection>>,
    endpoint: String,
    changed: watch::Sender<u64>,
    queue: mpsc::Sender<delivery::Job>,
}
impl App {
    fn new(
        db: Connection,
        endpoint: String,
        queue: mpsc::Sender<delivery::Job>,
    ) -> rusqlite::Result<Self> {
        db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA secure_delete=ON;
 CREATE TABLE IF NOT EXISTS device(key TEXT PRIMARY KEY,token TEXT UNIQUE NOT NULL,owner TEXT NOT NULL,lang TEXT NOT NULL,since INTEGER NOT NULL,revision TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS topic(target TEXT,key TEXT REFERENCES device ON DELETE CASCADE,PRIMARY KEY(target,key));
 CREATE INDEX IF NOT EXISTS by_key ON topic(key);
 CREATE TABLE IF NOT EXISTS proofs(id TEXT PRIMARY KEY, expires INTEGER);
 CREATE INDEX IF NOT EXISTS expiry ON proofs(expires);
 CREATE TABLE IF NOT EXISTS seen(id TEXT PRIMARY KEY,expires INTEGER);
 CREATE INDEX IF NOT EXISTS seen_expiry ON seen(expires);")?;
        Ok(Self {
            db: Arc::new(Mutex::new(db)),
            endpoint,
            changed: watch::channel(0).0,
            queue,
        })
    }
    fn notify(&self) {
        self.changed.send_modify(|x| *x = x.wrapping_add(1));
    }
    fn register(&self, auth: &str, body: &[u8]) -> Result<(), StatusCode> {
        let bad = StatusCode::BAD_REQUEST;
        let denied = StatusCode::UNAUTHORIZED;
        let db_err = |_: rusqlite::Error| StatusCode::SERVICE_UNAVAILABLE;
        let bytes = STANDARD
            .decode(auth.strip_prefix("Nostr ").ok_or(denied)?)
            .map_err(|_| denied)?;
        let e = Event::from_json(bytes).map_err(|_| denied)?;
        let t = now();
        let digest = hash(body);
        if e.kind.as_u16() != 27235
            || !e.content.is_empty()
            || e.created_at.as_secs().abs_diff(t) > 60
            || e.verify().is_err()
            || e.tags.len() != 3
        {
            return Err(denied);
        }
        for (name, value) in [
            ("u", self.endpoint.as_str()),
            ("method", "POST"),
            ("payload", &digest),
        ] {
            if !e.tags.iter().any(|tag| tag.as_slice() == [name, value]) {
                return Err(denied);
            }
        }
        let r: Registration = serde_json::from_slice(body).map_err(|_| bad)?;
        if !id(&r.secret)
            || !(32..=512).contains(&r.token.len())
            || !r.token.len().is_multiple_of(2)
            || hex::decode(&r.token).is_err()
            || r.channels.len() > 256
            || !r.channels.iter().all(|s| id(s))
            || !matches!(r.language.as_str(), "ja" | "en")
            || !id(&r.nonce)
        {
            return Err(bad);
        }
        let key = hash(r.secret);
        let owner = e.pubkey.to_hex();
        let revision = e.id.to_hex();
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction().map_err(db_err)?;
        tx.execute("DELETE FROM proofs WHERE expires<?", [t])
            .map_err(db_err)?;
        if tx
            .execute(
                "INSERT OR IGNORE INTO proofs VALUES(?,?)",
                params![revision, t + 121],
            )
            .map_err(db_err)?
            == 0
        {
            return Err(denied);
        }
        tx.execute(
            "INSERT INTO device VALUES(?,?,?,?,?,?) ON CONFLICT(key) DO UPDATE SET
             token=excluded.token,owner=excluded.owner,lang=excluded.lang,
             since=excluded.since,revision=excluded.revision",
            params![
                key,
                r.token.to_ascii_lowercase(),
                owner,
                r.language,
                t,
                revision
            ],
        )
        .map_err(db_err)?;
        tx.execute("DELETE FROM topic WHERE key=?", [&key])
            .map_err(db_err)?;
        for target in std::iter::once(format!("p{owner}"))
            .chain(r.channels.into_iter().map(|s| format!("e{s}")))
        {
            tx.execute(
                "INSERT OR IGNORE INTO topic VALUES(?,?)",
                params![target, key],
            )
            .map_err(db_err)?;
        }
        tx.commit().map_err(db_err)?;
        self.notify();
        Ok(())
    }
    // The installation-scoped revocation capability survives logout; no Nostr key is needed.
    fn revoke(&self, secret: &str) -> Result<(), StatusCode> {
        if !id(secret) {
            return Err(StatusCode::BAD_REQUEST);
        }
        let removed = self
            .db
            .lock()
            .unwrap()
            .execute("DELETE FROM device WHERE key=?", [hash(secret)])
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        if removed != 0 {
            self.notify();
        }
        Ok(())
    }
    fn router(self) -> Router {
        Router::new()
            .route("/register", post(register))
            .route("/revoke", post(revoke))
            .layer(DefaultBodyLimit::max(32768))
            .with_state(self)
    }
}
async fn register(
    State(app): State<App>,
    h: HeaderMap,
    b: Bytes,
) -> Result<StatusCode, StatusCode> {
    let auth = h
        .get("authorization")
        .and_then(|s| s.to_str().ok())
        .ok_or(StatusCode::UNAUTHORIZED)?;
    app.register(auth, &b)?;
    Ok(StatusCode::NO_CONTENT)
}
async fn revoke(State(app): State<App>, b: Bytes) -> Result<StatusCode, StatusCode> {
    let r: Removal = serde_json::from_slice(&b).map_err(|_| StatusCode::BAD_REQUEST)?;
    app.revoke(&r.secret)?;
    Ok(StatusCode::NO_CONTENT)
}

#[tokio::main]
async fn main() {
    let endpoint = env::var("PUSH_URL").expect("set PUSH_URL");
    let url = reqwest::Url::parse(&endpoint).expect("invalid PUSH_URL");
    assert!(
        url.scheme() == "https"
            && url.path() == "/register"
            && url.query().is_none()
            && url.fragment().is_none()
    );
    let delivery = delivery::Destination::configured().expect("invalid APNs configuration");
    let (queue, rx) = mpsc::channel(4096);
    let app = App::new(
        Connection::open("registrations.sqlite").expect("cannot open database"),
        endpoint,
        queue,
    )
    .expect("cannot initialize database");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:8787")
        .await
        .expect("cannot listen");
    let relays = if delivery.is_mock() {
        TEST_RELAYS
    } else {
        RELAYS
    };
    for relay in relays {
        tokio::spawn(relay::run(app.clone(), relay.to_owned()));
    }
    tokio::spawn(delivery::dispatch(app.clone(), rx, delivery));
    axum::serve(listener, app.router())
        .await
        .expect("server stopped");
}
