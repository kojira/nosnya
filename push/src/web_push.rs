//! Web Push for UnifiedPush on Android: RFC 8030 (delivery), RFC 8291 with RFC 8188
//! (encryption) and RFC 8292 (VAPID). The user chooses the endpoint, so the request
//! must never reach anything inside the operator's network.
use super::*;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use reqwest::{
    dns::{Addrs, Name, Resolve, Resolving},
    header::{HeaderMap, RETRY_AFTER},
    Url,
};
use ring::{
    aead, agreement, hkdf,
    rand::{SecureRandom, SystemRandom},
    signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING},
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket},
    time::Duration,
};
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore},
    time::Instant,
};

#[cfg(all(feature = "local-distributor", not(debug_assertions)))]
compile_error!("local-distributor turns off the endpoint checks; it is for debug builds only");

/// A push server need not accept a larger body (RFC 8291, section 4).
pub(super) const BODY_MAX: usize = 4096;
/// Salt, record size, key length and key.
const HEADER: usize = 16 + 4 + 1 + 65;
/// Text, delimiter and padding fill whole blocks, so that the size says little.
const BLOCK: usize = 512;
const TEXT_MAX: usize = BODY_MAX - HEADER - 16 - 1;
/// `device.token` of a Web Push installation. The endpoint stays in the `web_push`
/// table, so a version without Web Push never hands it to Apple.
pub(super) const PLACEHOLDER: &str = "webpush:";
/// Who runs the service, for the operator of a push server.
const CONTACT: &str = "https://github.com/kojira/nosnya";

/// What an endpoint may be. Only tests and the debug-only feature can relax it.
#[derive(Clone, Copy, Default)]
pub(super) struct Policy {
    #[cfg(any(test, feature = "local-distributor"))]
    pub local: bool,
}
impl Policy {
    fn local(self) -> bool {
        #[cfg(any(test, feature = "local-distributor"))]
        return self.local;
        #[cfg(not(any(test, feature = "local-distributor")))]
        false
    }
    fn configured() -> Self {
        Self {
            #[cfg(any(test, feature = "local-distributor"))]
            local: cfg!(feature = "local-distributor"),
        }
    }
    pub fn endpoint(self, s: &str) -> Option<Url> {
        if s.len() > 1024 || !s.bytes().all(|c| c.is_ascii_graphic()) {
            return None;
        }
        let url = Url::parse(s).ok()?;
        if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
            return None;
        }
        if self.local() && matches!(url.scheme(), "http" | "https") {
            return Some(url);
        }
        // An address instead of a name would bypass the resolver below.
        let port = url.port_or_known_default()?;
        (url.scheme() == "https" && url.domain().is_some() && (port == 443 || port >= 1024))
            .then_some(url)
    }
    pub fn accepts(self, w: &WebPush) -> bool {
        self.endpoint(&w.endpoint).is_some()
            && decode::<16>(&w.auth).is_some()
            && decode::<65>(&w.p256dh).is_some_and(|key| shared_secret(&key).is_some())
    }
}
fn decode<const N: usize>(s: &str) -> Option<[u8; N]> {
    URL_SAFE_NO_PAD.decode(s).ok()?.try_into().ok()
}

/// Whether the address is on the public internet.
pub(super) fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !matches!(
                (a, b, c),
                (0 | 10 | 127 | 224.., _, _)
                    | (100, 64..=127, _)
                    | (169, 254, _)
                    | (172, 16..=31, _)
                    | (192, 0, 0 | 2)
                    | (192, 88, 99)
                    | (192, 168, _)
                    | (198, 18 | 19, _)
                    | (198, 51, 100)
                    | (203, 0, 113)
            )
        }
        // Global unicast without the ranges that carry an IPv4 address or are special.
        // Mapped, compatible, NAT64, unique local and link-local are all outside 2000::/3.
        IpAddr::V6(ip) => {
            let s = ip.segments();
            s[0] & 0xe000 == 0x2000
                && !(s[0] == 0x2001 && (s[1] < 0x200 || s[1] == 0xdb8))
                && s[0] != 0x2002
                && !(s[0] == 0x3fff && s[1] < 0x1000)
                && !(s[4] & !0x200 == 0 && s[5] == 0x5efe)
        }
    }
}
/// This machine or, with public IPv6 addresses, its own network. Sends nothing.
fn on_link(ip: IpAddr) -> bool {
    let any: IpAddr = match ip {
        IpAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
        IpAddr::V6(_) => Ipv6Addr::UNSPECIFIED.into(),
    };
    let own = UdpSocket::bind((any, 0))
        .and_then(|s| s.connect((ip, 443)).and_then(|()| s.local_addr()))
        .map(|a| a.ip());
    match (own, ip) {
        (Ok(IpAddr::V6(own)), IpAddr::V6(ip)) => own.segments()[..4] == ip.segments()[..4],
        (Ok(own), ip) => own == ip,
        _ => false,
    }
}

