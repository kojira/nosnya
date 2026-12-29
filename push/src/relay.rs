use super::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{collections::HashSet, time::Duration};
use tokio::time::{sleep, timeout};
use tokio_tungstenite::{
    connect_async_with_config,
    tungstenite::{protocol::WebSocketConfig, Message},
};

/// A larger message ends the connection for everyone. The relays take events of
/// up to 1 MiB, and a follow list of a few thousand people passes 192 KiB.
const MESSAGE_MAX: usize = 2 * 1024 * 1024;

impl App {
    pub(super) fn subscriptions(&self) -> rusqlite::Result<Vec<String>> {
        let db = self.db.lock().unwrap();
        let mut stmt = db.prepare("SELECT DISTINCT target FROM topic ORDER BY target")?;
        let mut authors = vec![];
        let mut people = vec![];
        let mut channels = vec![];
        for s in stmt.query_map([], |r| r.get::<_, String>(0))? {
            let s = s?;
            if let Some(author) = s.strip_prefix('a') {
                authors.push(author.to_owned())
            } else if let Some(person) = s.strip_prefix('p') {
                people.push(person.to_owned())
            } else if let Some(channel) = s.strip_prefix('e') {
                channels.push(channel.to_owned())
            }
        }
        let mut requests = vec![
            json!(["REQ","control",{"kinds":[REQUEST],"#p":[self.keys.public_key().to_hex()]}])
                .to_string(),
        ];
        let since = self.clock.now().saturating_sub(WINDOW);
        self.keyword_filters(&db, &mut requests, since)?;
        for group in authors.chunks(200) {
            requests.push(json!(["REQ",format!("a{}",requests.len()),{"kinds":[1,42],"authors":group,"since":since},{"kinds":[0],"authors":group}]).to_string());
        }
        for group in people.chunks(200) {
            requests.push(json!(["REQ",format!("p{}",requests.len()),{"kinds":[1,6,7,16,42],"#p":group,"since":since}]).to_string());
        }
        for group in channels.chunks(200) {
            requests.push(json!(["REQ",format!("e{}",requests.len()),{"kinds":[42],"#e":group,"since":since}]).to_string());
        }
        Ok(requests)
    }
    /// Only query indexed destinations present on this event. Never wait for APNs here.
    pub(super) fn receive(&self, event: Event) -> rusqlite::Result<usize> {
        let t = self.clock.now();
        let created = event.created_at.as_secs();
        if event.kind.as_u16() == 3 {
            self.contacts(&event)?;
            return Ok(0);
        }
        if event.kind.as_u16() == 0 {
            if created <= t + WINDOW
                && !event.tags.iter().any(|tag| tag.as_slice()[0] == "h")
                && event.verify().is_ok()
            {
                let watched = self
                    .db
                    .lock()
                    .unwrap()
                    .prepare("SELECT 1 FROM topic WHERE target=?")?
                    .exists([format!("a{}", event.pubkey.to_hex())])?;
                self.profiles.lock().unwrap().accept(&event, watched);
            }
            return Ok(0);
        }
        if !matches!(event.kind.as_u16(), 1 | 6 | 7 | 16 | 42)
            || event.tags.iter().any(|tag| tag.as_slice()[0] == "h")
            || created < t.saturating_sub(WINDOW)
            || created > t + WINDOW
            || event.verify().is_err()
        {
            return Ok(0);
        }
        let mut targets = HashSet::new();
        let mut channel = None;
        let kind = event.kind.as_u16();
        let linked = matches!(kind, 6 | 7 | 16);
        let mut original = None;
        let mut reply = false;
        for tag in event.tags.iter() {
            let fields = tag.as_slice();
            if fields.len() < 2 || !id(&fields[1]) {
                continue;
            }
            match fields[0].as_str() {
                "p" => {
                    // NIP-25: preceding tags can refer to ancestors. Only the last pair is the target.
                    if linked {
                        targets.clear();
                    }
                    targets.insert(format!("p{}", fields[1]));
                }
                "e" if kind == 1 && !fields.get(3).is_some_and(|m| m == "mention") => reply = true,
                "e" if linked => original = Some(fields[1].clone()),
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
        if linked && (targets.is_empty() || original.is_none()) {
            return Ok(0);
        }
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        let event_id = event.id.to_hex();
        tx.execute("DELETE FROM seen WHERE expires<?", [t])?;
        // Remember the event for as long as its own time stays acceptable, plus
        // ten minutes in case a correction moves this clock back.
        if tx.execute(
            "INSERT OR IGNORE INTO seen VALUES(?,?)",
            params![event_id, created + WINDOW + 600],
        )? == 0
        {
            return Ok(0);
        }
        let post = mutes::Post::new(&event, original.as_deref());
        let follows = self.follows.lock().unwrap();
        if !linked {
            self.keyword_hits(&tx, &event, &post, &follows, &mut targets)?;
        }
        let destination = original.unwrap_or(event_id);
        let media = media::Media::new(&event);
        let preview = delivery::Preview::new(&event, media.is_none());
        let reactor = (kind == 7 && media.is_some()).then_some(event.pubkey);
        let received = self.clock.millis();
        let mut delivered = HashSet::new();
        let mut query = tx.prepare_cached(
            "SELECT d.key,d.revision,b.session,EXISTS(SELECT 1 FROM topic WHERE target='images' AND key=d.key),d.owner FROM topic AS r JOIN device AS d ON d.key=r.key LEFT JOIN badge b ON b.key=d.key
             WHERE r.target=?1 AND d.owner<>?2 AND d.since<=?3 AND NOT EXISTS(SELECT 1 FROM muted WHERE key=d.key AND prefix=?4)",
        )?;
        let author = event.pubkey.to_hex();
        let watch = (!linked).then(|| {
            format!(
                "{}{author}",
                if kind == 42 {
                    'c'
                } else if reply {
                    'r'
                } else {
                    'a'
                }
            )
        });
        // Prefer the author preview when several conditions match one installation.
        'targets: for target in watch.into_iter().chain(targets) {
            let watched = matches!(target.as_bytes()[0], b'a' | b'c' | b'r' | b'k');
            let mut rows = query.query(params![target, author, created, muted_prefix(&author)])?;
            while let Some(row) = rows.next()? {
                let key: String = row.get(0)?;
                if delivered.contains(&key) {
                    continue;
                }
                let rich = row.get::<_, Option<String>>(2)?.is_some();
                if linked && !rich {
                    continue;
                }
                if post.hidden(&tx, &follows, &key, &row.get::<_, String>(4)?)? {
                    continue;
                }
                let Ok(slot) = self.queue.try_reserve() else {
                    eprintln!("push queue saturated; fan-out truncated");
                    break 'targets;
                };
                if rich {
                    tx.execute("INSERT INTO unread VALUES(?,?,1) ON CONFLICT(key,at_ms) DO UPDATE SET n=n+1",params![key,received])?;
                    tx.execute("UPDATE badge SET total=total+1 WHERE key=?", [&key])?;
                }
                let media = if row.get::<_, bool>(3)? {
                    media.clone()
                } else {
                    None
                };
                if (reactor.is_some() || media.is_some())
                    && self.profiles.lock().unwrap().request(&author)
                {
                    let _ = self.lookups.send(author.clone());
                }
                let job = delivery::Job {
                    reactor,
                    media,
                    key: key.clone(),
                    revision: row.get(1)?,
                    event: destination.clone(),
                    preview: if watched {
                        use nostr::prelude::ToBech32;
                        let name =
                            self.profiles
                                .lock()
                                .unwrap()
                                .name(&author)
                                .unwrap_or_else(|| {
                                    event
                                        .pubkey
                                        .to_bech32()
                                        .unwrap_or_else(|_| author.clone())
                                        .chars()
                                        .take(16)
                                        .collect()
                                });
                        preview.author(name)
                    } else {
                        preview.clone()
                    },
                    received,
                    channel: channel.clone(),
                    verification: None,
                };
                slot.send(job);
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
            .max_message_size(Some(MESSAGE_MAX))
            .max_frame_size(Some(MESSAGE_MAX));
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
            let mut lookups = app.lookups.subscribe();
            let mut batch = tokio::time::interval(Duration::from_millis(100));
            let mut waiting = false;
            loop {
                tokio::select! {
                    _ = changes.changed() => return Some(()),
                    _ = batch.tick() => {
                        let mut group=vec![];
                        while group.len()<100 {match lookups.try_recv(){Ok(pk)=>group.push(pk),Err(_)=>break}}
                        if !group.is_empty(){
                            let req=json!(["REQ","avatars",{"kinds":[0],"authors":group}]);
                            timeout(Duration::from_secs(3),ws.send(Message::Text(req.to_string().into()))).await.ok()?.ok()?;
                        }
                    },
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
                            if v[1]=="avatars" && v[0]=="CLOSED" {continue;}
                            if v[1]=="avatars" && v[0]=="EOSE" {
                                timeout(Duration::from_secs(3),ws.send(Message::Text(r#"["CLOSE","avatars"]"#.into()))).await.ok()?.ok()?;continue;
                            }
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
