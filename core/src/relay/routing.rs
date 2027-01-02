//! NIP-65 delivery of signed public notes, channel messages and badges.
use super::{auth, RelayPool};
use crate::{cluster::normalize_relay_url, store::FeedNote};
use futures_util::{stream, SinkExt, StreamExt};
use nostr::prelude::Event;
use std::{collections::BTreeSet, net::IpAddr, sync::Arc, time::Duration};
use tokio::{net::{lookup_host, TcpStream}, sync::{mpsc, Semaphore}, time::{sleep, timeout}};
use tokio_tungstenite::{client_async_tls_with_config, tungstenite::Message, Connector, MaybeTlsStream, WebSocketStream};

struct Lane {
    posts: Arc<Semaphore>,
    sockets: Semaphore,
}

impl Default for Lane {
    fn default() -> Self {
        Self { posts: Arc::new(Semaphore::new(16)), sockets: Semaphore::new(6) }
    }
}

/// Logins may wait for the signer app: they never hold up the other posts.
#[derive(Default)]
pub(super) struct Routes {
    ordinary: Lane,
    login: Lane,
}

impl Routes {
    fn lane(&self, protected: bool) -> &Lane {
        if protected { &self.login } else { &self.ordinary }
    }
}

/// Post id, EVENT message, the author's relay list, relays still missing it,
/// the author, and whether it is protected.
type Unsent = (String, String, Option<String>, Urls, String, bool);

#[cfg(test)]
mod tests;

type Urls = BTreeSet<String>;

fn destinations(list: &FeedNote, direction: &str) -> Urls {
    list.tags.iter().filter(|t| {
        t.first().is_some_and(|k| k == "r") && t.get(2).is_none_or(|m| m == direction || m.is_empty())
    }).filter_map(|t| normalize_relay_url(t.get(1)?)).collect()
}

impl RelayPool {
    /// Whether `event` is protected; if so it is followed, to say when no relay takes it.
    fn follow_protected(&self, event: &Event) -> (bool, Option<auth::Busy>) {
        let protected = event.tags.iter().any(|t| t.as_slice().first().is_some_and(|k| k == "-"));
        (protected, protected.then(|| self.deliveries.begin(&event.id.to_hex(), &self.on_change)))
    }

