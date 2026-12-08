//! Relay pool: one tokio task per relay, reconnect with backoff, shared
//! subscriptions replayed on every (re)connect. Incoming EVENTs go straight
//! into nostrdb as raw JSON; nothing is parsed on this path.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

use crate::store::Store;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnState {
    Connecting,
    Connected,
    Disconnected,
}

#[derive(Debug, Clone)]
pub struct RelayStatus {
    pub url: String,
    pub state: ConnState,
    /// time to open the WebSocket, last successful connect
    pub connect_ms: Option<u32>,
    /// do not send events until this instant (after `rate-limited:` / `blocked:`)
    pub backoff_until: Option<Instant>,
    pub last_error: Option<String>,
}

enum Cmd {
    Send(String),
    Stop,
}

struct Handle {
    tx: mpsc::UnboundedSender<Cmd>,
    status: Arc<Mutex<RelayStatus>>,
}

/// How long to stop sending to a relay that answered `rate-limited:` or `blocked:`.
pub const SEND_BACKOFF: Duration = Duration::from_secs(120);

pub struct RelayPool {
    rt: tokio::runtime::Handle,
    store: Arc<Store>,
    relays: Mutex<BTreeMap<String, Handle>>,
    /// sub id -> filters JSON array body, e.g. `{"kinds":[42]},{"kinds":[40]}`
    subs: Arc<Mutex<BTreeMap<String, String>>>,
    /// called whenever a relay changes state
    on_change: Arc<dyn Fn() + Send + Sync>,
}

impl RelayPool {
    pub fn new(rt: tokio::runtime::Handle, store: Arc<Store>, on_change: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self { rt, store, relays: Mutex::new(BTreeMap::new()), subs: Arc::new(Mutex::new(BTreeMap::new())), on_change }
    }

    /// Connect to exactly these relays: start new ones, stop the others.
    pub fn set_relays(&self, urls: &[String]) {
        let mut relays = self.relays.lock().unwrap();
        relays.retain(|url, h| {
            let keep = urls.contains(url);
            if !keep {
                let _ = h.tx.send(Cmd::Stop);
            }
            keep
        });
        for url in urls {
            if relays.contains_key(url) {
                continue;
            }
            let (tx, rx) = mpsc::unbounded_channel();
            let status = Arc::new(Mutex::new(RelayStatus {
                url: url.clone(),
                state: ConnState::Connecting,
                connect_ms: None,
                backoff_until: None,
                last_error: None,
            }));
            self.rt.spawn(run_relay(url.clone(), rx, status.clone(), self.store.clone(), self.subs.clone(), self.on_change.clone()));
            relays.insert(url.clone(), Handle { tx, status });
        }
        drop(relays);
        (self.on_change)();
    }

    pub fn urls(&self) -> Vec<String> {
        self.relays.lock().unwrap().keys().cloned().collect()
    }

    pub fn statuses(&self) -> Vec<RelayStatus> {
        self.relays.lock().unwrap().values().map(|h| h.status.lock().unwrap().clone()).collect()
    }

    /// Open (or replace) a subscription on every relay, now and after reconnects.
    /// `filters` is a list of filter JSON objects.
    pub fn subscribe(&self, sub_id: &str, filters: &[String]) {
        let body = filters.join(",");
        let msg = format!("[\"REQ\",{},{body}]", json_str(sub_id));
        self.subs.lock().unwrap().insert(sub_id.to_string(), body);
        self.broadcast(&msg);
    }

    /// One-shot request: sent to connected relays now, not replayed on reconnect.
    pub fn request_once(&self, sub_id: &str, filters: &[String]) {
        self.broadcast(&format!("[\"REQ\",{},{}]", json_str(sub_id), filters.join(",")));
    }

    pub fn unsubscribe(&self, sub_id: &str) {
        self.subs.lock().unwrap().remove(sub_id);
        self.broadcast(&format!("[\"CLOSE\",{}]", json_str(sub_id)));
    }

    /// Send a signed event to every relay that is connected and not backing off.
    /// Returns the urls it was sent to.
    pub fn publish(&self, event_json: &str) -> Vec<String> {
        let msg = format!("[\"EVENT\",{event_json}]");
        let now = Instant::now();
        let relays = self.relays.lock().unwrap();
        let mut sent = vec![];
        for (url, h) in relays.iter() {
            let st = h.status.lock().unwrap();
            if st.state != ConnState::Connected || st.backoff_until.is_some_and(|t| t > now) {
                continue;
            }
            drop(st);
            if h.tx.send(Cmd::Send(msg.clone())).is_ok() {
                sent.push(url.clone());
            }
        }
        sent
    }

