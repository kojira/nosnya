use crate::push_wire::{open, Ack, RESPONSE};
use nostr::prelude::{Event, Keys, PublicKey};
// Dedicated short-lived sockets: never put control events in the feed DB,
// persistent publication outbox or general relay pool.
pub async fn exchange(
    mut ws: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    request: &Event,
    device: &Keys,
    service: PublicKey,
    revision: &str,
) -> Option<String> {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let req = serde_json::json!(["REQ","ack",{"kinds":[RESPONSE],"authors":[service.to_hex()],"#p":[device.public_key().to_hex()]}]);
    ws.send(Message::Text(req.to_string().into())).await.ok()?;
    let mut sent = false;
    while let Some(frame) = ws.next().await {
        let Message::Text(s) = frame.ok()? else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) else {
            continue;
        };
        if v[0] == "CLOSED" || v[0] == "NOTICE" {
            return None;
        }
        if v[1] != "ack" {
            continue;
        }
        if !sent && v[0] == "EOSE" {
            ws.send(Message::Text(
                format!(r#"["EVENT",{}]"#, request.as_json()).into(),
            ))
            .await
            .ok()?;
            sent = true;
        } else if sent && v[0] == "EVENT" {
            if s.len() > 16384 {
                continue;
            }
            let Ok(e) = Event::from_json(v[2].to_string()) else {
                continue;
            };
            if e.pubkey != service {
                continue;
            }
            let Some(ack) = open::<Ack>(device, &e, RESPONSE) else {
                continue;
            };
            if ack.event == request.id.to_hex()
                && ack.revision == revision
                && matches!(ack.status.as_str(), "ok" | "pending")
            {
                if let Some(ids) = ack.ids {
                    if ids.len() > 100
                        || ids
                            .iter()
                            .any(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()))
                    {
                        continue;
                    }
                    return Some(format!("inbox:{}", ids.join(",")));
                }
                return Some(ack.status);
            }
        }
    }
    None
}
