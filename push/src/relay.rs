use super::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{collections::HashSet, time::Duration};
use tokio::time::{sleep, timeout};
use tokio_tungstenite::{
    connect_async_with_config,
    tungstenite::{protocol::WebSocketConfig, Message},
};

impl App {
    pub(super) fn subscriptions(&self) -> rusqlite::Result<Vec<String>> {
        let db = self.db.lock().unwrap();
        let mut stmt = db.prepare("SELECT DISTINCT target FROM topic ORDER BY target")?;
        let mut people = vec![];
        let mut channels = vec![];
        for s in stmt.query_map([], |r| r.get::<_, String>(0))? {
            let s = s?;
            if let Some(person) = s.strip_prefix('p') {
                people.push(person.to_owned())
            } else if let Some(channel) = s.strip_prefix('e') {
                channels.push(channel.to_owned())
            }
        }
        let mut requests = vec![
            json!(["REQ","control",{"kinds":[REQUEST],"#p":[self.keys.public_key().to_hex()]}])
                .to_string(),
        ];
        let since = now().saturating_sub(120);
        for group in people.chunks(200) {
            requests.push(json!(["REQ",format!("p{}",requests.len()),{"kinds":[1,42],"#p":group,"since":since}]).to_string());
        }
        for group in channels.chunks(200) {
            requests.push(json!(["REQ",format!("e{}",requests.len()),{"kinds":[42],"#e":group,"since":since}]).to_string());
        }
        Ok(requests)
    }
    /// Only query indexed destinations present on this event. Never wait for APNs here.
    pub(super) fn receive(&self, event: Event) -> rusqlite::Result<usize> {
        let t = now();
        let created = event.created_at.as_secs();
        if !matches!(event.kind.as_u16(), 1 | 42)
            || created < t.saturating_sub(120)
            || created > t + 10
            || event.verify().is_err()
        {
            return Ok(0);
        }
        let mut targets = HashSet::new();
        let mut channel = None;
        for tag in event.tags.iter() {
            let fields = tag.as_slice();
            if fields.len() < 2 || !id(&fields[1]) {
                continue;
            }
            match fields[0].as_str() {
                "p" => {
                    targets.insert(format!("p{}", fields[1]));
                }
                "e" if event.kind.as_u16() == 42 && fields.get(3).is_some_and(|m| m == "root") => {
                    channel = Some(fields[1].clone());
                }
                _ => (),
            }
        }
        if event.kind.as_u16() == 42 {
            let Some(ref c) = channel else { return Ok(0) };
            targets.insert(format!("e{c}"));
        }
        if targets.is_empty() {
            return Ok(0);
        }
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        let event_id = event.id.to_hex();
        tx.execute("DELETE FROM seen WHERE expires<?", [t])?;
        if tx.execute(
            "INSERT OR IGNORE INTO seen VALUES(?,?)",
            params![event_id, t + 135],
        )? == 0
        {
            return Ok(0);
        }
        let mut delivered = HashSet::new();
        let mut query = tx.prepare_cached(
            "SELECT d.key,d.revision FROM topic AS r JOIN device AS d ON d.key=r.key
             WHERE r.target=? AND d.owner<>? AND d.since<=?",
        )?;
        let author = event.pubkey.to_hex();
        'targets: for target in targets {
            let mut rows = query.query(params![target, author, created])?;
            while let Some(row) = rows.next()? {
                let key: String = row.get(0)?;
                if delivered.contains(&key) {
                    continue;
                }
                let job = delivery::Job {
                    key: key.clone(),
                    revision: row.get(1)?,
                    event: event_id.clone(),
                    channel: channel.clone(),
                    verification: None,
                };
                if self.queue.try_send(job).is_err() {
                    eprintln!("push queue saturated; fan-out truncated");
                    break 'targets;
                }
                delivered.insert(key);
            }
        }
        drop(query);
        tx.commit()?;
        Ok(delivered.len())
    }
}

pub(super) async fn run(app: App, url: String) {
    let mut changes = app.changed.subscribe();
    loop {
        changes.borrow_and_update();
        let Ok(requests) = app.subscriptions() else {
            sleep(Duration::from_secs(5)).await;
            continue;
        };
        let cfg = WebSocketConfig::default()
            .max_message_size(Some(192 * 1024))
            .max_frame_size(Some(192 * 1024));
        let session = async {
            let (mut ws, _) = timeout(
                Duration::from_secs(10),
                connect_async_with_config(&url, Some(cfg), false),
            )
            .await
            .ok()?
            .ok()?;
            for req in requests {
                timeout(Duration::from_secs(5), ws.send(Message::Text(req.into())))
                    .await
                    .ok()?
                    .ok()?;
            }
            let mut heartbeat = tokio::time::interval(Duration::from_secs(30));
            let mut waiting = false;
            loop {
                tokio::select! {
                    _ = changes.changed() => return Some(()),
                    _ = heartbeat.tick() => {
                        if waiting { return None::<()>; }
                        waiting = true;
                        timeout(Duration::from_secs(5), ws.send(Message::Ping(Default::default())))
                            .await.ok()?.ok()?;
                    },
                    frame = ws.next() => match frame?.ok()? {
                        Message::Pong(_) => waiting = false,
                        Message::Close(_) => return None,
                        Message::Text(text) => {
                            let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
                            if v[0] == "CLOSED" { return None; }
                            if v[0] != "EVENT" { continue; }
                            let Ok(event) = Event::from_json(v[2].to_string()) else { continue };
                            if v[1]=="control" {
                                if let Some(ack)=app.control(&event){
                                    let msg=Message::Text(format!(r#"["EVENT",{}]"#,ack.as_json()).into());
                                    timeout(Duration::from_secs(5),ws.send(msg)).await.ok()?.ok()?;
                                }
                            } else if app.receive(event).is_err() { eprintln!("push routing failed"); }
                        },
                        _ => (),
                    }
                }
            }
        };
        let wait = if session.await.is_some() {
            Duration::from_millis(300)
        } else {
            Duration::from_secs(3)
        };
        sleep(wait).await;
    }
}