    pub(crate) fn publish_signed(self: &Arc<Self>, event: &Event, json: &str) -> Vec<String> {
        let (protected, busy) = self.follow_protected(event);
        if !matches!(event.kind.as_u16(), 1 | 8 | 42 | 10001 | 10003 | 10008 | 30008 | 30009 | 30315) {
            return self.publish(json);
        }
        let author = event.pubkey.to_hex();
        let list = self.store.relay_metadata(&author);
        let pool: Urls = self.urls().into_iter().collect();
        let writes = list.as_ref().filter(|l| !destinations(l, "read").is_empty() || !destinations(l, "write").is_empty())
            .map(|l| destinations(l, "write")).unwrap_or_else(|| pool.clone());
        let metadata = list.and_then(|l| self.store.event_json(&l.id)).map(|s| format!(r#"["EVENT",{s}]"#));
        let pooled: Urls = writes.intersection(&pool).cloned().collect();
        let sent = self.publish_to(json, &pooled, metadata.as_deref(), metadata.is_none());
        // Cluster mode or a recently changed list may leave some writes outside the pool.
        let extra: Urls = writes.difference(&pool).cloned().collect();
        // pins and bookmarks are for their owner's relays, whoever the tags name
        let people: BTreeSet<_> = event.tags.public_keys().filter(|pk| pk != &event.pubkey && !matches!(event.kind.as_u16(), 10001 | 10003)).map(|pk| pk.to_hex()).collect();
        if people.is_empty() && extra.is_empty() { return sent; }
        let Ok(permit) = self.routes.lane(protected).posts.clone().try_acquire_owned() else { return sent };
        let msg = format!(r#"["EVENT",{json}]"#);
        let id = event.id.to_hex();
        let this = self.clone();
        self.rt.spawn(async move {
            let (_permit, _busy) = (permit, busy);
            // Never make an author's delivery depend on a recipient metadata query.
            let recipients = async {
                let mut inboxes = Urls::new();
                this.inboxes(people, &mut inboxes).await;
                inboxes.retain(|url| !writes.contains(url));
                this.send_extras(inboxes, &msg, &id, metadata.as_deref(), &author, protected).await;
            };
            tokio::join!(this.send_extras(extra, &msg, &id, metadata.as_deref(), &author, protected), recipients);
        });
        sent
    }

    /// `pubkey`'s write relays (NIP-65, else the pool), sorted.
    pub(crate) fn write_relays(&self, pubkey: &str) -> Vec<String> {
        let list = self.store.relay_metadata(pubkey);
        let writes = list.as_ref().map(|l| destinations(l, "write")).filter(|w| !w.is_empty());
        writes.unwrap_or_else(|| self.urls().into_iter().collect()).into_iter().collect()
    }

    /// A poll or poll response (NIP-88): our write relays (NIP-65, else the
    /// pool) and the poll's own relays.
    pub(crate) fn publish_poll_response(self: &Arc<Self>, event: &Event, json: &str, poll_relays: &[String]) -> Vec<String> {
        let (protected, busy) = self.follow_protected(event);
        let pool: Urls = self.urls().into_iter().collect();
        let list = self.store.relay_metadata(&event.pubkey.to_hex());
        let mut targets = list.as_ref().map(|l| destinations(l, "write")).filter(|w| !w.is_empty()).unwrap_or_else(|| pool.clone());
        targets.extend(poll_relays.iter().filter_map(|u| normalize_relay_url(u)));
        let pooled: Urls = targets.intersection(&pool).cloned().collect();
        let sent = self.publish_to(json, &pooled, None, false);
        let extra: Urls = targets.difference(&pool).cloned().collect();
        if extra.is_empty() { return sent; }
        let Ok(permit) = self.routes.lane(protected).posts.clone().try_acquire_owned() else { return sent };
        let msg = format!(r#"["EVENT",{json}]"#);
        let id = event.id.to_hex();
        let author = event.pubkey.to_hex();
        let this = self.clone();
        self.rt.spawn(async move {
            let (_permit, _busy) = (permit, busy);
            this.send_extras(extra, &msg, &id, None, &author, protected).await;
        });
        sent
    }

    /// After changing relays: events nobody has accepted yet and that wait only for
    /// relays we left go to the new ones, or, when their relays were chosen for
    /// them (NIP-65), straight to those.
    pub(crate) fn carry_unsent(self: &Arc<Self>) {
        let pool: Urls = self.urls().into_iter().collect();
        if pool.is_empty() { return; }
        let mut chosen = vec![];
        let mut any = vec![];
        for (id, e) in self.outbox.lock().unwrap().iter() {
            if e.accepted_somewhere || e.created.elapsed() >= super::OUTBOX_TTL || !e.missing.is_disjoint(&pool) { continue; }
            if e.any_relay {
                // ["EVENT",<json>]
                any.extend(e.msg.strip_prefix("[\"EVENT\",").and_then(|m| m.strip_suffix(']')).map(str::to_owned));
            } else {
                chosen.push((id.clone(), e.msg.clone(), e.metadata.clone(), e.missing.clone(), e.author.clone(), e.protected));
            }
        }
        for json in any { self.publish(&json); }
        if chosen.is_empty() { return; }
        let this = self.clone();
        self.rt.spawn(async move {
            // one waiting for the signer app does not hold up the rest
            let (protected, ordinary): (Vec<_>, Vec<_>) = chosen.into_iter().partition(|c| c.5);
            let send = |posts: Vec<Unsent>| async {
                for (id, msg, metadata, urls, author, protected) in posts {
                    let _busy = if protected { this.deliveries.resume(&id, &this.on_change) } else { None };
                    this.send_extras(urls, &msg, &id, metadata.as_deref(), &author, protected).await;
                }
            };
            tokio::join!(send(ordinary), send(protected));
        });
    }

    fn delivered(&self, url: &str, id: &str) {
        self.deliveries.remove(id);
        let mut accepted = self.accepted.lock().unwrap();
        if accepted.len() > 5000 { accepted.clear(); }
        let targets = accepted.entry(id.to_owned()).or_default();
        if !targets.iter().any(|t| t == url) { targets.push(url.to_owned()); }
        if let Some(entry) = self.outbox.lock().unwrap().get_mut(id) { entry.accepted_somewhere = true; }
    }

    async fn send_extras(self: &Arc<Self>, urls: Urls, msg: &str, id: &str, metadata: Option<&str>, author: &str, protected: bool) {
        let deliveries = stream::iter(urls.into_iter().take(64)).for_each_concurrent(4, |url| async move {
            let Ok(_socket) = self.routes.lane(protected).sockets.acquire().await else { return };
            let accepted = if protected {
                self.deliver_with_login(&url, msg, id, metadata, author).await
            } else {
                timeout(Duration::from_secs(6), deliver(&url, msg, id, metadata)).await.ok().flatten()
            };
            if accepted == Some(false) && !protected {
                // the others do not wait for a login
                let this = self.clone();
                let (msg, id, metadata, author) = (msg.to_owned(), id.to_owned(), metadata.map(str::to_owned), author.to_owned());
                self.rt.spawn(async move {
                    let Ok(_socket) = this.routes.login.sockets.acquire().await else { return };
                    if this.deliver_with_login(&url, &msg, &id, metadata.as_deref(), &author).await == Some(true) { this.delivered(&url, &id); }
                });
                return;
            }
            if accepted == Some(true) {
                self.delivered(&url, id);
            } else if accepted == Some(false) {
                self.deliveries.refused(id);
            }
        });
        if protected {
            // each one ends by itself; only the signer app may take longer
            deliveries.await;
        } else {
            let _ = timeout(Duration::from_secs(20), deliveries).await;
        }
    }

    /// `deliver`, logging in when the relay asks. None: it could not be reached.
    async fn deliver_with_login(&self, url: &str, msg: &str, id: &str, metadata: Option<&str>, author: &str) -> Option<bool> {
        let wait = Duration::from_secs(6);
        let mut ws = timeout(wait, async {
            let mut ws = open(url).await?;
            ws.send(Message::text(msg.to_owned())).await.ok()?;
            if let Some(list) = metadata { ws.send(Message::text(list.to_owned())).await.ok()?; }
            Some(ws)
        }).await.ok()??;
        let mut session = auth::Session::default();
        let (sign_tx, mut signed) = mpsc::unbounded_channel::<auth::Signed>();
        let mut quiet = tokio::time::Instant::now() + wait;
        loop {
            let steps = tokio::select! {
                Some((author, event)) = signed.recv() => session.signed(&author, event),
                _ = auth::until((!session.signing()).then_some(quiet)) => {
                    let _ = ws.close(None).await;
                    return session.deadline().map(|_| false);
                }
                frame = ws.next() => {
                    let Some(Ok(frame)) = frame else { return None };
                    let Message::Text(text) = frame else { continue };
                    match session.message(&text) {
                        Some(steps) => steps,
                        None => {
                            let Ok(reply) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
                            if reply[0] != "OK" || reply[1] != id { continue; }
                            let reason = reply[3].as_str().unwrap_or_default();
                            let accepted = reply[2] == true || reason.starts_with("duplicate:");
                            if accepted || !reason.starts_with("auth-required:") {
                                let _ = ws.close(None).await;
                                return Some(accepted);
                            }
                            session.required(auth::Held { id: id.to_owned(), msg: msg.to_owned(), author: author.to_owned() })
                        }
                    }
                }
            };
            for step in steps {
                quiet = tokio::time::Instant::now() + wait;
                match step {
                    auth::Step::Sign { author, challenge } => self.auth.sign(&self.rt, url, author, challenge, &sign_tx, &self.on_change),
                    auth::Step::Send(m) => ws.send(Message::text(m)).await.ok()?,
                    auth::Step::Refuse(_) => {
                        let _ = ws.close(None).await;
                        return Some(false);
                    }
                    // nothing is read here
                    auth::Step::Unread(_) | auth::Step::AskAgain => {}
                }
            }
        }
    }

    async fn inboxes(&self, people: BTreeSet<String>, extra: &mut Urls) {
        let mut missing = Vec::new();
        // nostrdb keeps the latest verified replaceable events across launches.
        for person in people {
            if let Some(list) = self.store.relay_metadata(&person) {
                extra.extend(destinations(&list, "read"));
            } else {
                missing.push(person);
            }
        }
        if missing.is_empty() { return; }
        let filters: Vec<_> = missing.chunks(300).map(|authors| {
            serde_json::json!({"authors": authors, "kinds":[10002], "limit":authors.len()}).to_string()
        }).collect();
        let (count, _) = self.query(&filters, Duration::from_secs(3)).await;
        if count == 0 { return; }
        // EOSE may beat the asynchronous database writer.
        for _ in 0..20 {
            missing.retain(|pk| {
                let Some(list) = self.store.relay_metadata(pk) else { return true };
                extra.extend(destinations(&list, "read"));
                false
            });
            if missing.is_empty() { break; }
            sleep(Duration::from_millis(20)).await;
        }
    }
}

pub(crate) fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(ip.is_private() || ip.is_link_local() || ip.is_loopback() || ip.is_documentation()
                || a == 0 || a >= 224 || (a == 100 && (64..128).contains(&b))
                || (a == 198 && matches!(b, 18 | 19)) || (a == 192 && ((b == 0 && c == 0) || (b == 88 && c == 99))))
        }
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            (0x2000..0x4000).contains(&a) && a != 0x2002 && !(a == 0x2001 && (b < 0x200 || b == 0xdb8)) && (a & 0xfff0 != 0x3ff0)
        }
    }
}