    fn broadcast(&self, msg: &str) {
        for h in self.relays.lock().unwrap().values() {
            let _ = h.tx.send(Cmd::Send(msg.to_string()));
        }
    }
}

fn json_str(s: &str) -> String {
    serde_json::Value::String(s.to_string()).to_string()
}

async fn run_relay(
    url: String,
    mut rx: mpsc::UnboundedReceiver<Cmd>,
    status: Arc<Mutex<RelayStatus>>,
    store: Arc<Store>,
    subs: Arc<Mutex<BTreeMap<String, String>>>,
    on_change: Arc<dyn Fn() + Send + Sync>,
) {
    let mut backoff = Duration::from_secs(1);
    let set = |f: &dyn Fn(&mut RelayStatus)| {
        f(&mut status.lock().unwrap());
        on_change();
    };
    loop {
        set(&|s| s.state = ConnState::Connecting);
        let started = Instant::now();
        let conn = tokio::time::timeout(Duration::from_secs(10), tokio_tungstenite::connect_async(url.as_str())).await;
        match conn {
            Ok(Ok((ws, _))) => {
                let ms = started.elapsed().as_millis() as u32;
                set(&|s| {
                    s.state = ConnState::Connected;
                    s.connect_ms = Some(ms);
                    s.last_error = None;
                });
                backoff = Duration::from_secs(1);
                let (mut w, mut r) = ws.split();
                let reqs: Vec<String> = subs
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|(id, body)| format!("[\"REQ\",{},{body}]", json_str(id)))
                    .collect();
                let mut ok = true;
                for q in reqs {
                    if w.send(Message::text(q)).await.is_err() {
                        ok = false;
                        break;
                    }
                }
                while ok {
                    tokio::select! {
                        cmd = rx.recv() => match cmd {
                            Some(Cmd::Send(m)) => {
                                if w.send(Message::text(m)).await.is_err() { break; }
                            }
                            Some(Cmd::Stop) | None => {
                                let _ = w.close().await;
                                return;
                            }
                        },
                        msg = r.next() => match msg {
                            Some(Ok(Message::Text(t))) => handle_message(t.as_str(), &store, &status),
                            Some(Ok(Message::Close(_))) | None => break,
                            Some(Ok(_)) => {}
                            Some(Err(e)) => {
                                let e = e.to_string();
                                set(&|s| s.last_error = Some(e.clone()));
                                break;
                            }
                        },
                    }
                }
            }
            Ok(Err(e)) => {
                let e = e.to_string();
                set(&|s| s.last_error = Some(e.clone()));
            }
            Err(_) => set(&|s| s.last_error = Some("connect timeout".into())),
        }
        set(&|s| s.state = ConnState::Disconnected);
        // wait before reconnecting, but still obey Stop
        let sleep = tokio::time::sleep(backoff);
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                _ = &mut sleep => break,
                cmd = rx.recv() => match cmd {
                    Some(Cmd::Stop) | None => return,
                    Some(Cmd::Send(_)) => {} // dropped while offline; subs are replayed on connect
                },
            }
        }
        backoff = (backoff * 2).min(Duration::from_secs(60));
    }
}

fn handle_message(text: &str, store: &Store, status: &Mutex<RelayStatus>) {
    if text.starts_with("[\"EVENT\"") {
        let _ = store.ingest_relay_message(text);
    } else if text.starts_with("[\"OK\"") {
        // ["OK", <id>, false, "rate-limited: ..."]
        if let Ok(serde_json::Value::Array(a)) = serde_json::from_str::<serde_json::Value>(text) {
            let accepted = a.get(2).and_then(|v| v.as_bool()).unwrap_or(true);
            let reason = a.get(3).and_then(|v| v.as_str()).unwrap_or("");
            if !accepted && (reason.starts_with("rate-limited:") || reason.starts_with("blocked:")) {
                let mut s = status.lock().unwrap();
                s.backoff_until = Some(Instant::now() + SEND_BACKOFF);
                s.last_error = Some(reason.to_string());
            }
        }
    }
}
