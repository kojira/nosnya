use super::*;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::{
    rand::SystemRandom,
    signature::{EcdsaKeyPair, ECDSA_P256_SHA256_FIXED_SIGNING},
};
use serde_json::json;
use std::time::Duration;
use tokio::task::JoinSet;

pub struct Job {
    pub key: String,
    pub revision: String,
    pub event: String,
    pub channel: Option<String>,
    pub verification: Option<(String, String)>,
}
struct Credentials {
    key: EcdsaKeyPair,
    team: String,
    kid: String,
    cached: Mutex<(u64, String)>,
}
impl Credentials {
    fn jwt(&self) -> Option<String> {
        let mut cache = self.cached.lock().unwrap();
        let t = now();
        if t.abs_diff(cache.0) > 2400 {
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
            auth,
        })
    }
    #[cfg(test)]
    pub fn mock(base: String) -> Self {
        Self {
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
            base,
            auth: None,
        }
    }
    async fn send(&self, app: App, job: Job) {
        // A queued delivery becomes invalid on any registration change, including account switch.
        let (token, payload) = if let Some((token, code)) = job.verification {
            if !app
                .db
                .lock()
                .unwrap()
                .prepare(
                    "SELECT 1 FROM cursor WHERE key=? AND digest=? AND challenge=? AND expires>=?",
                )
                .and_then(|mut stmt| {
                    stmt.exists(params![job.key, job.revision, hash(&code), now()])
                })
                .unwrap_or(false)
            {
                return;
            }
            (
                token,
                json!({"aps":{"alert":"Nosnya"},"pushNonce":job.event,"challenge":code}),
            )
        } else {
            let Ok((token, lang)) = app.db.lock().unwrap().query_row(
                "SELECT token,lang FROM device WHERE key=? AND revision=?",
                params![job.key, job.revision],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            ) else {
                return;
            };
            let alert = if lang == "ja" {
                "新着があります"
            } else {
                "New activity"
            };
            let payload = json!({"aps":{"alert":alert,"sound":"default"},"event":job.event,"channel":job.channel,"revision":job.revision});
            (token, payload)
        };
        let mut request = self
            .client
            .post(format!("{}/3/device/{token}", self.base))
            .header("apns-topic", "io.kojira.nosnya")
            .header("apns-push-type", "alert")
            .header("apns-expiration", "0")
            .json(&payload);
        if let Some(auth) = &self.auth {
            let Some(jwt) = auth.jwt() else { return };
            request = request.bearer_auth(jwt);
        }
        match request.send().await {
            Ok(r) if r.status().is_success() => (),
            Ok(r) if r.status() == StatusCode::GONE => {
                if let Ok(1) = app.db.lock().unwrap().execute(
                    "DELETE FROM device WHERE key=? AND revision=?",
                    params![job.key, job.revision],
                ) {
                    app.notify()
                }
            }
            _ => eprintln!("notification delivery failed"),
        }
    }
}
pub async fn dispatch(app: App, mut rx: mpsc::Receiver<Job>, dest: Destination) {
    let dest = Arc::new(dest);
    let mut workers = JoinSet::new();
    while let Some(job) = rx.recv().await {
        if workers.len() >= 16 {
            workers.join_next().await;
        }
        let dest = dest.clone();
        let app = app.clone();
        workers.spawn(async move { dest.send(app, job).await });
    }
    workers.join_all().await;
}
