//! NIP-46 remote signer client ("Nostr Connect").
//!
//! The app holds only a throwaway client key. Requests (`sign_event`,
//! `get_public_key`, ...) go to the remote signer as kind 24133 events,
//! NIP-44 encrypted, over the signer's relays; responses come back the same
//! way. Two ways to pair:
//! - `bunker://<signer-pubkey>?relay=...&secret=...` pasted by the user
//! - `nostrconnect://<client-pubkey>?relay=...&secret=...` shown as a QR code /
//!   link and accepted in the signer app

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use nostr::nips::nip46::{NostrConnectMessage, NostrConnectMethod, NostrConnectRequest, NostrConnectUri, ResponseResult};
use nostr::prelude::*;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;

pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// A quiet signer relay connection is pinged this often.
const PING_INTERVAL: Duration = Duration::from_secs(20);
/// No frame at all this long after a ping: the connection is half-open (after
/// sleep or a network change) and is replaced.
const PONG_TIMEOUT: Duration = Duration::from_secs(8);
/// Relay used for `nostrconnect://` when the user does not pick one.
pub const DEFAULT_CONNECT_RELAYS: [&str; 2] = ["wss://relay.nsec.app", "wss://yabu.me"];

/// Requests waiting for an answer: request id -> (reply channel, the request message to resend).
type Waiters = Arc<Mutex<HashMap<String, (oneshot::Sender<(Option<String>, Option<String>)>, String)>>>;

/// Everything needed to reconnect after a restart (stored by the app in the Keychain).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Session {
    pub client_secret: String,
    pub signer_pubkey: String,
    pub user_pubkey: String,
    pub relays: Vec<String>,
}

pub struct RemoteSigner {
    client: Keys,
    signer: PublicKey,
    user: PublicKey,
    relays: Vec<String>,
    out: mpsc::UnboundedSender<String>,
    /// bumped to make every relay connection prove it is alive right away
    check: Arc<tokio::sync::watch::Sender<u64>>,
    waiters: Waiters,
    /// how long a request waits for its answer
    pub(crate) patience: Duration,
    /// auth_url sent by the signer for a request still waiting (the user must open it to approve)
    pub auth_url: Arc<Mutex<Option<String>>>,
}

impl RemoteSigner {
    pub fn session(&self) -> Session {
        Session {
            client_secret: self.client.secret_key().to_secret_hex(),
            signer_pubkey: self.signer.to_hex(),
            user_pubkey: self.user.to_hex(),
            relays: self.relays.clone(),
        }
    }

    pub fn user_pubkey(&self) -> PublicKey {
        self.user
    }

