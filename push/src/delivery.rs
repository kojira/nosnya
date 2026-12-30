use super::*;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::{
    rand::SystemRandom,
    signature::{EcdsaKeyPair, ECDSA_P256_SHA256_FIXED_SIGNING},
};
use serde_json::json;
use std::time::Duration;
use tokio::task::JoinSet;

/// Seconds that a clock notice may wait for the phone.
const NOTICE_TTL: u64 = 86400;
/// A post is only news for as long as the service accepts it. Not 0: a distributor
/// that is just reconnecting would miss it, and some push servers raise 0 anyway.
const POST_TTL: u64 = WINDOW;
/// The code is valid for this long.
const CHALLENGE_TTL: u64 = 60;

#[derive(Clone)]
pub enum Preview {
    Generic,
    Text(String),
    Label(&'static str, &'static str),
    Author(String, Box<Preview>),
    /// From the service itself, not about a post: Japanese and English.
    Notice(String, String),
}
impl Preview {
    pub fn author(&self, name: String) -> Self {
        match self {
            Self::Generic => Self::Generic,
            _ => Self::Author(name, Box::new(self.clone())),
        }
    }
    // Apply identical content rules before considering recipient, route or media preferences.
    pub fn new(event: &Event, hidden: bool) -> Self {
        if hidden {
            return Self::Generic;
        }
        let body = event.content.trim();
        match event.kind.as_u16() {
            // NIP-36: the text stays hidden behind the warning in the notification too
            1 | 42
                if event
                    .tags
                    .iter()
                    .any(|t| t.as_slice()[0] == "content-warning") =>
            {
                Self::Label("注意書きのある投稿", "Post with a content warning")
            }
            1 | 42 => {
                let mut text = String::new();
                for token in body
                    .split_whitespace()
                    .filter(|s| !media::is_image(event, s))
                {
                    if !text.is_empty() {
                        text.push(' ');
                    }
                    text.extend(token.chars().filter(|c| !c.is_control()).take(160));
                    if text.chars().count() >= 160 {
                        break;
                    }
                }
                if !text.is_empty() {
                    Self::Text(text.chars().take(160).collect())
                } else if !body.is_empty() {
                    Self::Label("画像", "Image")
                } else {
                    Self::Label("本文なしの投稿", "Post without text")
                }
            }
            7 => Self::Text(match body {
                "" | "+" => "👍".into(),
                "-" => "👎".into(),
                _ => body.chars().filter(|c| !c.is_control()).take(80).collect(),
            }),
            6 | 16 => Self::Label("リポストされました", "Your post was reposted"),
            _ => Self::Generic,
        }
    }
    pub(crate) fn alert(&self, ja: bool) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Label(j, e) => if ja { *j } else { *e }.into(),
            Self::Notice(j, e) => if ja { j } else { e }.clone(),
            Self::Author(name, preview) => format!("{name}: {}", preview.alert(ja)),
            Self::Generic => if ja {
                "新着があります"
            } else {
                "New activity"
            }
            .into(),
        }
    }
}
#[derive(Clone)]
pub enum Route {
    Apns(String),
    WebPush(WebPush),
}
impl Route {
    /// The endpoint is null for an APNs installation.
    fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(match row.get("endpoint")? {
            Some(endpoint) => Self::WebPush(WebPush {
                endpoint,
                p256dh: row.get("p256dh")?,
                auth: row.get("auth")?,
            }),
            None => Self::Apns(row.get("token")?),
        })
    }
}
pub struct Job {
    pub reactor: Option<nostr::prelude::PublicKey>,
    pub media: Option<media::Media>,
    pub preview: Preview,
    pub received: u64,
    pub key: String,
    pub revision: String,
    pub event: String,
    pub channel: Option<String>,
    pub verification: Option<(Route, String)>,
}
struct Credentials {
    key: EcdsaKeyPair,
    team: String,
    kid: String,
    cached: Mutex<(u64, String)>,
}
impl Credentials {
    fn jwt(&self, t: u64) -> Option<String> {
        let mut cache = self.cached.lock().unwrap();
        // Apple rejects a token from the future: issued before the clock was corrected.
        if t.abs_diff(cache.0) > 2400 || t + 30 < cache.0 {
            let header = URL_SAFE_NO_PAD.encode(json!({"alg":"ES256","kid":self.kid}).to_string());
            let body = URL_SAFE_NO_PAD.encode(json!({"iss":self.team,"iat":t}).to_string());
            let data = format!("{header}.{body}");
            let sig = self.key.sign(&SystemRandom::new(), data.as_bytes()).ok()?;
            *cache = (
                t,
                format!("{data}.{}", URL_SAFE_NO_PAD.encode(sig.as_ref())),
            );
        }
        Some(cache.1.clone())
    }
}
pub struct Destination {
    client: reqwest::Client,
    base: String,
    auth: Option<Credentials>,
    pub web_push: Option<web_push::Sender>,
}
impl Destination {
    pub fn is_mock(&self) -> bool {
        self.auth.is_none()
    }
    pub fn configured() -> Option<Self> {
        let (base, auth) = match env::var("APNS_MODE").ok()?.as_str() {
            "mock" => ("http://127.0.0.1:8788", None),
            mode @ ("production" | "sandbox") => {
                let pem = std::fs::read_to_string(env::var("APNS_KEY_FILE").ok()?).ok()?;
                let bytes = STANDARD
                    .decode(
                        pem.lines()
                            .filter(|l| !l.starts_with("-----"))
                            .collect::<String>(),
                    )
                    .ok()?;
                let key = EcdsaKeyPair::from_pkcs8(
                    &ECDSA_P256_SHA256_FIXED_SIGNING,
                    &bytes,
                    &SystemRandom::new(),
                )
                .ok()?;
                let base = if mode == "production" {
                    "https://api.push.apple.com"
                } else {
                    "https://api.sandbox.push.apple.com"
                };
                (
                    base,
                    Some(Credentials {
                        key,
                        team: env::var("APNS_TEAM_ID").ok()?,
                        kid: env::var("APNS_KEY_ID").ok()?,
                        cached: Mutex::default(),
                    }),
                )
            }
            _ => return None,
        };
        Some(Self {
            client: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .timeout(Duration::from_secs(10))
                .build()
                .ok()?,
            base: base.into(),
            web_push: web_push::Sender::configured(),
            auth,
        })
    }
    #[cfg(test)]
    pub fn mock(base: String) -> Self {
        Self {
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
            base,
            web_push: None,
            auth: None,
        }
    }
    /// `ticket` is the turn at a push server that a Web Push job has got.
    async fn send(&self, app: App, job: Job, ticket: Option<web_push::Ticket>) {
        // A post is only worth showing now. A clock notice is sent once, so Apple
        // may hold it for a day while the phone is offline.
        let expiration = match job.preview {
            Preview::Notice(..) => app.clock.now() + NOTICE_TTL,
            _ => 0,
        };
        let reactor = job.reactor.map(|pk| pk.to_hex());
        if let Some(pk) = reactor
            .as_ref()
            .or_else(|| job.media.as_ref().map(|m| &m.author))
        {
            if !app.profiles.lock().unwrap().cached(pk) {
                tokio::time::sleep(Duration::from_millis(450)).await;
            }
        }
        let challenge = job.verification.is_some();
        // A queued delivery becomes invalid on any registration change, including account switch.
        let (route, ja, mut payload) = if let Some((route, code)) = job.verification {
            if !app
                .db
                .lock()
                .unwrap()
                .prepare(
                    "SELECT 1 FROM cursor WHERE key=? AND digest=? AND challenge=? AND expires>=?",
                )
                .and_then(|mut stmt| {
                    stmt.exists(params![job.key, job.revision, hash(&code), app.clock.now()])
                })
                .unwrap_or(false)
            {
                return;
            }
            (
                route,
                false,
                json!({"aps":{"alert":"Nosnya"},"pushNonce":job.event,"challenge":code}),
            )
        } else if let Preview::Notice(..) = job.preview {
            let Ok((route, ja, session)) = app.db.lock().unwrap().query_row(
                "SELECT token,lang,session,endpoint,p256dh,auth FROM device LEFT JOIN badge USING(key) LEFT JOIN web_push USING(key) WHERE key=? AND revision=?",
                params![job.key, job.revision],
                |r| Ok((Route::read(r)?, r.get::<_, String>("lang")? == "ja", r.get::<_, Option<String>>("session")?)),
            ) else {
                return;
            };
            // No event: a tap just opens the app. No badge: the icon keeps its count.
            let mut payload = json!({"aps":{"alert":job.preview.alert(ja),"sound":"default"}});
            // An Android app decides itself whether the message is for its account.
            if let Route::WebPush(_) = route {
                payload["revision"] = json!(session.as_ref().unwrap_or(&job.revision));
            }
            (route, ja, payload)
        } else {
            let Ok((route, ja, session, badge, seen)) = app.db.lock().unwrap().query_row(
                "SELECT token,lang,session,total,through_ms,endpoint,p256dh,auth FROM device LEFT JOIN badge USING(key) LEFT JOIN web_push USING(key) WHERE key=? AND revision=?",
                params![job.key, job.revision],
                |r| Ok((Route::read(r)?, r.get::<_, String>(1)? == "ja", r.get::<_, Option<String>>(2)?, r.get::<_, Option<u64>>(3)?, r.get::<_, Option<u64>>(4)?)),
            ) else {
                return;
            };
            if seen.is_some_and(|ms| job.received <= ms) {
                return;
            }
            let preview = if session.is_some() {
                &job.preview
            } else {
                &Preview::Generic
            };
            let mut payload = json!({"aps":{"alert":preview.alert(ja),"sound":"default"},"event":job.event,"channel":job.channel,"revision":session.as_ref().unwrap_or(&job.revision)});
            if let Some(count) = badge {
                payload["aps"]["badge"] = json!(count);
            }
            let profiles = app.profiles.lock().unwrap();
            if let (Some(pk), Some(hex), Some(_)) = (job.reactor, reactor, session) {
                use nostr::prelude::ToBech32;
                let title = profiles
                    .name(&hex)
                    .unwrap_or_else(|| pk.to_bech32().unwrap_or(hex).chars().take(16).collect());
                payload["aps"]["alert"] = json!({"title":title,"body":payload["aps"]["alert"]});
            }
            if let Some(media) = job.media {
                media.attach(&profiles, &mut payload);
            }
            (route, ja, payload)
        };
        let token = match route {
            Route::Apns(token) => token,
            Route::WebPush(to) => {
                let (Some(sender), Some(ticket)) = (&self.web_push, ticket) else {
                    return;
                };
                let ttl = match (challenge, expiration) {
                    (true, _) => CHALLENGE_TTL,
                    (_, 0) => POST_TTL,
                    _ => NOTICE_TTL,
                };
                // Some push servers ignore the TTL, so the app checks this as well.
                payload["expires"] = json!(app.clock.now() + ttl);
                // Android shows no count.
                if let Some(aps) = payload["aps"].as_object_mut() {
                    aps.remove("badge");
                }
                let Some(text) = web_push::fit(payload, &Preview::Generic.alert(ja)) else {
                    return;
                };
                if ticket.is_for(&to.endpoint)
                    && sender.send(&ticket, &app.clock, &to, &text, ttl).await
                {
                    app.unregistered(&job.key, &job.revision);
                }
                return;
            }
        };
        let mut request = self
            .client
            .post(format!("{}/3/device/{token}", self.base))
            .header("apns-topic", "io.kojira.nosnya")
            .header("apns-push-type", "alert")
            .header("apns-expiration", expiration.to_string())
            .json(&payload);
        if let Some(auth) = &self.auth {
            let Some(jwt) = auth.jwt(app.clock.now()) else {
                return;
            };
            request = request.bearer_auth(jwt);
        }
        match request.send().await {
            Ok(r) if r.status().is_success() => (),
            Ok(r) if r.status() == StatusCode::GONE => app.unregistered(&job.key, &job.revision),
            _ => eprintln!("notification delivery failed"),
        }
    }
}
impl App {
    /// The push provider no longer knows the address of this registration.
    fn unregistered(&self, key: &str, revision: &str) {
        let removed = self.db.lock().unwrap().execute(
            "DELETE FROM device WHERE key=? AND revision=?",
            params![key, revision],
        );
        if let Ok(1) = removed {
            self.notify()
        }
    }
    fn endpoint(&self, job: &Job) -> Option<String> {
        match &job.verification {
            Some((Route::WebPush(to), _)) => Some(to.endpoint.clone()),
            Some((Route::Apns(_), _)) => None,
            None => self
                .db
                .lock()
                .unwrap()
                .prepare_cached("SELECT endpoint FROM web_push WHERE key=?")
                .and_then(|mut stmt| stmt.query_row([&job.key], |r| r.get(0)))
                .ok(),
        }
    }
}
/// APNs has its own workers; each Web Push job waits for its turn on its own. So
/// neither a silent Apple nor a silent push server holds up the rest.
pub async fn dispatch(app: App, mut rx: mpsc::Receiver<Job>, dest: Destination) {
    let dest = Arc::new(dest);
    let (apple, apple_rx) = mpsc::channel(4096);
    let route = async {
        let mut waiting = JoinSet::new();
        while let Some(job) = rx.recv().await {
            while waiting.try_join_next().is_some() {}
            let Some(endpoint) = app.endpoint(&job) else {
                if apple.try_send(job).is_err() {
                    eprintln!("APNs queue saturated; notification dropped");
                }
                continue;
            };
            let ticket = dest
                .web_push
                .as_ref()
                .and_then(|w| w.enter(&endpoint, job.verification.is_some()));
            let Some(ticket) = ticket else {
                eprintln!("Web Push destination busy or paused; notification dropped");
                continue;
            };
            let (app, dest) = (app.clone(), dest.clone());
            waiting.spawn(async move {
                if let Some(_turn) = ticket.turn().await {
                    dest.send(app, job, Some(ticket)).await
                }
            });
        }
        drop(apple);
        waiting.join_all().await;
    };
    tokio::join!(route, work(app.clone(), apple_rx, dest.clone()));
}
async fn work(app: App, mut rx: mpsc::Receiver<Job>, dest: Arc<Destination>) {
    let mut workers = JoinSet::new();
    while let Some(job) = rx.recv().await {
        if workers.len() >= 16 {
            workers.join_next().await;
        }
        let dest = dest.clone();
        let app = app.clone();
        workers.spawn(async move { dest.send(app, job, None).await });
    }
    workers.join_all().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn apns_token_is_renewed_when_a_correction_moves_time() {
        let rng = SystemRandom::new();
        let pem = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        let auth = Credentials {
            key: EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pem.as_ref(), &rng)
                .unwrap(),
            team: "team".into(),
            kid: "kid".into(),
            cached: Mutex::default(),
        };
        let issued = |t| {
            let jwt = auth.jwt(t).unwrap();
            let body = URL_SAFE_NO_PAD
                .decode(jwt.split('.').nth(1).unwrap())
                .unwrap();
            serde_json::from_slice::<serde_json::Value>(&body).unwrap()["iat"]
                .as_u64()
                .unwrap()
        };
        assert_eq!(issued(1_000_000), 1_000_000);
        assert_eq!(issued(1_000_300), 1_000_000);
        assert_eq!(issued(999_700), 999_700);
    }
}
