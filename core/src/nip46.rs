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
/// Relay used for `nostrconnect://` when the user does not pick one.
pub const DEFAULT_CONNECT_RELAYS: [&str; 2] = ["wss://relay.nsec.app", "wss://yabu.me"];

type Waiters = Arc<Mutex<HashMap<String, oneshot::Sender<(Option<String>, Option<String>)>>>>;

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
    waiters: Waiters,
    /// auth_url sent by the signer (the user must open it to approve)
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

    /// Ask the remote signer to sign. Waits for the user to approve if needed.
    pub async fn sign(&self, unsigned: UnsignedEvent) -> Result<Event, String> {
        let (result, error) = self.call(NostrConnectRequest::SignEvent(unsigned)).await?;
        if let Some(e) = error.filter(|e| !e.is_empty()) {
            return Err(e);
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
        let (tx, rx) = oneshot::channel();
        self.waiters.lock().unwrap().insert(id.clone(), tx);
        let content = self.client.nip44_encrypt(&self.signer, &msg.as_json()).map_err(|e| e.to_string())?;
        let ev = EventBuilder::new(Kind::NostrConnect, content).tag(Tag::public_key(self.signer)).finalize(&self.client).map_err(|e| e.to_string())?;
        let _ = self.out.send(format!("[\"EVENT\",{}]", ev.as_json()));
        match tokio::time::timeout(REQUEST_TIMEOUT, rx).await {
            Ok(Ok(r)) => Ok(r),
            _ => {
                self.waiters.lock().unwrap().remove(&id);
                Err("署名アプリから応答がありません".into())
            }
        }
    }
}

/// Connection to the signer relays. Responses addressed to the client key are
/// decrypted and routed to waiting requests.
fn spawn_transport(
    rt: &tokio::runtime::Handle,
    client: Keys,
    relays: Vec<String>,
    waiters: Waiters,
    auth_url: Arc<Mutex<Option<String>>>,
    // for nostrconnect://: first message from an unknown signer (pubkey, result)
    hello: Option<mpsc::UnboundedSender<(PublicKey, String)>>,
) -> mpsc::UnboundedSender<String> {
    let (out_tx, out_rx) = mpsc::unbounded_channel::<String>();
    let out_rx = Arc::new(tokio::sync::Mutex::new(out_rx));
    let (bcast, _) = tokio::sync::broadcast::channel::<String>(64);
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
                    let since = Timestamp::now().as_secs().saturating_sub(10);
                    let req = serde_json::json!(["REQ", "nip46", {"kinds": [24133], "#p": [me.to_hex()], "since": since}]).to_string();
                    if w.send(Message::text(req)).await.is_err() {
                        continue;
                    }
                    loop {
                        tokio::select! {
                            m = rx.recv() => match m {
                                Ok(m) => { if w.send(Message::text(m)).await.is_err() { break; } }
                                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                                Err(_) => return,
                            },
                            msg = r.next() => match msg {
                                Some(Ok(Message::Text(t))) => handle(t.as_str(), &client, &waiters, &auth_url, hello.as_ref()),
                                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                                _ => {}
                            },
                        }
                    }
                }
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(max_backoff);
            }
        });
    }
    out_tx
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
    if result.as_deref() == Some("auth_url") {
        *auth_url.lock().unwrap() = error;
        return;
    }
    if let Some(tx) = waiters.lock().unwrap().remove(&id) {
        let _ = tx.send((result, error));
        return;
    }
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
    let out = spawn_transport(rt, client.clone(), relays.clone(), waiters.clone(), auth_url.clone(), None);
    tokio::time::sleep(Duration::from_millis(800)).await;
    let mut s = RemoteSigner { client, signer: remote_signer_public_key, user: remote_signer_public_key, relays, out, waiters, auth_url };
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
    let out = spawn_transport(rt, client.clone(), relays.clone(), waiters.clone(), auth_url.clone(), Some(hello_tx));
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
            let mut s = RemoteSigner { client: client.clone(), signer, user: signer, relays: relays.clone(), out: out.clone(), waiters: waiters.clone(), auth_url: auth_url.clone() };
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
    let out = spawn_transport(rt, client.clone(), session.relays.clone(), waiters.clone(), auth_url.clone(), None);
    Ok(RemoteSigner { client, signer, user, relays: session.relays.clone(), out, waiters, auth_url })
}