    /// Ping every signer relay now and reconnect the ones that do not answer
    /// (the app came back to the foreground).
    pub fn check_connections(&self) {
        self.check.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// Ask the remote signer to sign. Waits for the user to approve if needed.
    pub async fn sign(&self, unsigned: UnsignedEvent) -> Result<Event, String> {
        let (result, error) = self.call(NostrConnectRequest::SignEvent(unsigned)).await?;
        if let Some(e) = error.filter(|e| !e.is_empty()) {
            return Err(signer_reason(&e));
        }
        let json = result.ok_or("empty response")?;
        let ev = Event::from_json(&json).map_err(|e| e.to_string())?;
        ev.verify().map_err(|e| e.to_string())?;
        if ev.pubkey != self.user {
            return Err("signer used a different key".into());
        }
        Ok(ev)
    }

    pub(crate) async fn private_list(&self, data: String, to_cipher: bool) -> Result<String, ()> {
        let public_key = self.user;
        let req = if to_cipher {
            NostrConnectRequest::Nip44Encrypt { public_key, text: data }
        } else if data.contains("?iv=") {
            NostrConnectRequest::Nip04Decrypt { public_key, ciphertext: data }
        } else {
            NostrConnectRequest::Nip44Decrypt { public_key, ciphertext: data }
        };
        let (result, error) = self.call(req).await.map_err(|_| ())?;
        if error.is_some_and(|e| !e.is_empty()) { return Err(()); }
        result.ok_or(())
    }

    async fn call(&self, req: NostrConnectRequest) -> Result<(Option<String>, Option<String>), String> {
        let msg = NostrConnectMessage::request(&req);
        let id = msg.id().to_string();
        let content = self.client.nip44_encrypt(&self.signer, &msg.as_json()).map_err(|e| e.to_string())?;
        let ev = EventBuilder::new(Kind::NostrConnect, content).tag(Tag::public_key(self.signer)).finalize(&self.client).map_err(|e| e.to_string())?;
        let wire = format!("[\"EVENT\",{}]", ev.as_json());
        let (tx, rx) = oneshot::channel();
        self.waiters.lock().unwrap().insert(id.clone(), (tx, wire.clone()));
        let _ = self.out.send(wire);
        match tokio::time::timeout(self.patience, rx).await {
            Ok(Ok(r)) => Ok(r),
            _ => {
                let mut w = self.waiters.lock().unwrap();
                w.remove(&id);
                if w.is_empty() {
                    *self.auth_url.lock().unwrap() = None;
                }
                Err("署名アプリから応答がありません".into())
            }
        }
    }
}

/// Signer error text for the user. NIP-46 does not fix the wording: common
/// refusals get a sentence, anything else is shown as the signer wrote it.
fn signer_reason(e: &str) -> String {
    let lower = e.to_ascii_lowercase();
    if lower.contains("not permitted") || lower.contains("not allowed") || lower.contains("unauthorized") {
        let kind = lower.split("kind ").nth(1).and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next()).filter(|k| !k.is_empty());
        return match kind {
            Some(k) => format!("署名アプリでこの種類の署名が許可されていません（kind {k}）"),
            None => "署名アプリで許可されていません".into(),
        };
    }
    if lower.contains("denied") || lower.contains("rejected") {
        return "署名アプリで拒否されました".into();
    }
    if lower == "busy" {
        return "署名アプリで前の依頼が承認待ちです".into();
    }
    if lower == "timeout" {
        return "署名アプリで承認されないまま時間切れになりました".into();
    }
    e.to_string()
}

/// Connection to the signer relays. Responses addressed to the client key are
/// decrypted and routed to waiting requests. Requests still waiting are sent
/// again on every new connection (a request sent into a connection that had
/// silently died is otherwise lost; relays and signers drop the duplicate).
fn spawn_transport(
    rt: &tokio::runtime::Handle,
    client: Keys,
    relays: Vec<String>,
    waiters: Waiters,
    auth_url: Arc<Mutex<Option<String>>>,
    // for nostrconnect://: first message from an unknown signer (pubkey, result)
    hello: Option<mpsc::UnboundedSender<(PublicKey, String)>>,
) -> (mpsc::UnboundedSender<String>, Arc<tokio::sync::watch::Sender<u64>>) {
    let (out_tx, out_rx) = mpsc::unbounded_channel::<String>();
    let out_rx = Arc::new(tokio::sync::Mutex::new(out_rx));
    let (bcast, _) = tokio::sync::broadcast::channel::<String>(64);
    let check = Arc::new(tokio::sync::watch::channel(0u64).0);
    // fan out each outgoing message to every relay task
    {
        let bcast = bcast.clone();
        let out_rx = out_rx.clone();
        rt.spawn(async move {
            while let Some(m) = out_rx.lock().await.recv().await {
                let _ = bcast.send(m);
            }
        });
    }
    let me = client.public_key();
    for url in relays {
        let client = client.clone();
        let waiters = waiters.clone();
        let auth_url = auth_url.clone();
        let hello = hello.clone();
        let mut rx = bcast.subscribe();
        let mut checks = check.subscribe();
        // a signer app on this phone (127.0.0.1 / localhost): come back quickly
        // after the app returns from the background or a VPN reconnects
        let local = url.contains("://127.0.0.1") || url.contains("://localhost") || url.contains("://[::1]");
        let max_backoff = if local { Duration::from_secs(2) } else { Duration::from_secs(30) };
        rt.spawn(async move {
            let mut backoff = Duration::from_secs(1);
            loop {
                if let Ok(Ok((ws, _))) = tokio::time::timeout(Duration::from_secs(10), crate::tls::connect_ws(url.as_str())).await {
                    backoff = Duration::from_secs(1);
                    let (mut w, mut r) = ws.split();
                    // replies made while we were away (a relay keeps them; a signer may hold them)
                    let since = Timestamp::now().as_secs().saturating_sub(REQUEST_TIMEOUT.as_secs() + 10);
                    let req = serde_json::json!(["REQ", "nip46", {"kinds": [24133], "#p": [me.to_hex()], "since": since}]).to_string();
                    let resend: Vec<String> = waiters.lock().unwrap().values().map(|(_, m)| m.clone()).collect();
                    let mut sent = true;
                    for m in std::iter::once(req).chain(resend) {
                        if w.send(Message::text(m)).await.is_err() {
                            sent = false;
                            break;
                        }
                    }
                    if sent {
                        let mut ping_at = tokio::time::Instant::now() + PING_INTERVAL;
                        // set when a ping is out: the connection must show life before then
                        let mut answer_by: Option<tokio::time::Instant> = None;
                        loop {
                            let deadline = answer_by.unwrap_or(ping_at);
                            tokio::select! {
                                m = rx.recv() => match m {
                                    Ok(m) => { if w.send(Message::text(m)).await.is_err() { break; } }
                                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                                    Err(_) => return,
                                },
                                msg = r.next() => match msg {
                                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                                    Some(Ok(m)) => {
                                        answer_by = None;
                                        ping_at = tokio::time::Instant::now() + PING_INTERVAL;
                                        if let Message::Text(t) = m {
                                            handle(t.as_str(), &client, &waiters, &auth_url, hello.as_ref());
                                        }
                                    }
                                },
                                c = checks.changed() => {
                                    if c.is_err() { return; }
                                    if answer_by.is_none() {
                                        if w.send(Message::Ping(Vec::new().into())).await.is_err() { break; }
                                        answer_by = Some(tokio::time::Instant::now() + PONG_TIMEOUT);
                                    }
                                }
                                _ = tokio::time::sleep_until(deadline) => {
                                    if answer_by.is_some() { break; }
                                    if w.send(Message::Ping(Vec::new().into())).await.is_err() { break; }
                                    answer_by = Some(tokio::time::Instant::now() + PONG_TIMEOUT);
                                }
                            }
                        }
                    }
                    // a lost connection: reconnect soon; back off only when connecting fails
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    continue;
                }
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(max_backoff);
            }
        });
    }
    (out_tx, check)
}