// Relay addresses are supplied by strangers. Pin the checked address for TCP,
// use the original hostname for TLS, and never follow redirects.
async fn open(url: &str) -> Option<WebSocketStream<MaybeTlsStream<TcpStream>>> {
    let u = url::Url::parse(url).ok()?;
    let host = u.host_str()?.trim_matches(['[', ']']);
    let local_test = cfg!(test) && host == "127.0.0.1" && u.scheme() == "ws";
    if (!local_test && u.scheme() != "wss") || !u.username().is_empty() || u.password().is_some() { return None; }
    let addresses: Vec<_> = lookup_host((host, u.port_or_known_default()?)).await.ok()?
        .filter(|a| local_test || public_ip(a.ip())).take(8).collect();
    let tcp = TcpStream::connect(addresses.as_slice()).await.ok()?;
    let tls = Connector::Rustls(crate::tls::client_config());
    let config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
        .max_message_size(Some(16384)).max_frame_size(Some(16384));
    Some(client_async_tls_with_config(url, tcp, Some(config), Some(tls)).await.ok()?.0)
}

/// Some(false): the relay wants a login. None: not delivered.
async fn deliver(url: &str, msg: &str, id: &str, metadata: Option<&str>) -> Option<bool> {
    let mut ws = open(url).await?;
    ws.send(Message::text(msg.to_owned())).await.ok()?;
    if let Some(list) = metadata { ws.send(Message::text(list.to_owned())).await.ok()?; }
    while let Some(Ok(frame)) = ws.next().await {
        if let Message::Text(text) = frame {
            if let Ok(reply) = serde_json::from_str::<serde_json::Value>(&text) {
                if reply[0] == "OK" && reply[1] == id {
                    let _ = ws.close(None).await;
                    let reason = reply[3].as_str().unwrap_or_default();
                    let accepted = reply[2] == true || reason.starts_with("duplicate:");
                    return (accepted || reason.starts_with("auth-required:")).then_some(accepted);
                }
            }
        }
    }
    None
}
