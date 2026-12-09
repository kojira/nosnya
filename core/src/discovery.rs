//! Fetch and verify operator reports (NIP-66 kind 30166) for a cluster.

use std::collections::HashMap;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use nostr::prelude::*;
use tokio_tungstenite::tungstenite::Message;

use crate::cluster::{self, Report, KIND_ANNOUNCE, KIND_DISCOVERY};

/// Reports and announcements collected from seed relays.
#[derive(Default)]
pub struct Collected {
    pub reports: Vec<(Event, Report)>,
    /// pubkey -> frequency seconds (kind 10166)
    pub frequency: HashMap<String, u64>,
}

/// Ask `seed` for kind 30166 with `#C: [cluster]` (or all if `cluster` is None)
/// and kind 10166, until EOSE or timeout. Events with bad signatures are dropped.
pub async fn fetch_reports(seed: &str, cluster: Option<&str>, out: &mut Collected) -> Result<(), String> {
    let (mut ws, _) = tokio::time::timeout(Duration::from_secs(8), crate::tls::connect_ws(seed))
        .await
        .map_err(|_| "timeout".to_string())?
        .map_err(|e| e.to_string())?;
    let f1 = match cluster {
        Some(c) => serde_json::json!({"kinds": [KIND_DISCOVERY], "#C": [c], "limit": 200}),
        None => serde_json::json!({"kinds": [KIND_DISCOVERY], "limit": 200}),
    };
    let f2 = serde_json::json!({"kinds": [KIND_ANNOUNCE], "limit": 200});
    ws.send(Message::text(serde_json::json!(["REQ", "rd", f1, f2]).to_string())).await.map_err(|e| e.to_string())?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        let msg = match tokio::time::timeout_at(deadline, ws.next()).await {
            Ok(Some(Ok(m))) => m,
            _ => break,
        };
        let Message::Text(t) = msg else { continue };
        let v: serde_json::Value = match serde_json::from_str(t.as_str()) {
            Ok(v) => v,
            Err(_) => continue,
        };
        match v.get(0).and_then(|x| x.as_str()) {
            Some("EOSE") => break,
            Some("EVENT") => {
                let Some(ev) = v.get(2).and_then(|e| Event::from_json(e.to_string()).ok()) else { continue };
                if ev.verify().is_err() {
                    continue;
                }
                let k = ev.kind.as_u16();
                if k == KIND_ANNOUNCE {
                    if let Some(f) = ev.tags.iter().find(|t| t.as_slice().first().map(String::as_str) == Some("frequency")).and_then(|t| t.content()).and_then(|s| s.parse().ok()) {
                        out.frequency.insert(ev.pubkey.to_hex(), f);
                    }
                } else if k == KIND_DISCOVERY {
                    let tags: Vec<Vec<String>> = ev.tags.iter().map(|t| t.as_slice().to_vec()).collect();
                    let r = cluster::parse_report(&ev.pubkey.to_hex(), ev.created_at.as_secs(), &tags);
                    if !out.reports.iter().any(|(e, _)| e.id == ev.id) {
                        out.reports.push((ev, r));
                    }
                }
            }
            _ => {}
        }
    }
    let _ = ws.close(None).await;
    Ok(())
}

/// NIP-11 `self` of a relay (cached by the caller). Blocking; run off the async threads.
pub fn fetch_nip11_self(relay_url: &str) -> Option<String> {
    let http = relay_url.replacen("wss://", "https://", 1).replacen("ws://", "http://", 1);
    let agent: ureq::Agent = ureq::Agent::config_builder().tls_config(crate::tls::ureq_tls())
        .timeout_global(Some(Duration::from_secs(6)))
        .build()
        .into();
    let body = agent.get(&http).header("Accept", "application/nostr+json").call().ok()?.body_mut().read_to_string().ok()?;
    let v: serde_json::Value = serde_json::from_str(&body).ok()?;
    v.get("self").and_then(|s| s.as_str()).map(|s| s.to_lowercase())
}

/// Keep only operator reports: signed by the `self` key of the relay in `d`.
/// `nip11_self` is a url -> self cache filled on demand.
pub fn verified(collected: &Collected, nip11_self: &mut HashMap<String, Option<String>>) -> Vec<Report> {
    let mut out = vec![];
    for (_, r) in &collected.reports {
        let Some(url) = r.url.as_deref() else { continue };
        let s = nip11_self.entry(url.to_string()).or_insert_with(|| fetch_nip11_self(url));
        if s.as_deref() == Some(r.pubkey.as_str()) {
            out.push(r.clone());
        }
    }
    out
}