fn handle(text: &str, client: &Keys, waiters: &Waiters, auth_url: &Mutex<Option<String>>, hello: Option<&mpsc::UnboundedSender<(PublicKey, String)>>) {
    let Ok(serde_json::Value::Array(a)) = serde_json::from_str::<serde_json::Value>(text) else { return };
    if a.first().and_then(|v| v.as_str()) != Some("EVENT") {
        return;
    }
    let Some(ev) = a.get(2).and_then(|e| Event::from_json(e.to_string()).ok()) else { return };
    if ev.kind != Kind::NostrConnect || ev.verify().is_err() {
        return;
    }
    let plain = client.nip44_decrypt(&ev.pubkey, &ev.content).or_else(|_| client.nip04_decrypt(&ev.pubkey, &ev.content));
    let Ok(plain) = plain else { return };
    let Ok(NostrConnectMessage::Response { id, result, error }) = NostrConnectMessage::from_json(&plain) else { return };
    let mut w = waiters.lock().unwrap();
    if result.as_deref() == Some("auth_url") {
        if w.contains_key(&id) {
            *auth_url.lock().unwrap() = error;
        }
        return;
    }
    if let Some((tx, _)) = w.remove(&id) {
        if w.is_empty() {
            *auth_url.lock().unwrap() = None;
        }
        let _ = tx.send((result, error));
        return;
    }
    drop(w);
    if let (Some(h), Some(r)) = (hello, result) {
        let _ = h.send((ev.pubkey, r));
    }
}