type Lookup = Arc<dyn Fn(String) -> Vec<SocketAddr> + Send + Sync>;
/// The connection uses exactly the addresses checked here; nothing resolves again.
struct Guard {
    policy: Policy,
    lookup: Lookup,
}
impl Resolve for Guard {
    fn resolve(&self, name: Name) -> Resolving {
        let (policy, lookup) = (self.policy, self.lookup.clone());
        Box::pin(async move {
            let name = name.as_str().to_owned();
            let found = tokio::task::spawn_blocking(move || {
                let found = lookup(name);
                let safe = |a: &SocketAddr| public(a.ip()) && !on_link(a.ip());
                (!found.is_empty() && (policy.local() || found.iter().all(safe))).then_some(found)
            })
            .await?;
            match found {
                Some(found) => Ok(Box::new(found.into_iter()) as Addrs),
                None => Err("address refused".into()),
            }
        })
    }
}
fn system(name: String) -> Vec<SocketAddr> {
    use std::net::ToSocketAddrs;
    (name, 0)
        .to_socket_addrs()
        .map_or(vec![], Iterator::collect)
}

struct Length(usize);
impl hkdf::KeyType for Length {
    fn len(&self) -> usize {
        self.0
    }
}
fn derive<const N: usize>(salt: &[u8], secret: &[u8], info: &[&[u8]]) -> Option<[u8; N]> {
    let mut out = [0; N];
    hkdf::Salt::new(hkdf::HKDF_SHA256, salt)
        .extract(secret)
        .expand(info, Length(N))
        .ok()?
        .fill(&mut out)
        .ok()?;
    Some(out)
}
/// A fresh key pair for each message: the public half and the ECDH secret.
fn shared_secret(device: &[u8; 65]) -> Option<([u8; 65], [u8; 32])> {
    let private =
        agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &SystemRandom::new())
            .ok()?;
    let public = private
        .compute_public_key()
        .ok()?
        .as_ref()
        .try_into()
        .ok()?;
    let device = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, device);
    let secret = agreement::agree_ephemeral(private, &device, |s| s.try_into().ok()).ok()??;
    Some((public, secret))
}
/// RFC 8291, section 3.4, in one RFC 8188 record. `size` includes delimiter and padding.
pub(super) fn encrypt(
    (public, secret): ([u8; 65], [u8; 32]),
    device: &[u8; 65],
    auth: &[u8; 16],
    salt: [u8; 16],
    text: &[u8],
    size: usize,
) -> Option<Vec<u8>> {
    let ikm: [u8; 32] = derive(auth, &secret, &[b"WebPush: info\0", device, &public])?;
    let key: [u8; 16] = derive(&salt, &ikm, &[b"Content-Encoding: aes128gcm\0"])?;
    let nonce: [u8; 12] = derive(&salt, &ikm, &[b"Content-Encoding: nonce\0"])?;
    let mut record = text.to_vec();
    record.push(2);
    record.resize(size.max(record.len()), 0);
    aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &key).ok()?)
        .seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::empty(),
            &mut record,
        )
        .ok()?;
    let mut body = salt.to_vec();
    body.extend((BODY_MAX as u32).to_be_bytes());
    body.push(public.len() as u8);
    body.extend(public);
    body.extend(record);
    Some(body)
}
/// Over the limit the pictures go first, then the text.
pub(super) fn fit(mut payload: Value, generic: &str) -> Option<String> {
    for step in 0..4 {
        match step {
            1 | 2 if payload.get("media").is_none() => continue,
            1 => payload["media"]["image"] = Value::Null,
            2 => payload["media"]["avatar"] = Value::Null,
            3 => payload["aps"]["alert"] = json!(generic),
            _ => (),
        }
        let text = payload.to_string();
        if text.len() <= TEXT_MAX {
            return Some(text);
        }
    }
    None
}
fn seal(to: &WebPush, text: &str) -> Option<Vec<u8>> {
    let device = decode(&to.p256dh)?;
    let mut salt = [0; 16];
    SystemRandom::new().fill(&mut salt).ok()?;
    let size = ((text.len() + 1).div_ceil(BLOCK) * BLOCK).min(TEXT_MAX + 1);
    encrypt(
        shared_secret(&device)?,
        &device,
        &decode(&to.auth)?,
        salt,
        text.as_bytes(),
        size,
    )
}

/// Seconds, or a date as in "Sun, 06 Nov 1994 08:49:37 GMT".
pub(super) fn retry_after(headers: &HeaderMap, now: u64) -> Option<Duration> {
    let value = headers.get(RETRY_AFTER)?.to_str().ok()?.trim();
    if let Ok(seconds) = value.parse() {
        return Some(Duration::from_secs(seconds));
    }
    let [_, day, month, year, time, "GMT"] = value.split(' ').collect::<Vec<_>>()[..] else {
        return None;
    };
    let month = "JanFebMarAprMayJunJulAugSepOctNovDec".find(month)? as u64 / 3;
    let (day, year): (u64, u64) = (day.parse().ok()?, year.parse().ok()?);
    let time = time
        .split(':')
        .try_fold(0, |sum, n| Some(sum * 60 + n.parse::<u64>().ok()?))?;
    if !(1970..=9999).contains(&year) || !(1..=31).contains(&day) || time > 86400 {
        return None;
    }
    // Days since 1970 of a year that starts in March.
    let (y, m) = if month < 2 {
        (year - 1, month + 10)
    } else {
        (year, month - 2)
    };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + day - 719_469;
    Some(Duration::from_secs(
        (days * 86400 + time).saturating_sub(now),
    ))
}

#[derive(Default)]
struct Pause {
    failures: u32,
    until: Option<Instant>,
}
impl Pause {
    fn active(&self) -> bool {
        self.until.is_some_and(|t| t > Instant::now())
    }
    /// 15 seconds, doubled up to `doublings` times while failures beyond `free` go on.
    fn fail(&mut self, free: u32, doublings: u32) {
        self.failures += 1;
        if self.failures > free {
            let wait = 15 << (self.failures - free - 1).min(doublings);
            self.until = Some(Instant::now() + Duration::from_secs(wait));
        }
    }
}
struct Host {
    slots: Arc<Semaphore>,
    waiting: usize,
    pause: Pause,
}
struct Endpoint {
    /// When the allowance is whole again.
    full: Instant,
    pause: Pause,
}
#[derive(Default)]
struct State {
    waiting: usize,
    hosts: HashMap<String, Host>,
    endpoints: HashMap<String, Endpoint>,
}
/// Keeps one destination from taking the turns of the others.
pub(super) struct Lane {
    total: Arc<Semaphore>,
    per_host: usize,
    waiting: usize,
    waiting_per_host: usize,
    state: Mutex<State>,
}
/// How long a message may wait for its turn.
const PATIENCE: Duration = Duration::from_secs(30);
/// One message every two seconds, 30 at once.
const PACE: Duration = Duration::from_secs(2);
const BURST: u32 = 30;
pub(super) enum Outcome {
    Delivered,
    /// The push server does not answer: everyone on this host is affected.
    Unreachable,
    /// It answered, but not for this endpoint.
    Refused(Option<Duration>),
}
/// Counted as waiting until dropped.
pub(super) struct Ticket {
    lane: Arc<Lane>,
    host: String,
    endpoint: String,
}
impl Lane {
    pub fn new(total: usize, per_host: usize, waiting: usize, waiting_per_host: usize) -> Self {
        Self {
            total: Arc::new(Semaphore::new(total)),
            per_host,
            waiting,
            waiting_per_host,
            state: Default::default(),
        }
    }
    pub fn enter(self: &Arc<Self>, url: &Url) -> Option<Ticket> {
        let now = Instant::now();
        let host = url.host_str()?.to_owned();
        let endpoint = hash(url.as_str());
        let mut state = self.state.lock().unwrap();
        if state.hosts.len() + state.endpoints.len() > 8192 {
            // Forget failures an hour after the pause.
            let hour = Duration::from_secs(3600);
            let recent = |p: &Pause| p.until.is_some_and(|t| t + hour > now);
            state.hosts.retain(|_, h| h.waiting > 0 || recent(&h.pause));
            state
                .endpoints
                .retain(|_, e| e.full > now || recent(&e.pause));
        }
        if state.waiting >= self.waiting {
            return None;
        }
        let h = state.hosts.entry(host.clone()).or_insert_with(|| Host {
            slots: Arc::new(Semaphore::new(self.per_host)),
            waiting: 0,
            pause: Default::default(),
        });
        if h.waiting >= self.waiting_per_host || h.pause.active() {
            return None;
        }
        let e = state.endpoints.entry(endpoint.clone()).or_insert(Endpoint {
            full: now,
            pause: Default::default(),
        });
        let full = e.full.max(now) + PACE;
        if e.pause.active() || full > now + PACE * BURST {
            return None;
        }
        e.full = full;
        state.hosts.get_mut(&host)?.waiting += 1;
        state.waiting += 1;
        Some(Ticket {
            lane: self.clone(),
            host,
            endpoint,
        })
    }
}
impl Ticket {
    /// False when the registration changed its endpoint while this one waited.
    pub fn is_for(&self, endpoint: &str) -> bool {
        Url::parse(endpoint).is_ok_and(|url| hash(url.as_str()) == self.endpoint)
    }
    /// The host's turn first: messages for a slow host do not hold turns of the others.
    pub async fn turn(&self) -> Option<(OwnedSemaphorePermit, OwnedSemaphorePermit)> {
        let slots = self
            .lane
            .state
            .lock()
            .unwrap()
            .hosts
            .get(&self.host)?
            .slots
            .clone();
        let turn = async {
            let host = slots.acquire_owned().await.ok()?;
            Some((host, self.lane.total.clone().acquire_owned().await.ok()?))
        };
        let turn = tokio::time::timeout(PATIENCE, turn).await.ok()??;
        let state = self.lane.state.lock().unwrap();
        let paused = state
            .hosts
            .get(&self.host)
            .is_some_and(|h| h.pause.active())
            || state
                .endpoints
                .get(&self.endpoint)
                .is_some_and(|e| e.pause.active());
        (!paused).then_some(turn)
    }
    pub fn done(&self, outcome: Outcome) {
        let mut state = self.lane.state.lock().unwrap();
        if let Some(h) = state.hosts.get_mut(&self.host) {
            match outcome {
                Outcome::Unreachable => h.pause.fail(2, 4),
                _ => h.pause = Default::default(),
            }
        }
        if let Some(e) = state.endpoints.get_mut(&self.endpoint) {
            match outcome {
                Outcome::Delivered => e.pause = Default::default(),
                Outcome::Refused(Some(wait)) => {
                    // A day at most, or a mistake there would silence the phone for good.
                    let wait = wait.min(Duration::from_secs(86400));
                    e.pause.until = Some(Instant::now() + wait);
                }
                // Short: ntfy answers 507 until the phone is back online.
                _ => e.pause.fail(0, 2),
            }
        }
    }
}
impl Drop for Ticket {
    fn drop(&mut self) {
        let mut state = self.lane.state.lock().unwrap();
        state.waiting -= 1;
        if let Some(h) = state.hosts.get_mut(&self.host) {
            h.waiting -= 1;
        }
    }
}