/// Pair with a `bunker://` URI: connect, then ask for the user's public key.
pub async fn connect_bunker(rt: &tokio::runtime::Handle, uri: &str) -> Result<RemoteSigner, String> {
    let parsed = NostrConnectUri::parse(uri.trim()).map_err(|e| format!("bunker URI を読めません: {e}"))?;
    let NostrConnectUri::Bunker { remote_signer_public_key, relays, secret } = parsed else {
        return Err("bunker:// で始まる URI を入れてください".into());
    };
    let relays: Vec<String> = relays.iter().map(|r| r.to_string()).collect();
    if relays.is_empty() {
        return Err("URI に relay がありません".into());
    }
    let client = Keys::generate();
    let waiters: Waiters = Arc::new(Mutex::new(HashMap::new()));
    let auth_url = Arc::new(Mutex::new(None));
    let (out, check) = spawn_transport(rt, client.clone(), relays.clone(), waiters.clone(), auth_url.clone(), None);
    tokio::time::sleep(Duration::from_millis(800)).await;
    let mut s = RemoteSigner { client, signer: remote_signer_public_key, user: remote_signer_public_key, relays, out, check, waiters, patience: REQUEST_TIMEOUT, auth_url };
    let (res, err) = s.call(NostrConnectRequest::Connect { remote_signer_public_key, secret }).await?;
    if let Some(e) = err.filter(|e| !e.is_empty()) {
        return Err(format!("署名アプリが接続を断りました: {e}"));
    }
    let _ = res;
    s.user = get_public_key(&s).await?;
    Ok(s)
}

async fn get_public_key(s: &RemoteSigner) -> Result<PublicKey, String> {
    let (res, err) = s.call(NostrConnectRequest::GetPublicKey).await?;
    if let Some(e) = err.filter(|e| !e.is_empty()) {
        return Err(e);
    }
    let r = res.ok_or("empty response")?;
    ResponseResult::parse(NostrConnectMethod::GetPublicKey, &r).and_then(|r| r.to_get_public_key()).map_err(|e| e.to_string())
}

/// Client-initiated pairing: returns the `nostrconnect://` URI to show, and a
/// future that resolves when a signer accepts it.
pub fn start_nostrconnect(
    rt: &tokio::runtime::Handle,
    relays: Vec<String>,
) -> Result<(String, tokio::task::JoinHandle<Result<RemoteSigner, String>>), String> {
    let client = Keys::generate();
    let relay_urls: Vec<RelayUrl> = relays.iter().filter_map(|r| RelayUrl::parse(r).ok()).collect();
    let uri = NostrConnectUri::client(client.public_key(), relay_urls, "Nosnya");
    let secret = uri.secret().unwrap_or_default().to_string();
    let uri_s = uri.to_string();
    let waiters: Waiters = Arc::new(Mutex::new(HashMap::new()));
    let auth_url = Arc::new(Mutex::new(None));
    let (hello_tx, mut hello_rx) = mpsc::unbounded_channel();
    let (out, check) = spawn_transport(rt, client.clone(), relays.clone(), waiters.clone(), auth_url.clone(), Some(hello_tx));
    let handle = rt.spawn(async move {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(300);
        loop {
            let (signer, result) = match tokio::time::timeout_at(deadline, hello_rx.recv()).await {
                Ok(Some(x)) => x,
                _ => return Err("時間内に署名アプリから接続がありませんでした".to_string()),
            };
            // the signer must echo our secret (or "ack" with it), otherwise ignore
            if result != secret && result != "ack" {
                continue;
            }
            let mut s = RemoteSigner { client: client.clone(), signer, user: signer, relays: relays.clone(), out: out.clone(), check: check.clone(), waiters: waiters.clone(), patience: REQUEST_TIMEOUT, auth_url: auth_url.clone() };
            s.user = get_public_key(&s).await?;
            return Ok(s);
        }
    });
    Ok((uri_s, handle))
}

/// Restore a saved session (no network round trip).
pub fn restore(rt: &tokio::runtime::Handle, session: &Session) -> Result<RemoteSigner, String> {
    let client = Keys::parse(&session.client_secret).map_err(|e| e.to_string())?;
    let signer = PublicKey::from_hex(&session.signer_pubkey).map_err(|e| e.to_string())?;
    let user = PublicKey::from_hex(&session.user_pubkey).map_err(|e| e.to_string())?;
    let waiters: Waiters = Arc::new(Mutex::new(HashMap::new()));
    let auth_url = Arc::new(Mutex::new(None));
    let (out, check) = spawn_transport(rt, client.clone(), session.relays.clone(), waiters.clone(), auth_url.clone(), None);
    Ok(RemoteSigner { client, signer, user, relays: session.relays.clone(), out, check, waiters, patience: REQUEST_TIMEOUT, auth_url })
}