pub(super) struct Sender {
    pub policy: Policy,
    key: EcdsaKeyPair,
    client: reqwest::Client,
    alerts: Arc<Lane>,
    /// Anyone can name an endpoint here, so these never delay the alerts.
    challenges: Arc<Lane>,
}
impl Sender {
    pub fn new(pem: &str, policy: Policy, lookup: Lookup) -> Option<Self> {
        let key = STANDARD
            .decode(
                pem.lines()
                    .filter(|l| !l.starts_with("-----"))
                    .collect::<String>(),
            )
            .ok()?;
        Some(Self {
            policy,
            key: EcdsaKeyPair::from_pkcs8(
                &ECDSA_P256_SHA256_FIXED_SIGNING,
                &key,
                &SystemRandom::new(),
            )
            .ok()?,
            client: reqwest::Client::builder()
                .no_proxy()
                .https_only(!policy.local())
                .redirect(reqwest::redirect::Policy::none())
                .referer(false)
                .connect_timeout(Duration::from_secs(5))
                .timeout(Duration::from_secs(10))
                .pool_max_idle_per_host(1)
                .pool_idle_timeout(Duration::from_secs(60))
                .dns_resolver(Arc::new(Guard { policy, lookup }))
                .build()
                .ok()?,
            alerts: Arc::new(Lane::new(64, 16, 4096, 1024)),
            challenges: Arc::new(Lane::new(8, 2, 64, 16)),
        })
    }
    /// Without a usable file only Android notifications are off.
    pub fn configured() -> Option<Self> {
        let path = env::var("VAPID_KEY_FILE").ok().filter(|p| !p.is_empty())?;
        let sender = std::fs::read_to_string(path)
            .ok()
            .and_then(|pem| Self::new(&pem, Policy::configured(), Arc::new(system)));
        if sender.is_none() {
            eprintln!("invalid VAPID key; Android notifications are off");
        }
        sender
    }
    pub fn enter(&self, endpoint: &str, challenge: bool) -> Option<Ticket> {
        let lane = if challenge {
            &self.challenges
        } else {
            &self.alerts
        };
        lane.enter(&self.policy.endpoint(endpoint)?)
    }
    fn vapid(&self, url: &Url, now: u64) -> Option<String> {
        let part = |v: Value| URL_SAFE_NO_PAD.encode(v.to_string());
        // At most a day ahead (RFC 8292); half of it allows for a wrong clock there.
        let claims =
            json!({"aud":url.origin().ascii_serialization(),"exp":now+43200,"sub":CONTACT});
        let data = format!(
            "{}.{}",
            part(json!({"typ":"JWT","alg":"ES256"})),
            part(claims)
        );
        let signature = self.key.sign(&SystemRandom::new(), data.as_bytes()).ok()?;
        Some(format!(
            "vapid t={data}.{}, k={}",
            URL_SAFE_NO_PAD.encode(signature),
            URL_SAFE_NO_PAD.encode(self.key.public_key())
        ))
    }
    /// Returns whether the push server says that the endpoint is gone for good.
    pub async fn send(
        &self,
        ticket: &Ticket,
        clock: &clock::Clock,
        to: &WebPush,
        text: &str,
        ttl: u64,
    ) -> bool {
        let now = clock.now();
        let Some((url, body)) = self.policy.endpoint(&to.endpoint).zip(seal(to, text)) else {
            return false;
        };
        let Some(vapid) = self.vapid(&url, now) else {
            return false;
        };
        let request = self
            .client
            .post(url)
            .header("ttl", ttl)
            .header("urgency", "high")
            .header("content-encoding", "aes128gcm")
            .header("content-type", "application/octet-stream")
            .header("authorization", vapid)
            .body(body);
        // The error would name the endpoint. The body of an answer is never read.
        let Ok(answer) = request.send().await else {
            eprintln!("Web Push delivery failed");
            ticket.done(Outcome::Unreachable);
            return false;
        };
        let status = answer.status();
        if status.is_success() {
            ticket.done(Outcome::Delivered);
            return false;
        }
        ticket.done(Outcome::Refused(retry_after(answer.headers(), now)));
        eprintln!("Web Push delivery failed: {}", status.as_u16());
        matches!(status, StatusCode::NOT_FOUND | StatusCode::GONE)
    }
}
