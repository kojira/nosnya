//! Private notification preferences are local. Only the three push relays see
//! batched read filters; no list event or additional publishing route is created.
use super::*;
use crate::store::FeedNote;
use std::collections::HashSet;
use std::sync::atomic::Ordering;

#[derive(Clone, Default, PartialEq)]
pub(super) struct Watches {
    owner: String,
    ids: HashSet<String>,
    // (option bits, inclusive registration time)
    authors: HashMap<String, (u8, u64)>,
}

impl Watches {
    fn matches(&self, n: &FeedNote) -> bool {
        if self.ids.contains(&n.id) {
            return n.pubkey != self.owner
                && matches!(n.kind, 1 | 42)
                && !n.tags.iter().any(|t| t.first().is_some_and(|k| k == "h"));
        }
        let Some(&(flags, since)) = self.authors.get(&n.pubkey) else {
            return false;
        };
        if n.created_at < since || n.tags.iter().any(|t| t.first().is_some_and(|k| k == "h")) {
            return false;
        }
        let mut events = n.tags.iter().filter(|t| {
            t.first().is_some_and(|k| k == "e")
                && t.get(1).is_some_and(|id| EventId::from_hex(id).is_ok())
        });
        match n.kind {
            1 => flags & 1 != 0 || events.all(|t| t.get(3).is_some_and(|m| m == "mention")),
            42 => flags & 2 != 0 && events.any(|t| t.get(3).is_some_and(|m| m == "root")),
            _ => false,
        }
    }

    fn filters(&self) -> Vec<serde_json::Value> {
        let mut filters = vec![];
        for kind in [1, 42] {
            let keys: Vec<_> = self
                .authors
                .iter()
                .filter(|(_, (flags, _))| kind == 1 || flags & 2 != 0)
                .map(|(k, _)| k)
                .collect();
            if let Some(since) = keys.iter().map(|k| self.authors[*k].1).min() {
                filters.push(serde_json::json!({"authors":keys,"kinds":[kind],"since":since}));
            }
        }
        if !self.ids.is_empty() {
            filters.push(serde_json::json!({"ids":self.ids,"kinds":[1,42],"since":Timestamp::now().as_secs().saturating_sub(7*86400)}));
        }
        filters
    }
}

impl Engine {
    pub(super) fn replace_watches(
        &self,
        owner: String,
        authors: HashMap<String, u8>,
        starts: HashMap<String, u64>,
        matches: Vec<String>,
        urls: &[String],
    ) {
        let mut next = Watches::default();
        let keys = self.keys.lock().unwrap();
        if authors.len() <= 128 && keys.as_ref().is_some_and(|k| k.pubkey().to_hex() == owner) {
            for (pk, flags) in authors {
                if let Some(&since) = starts.get(&pk) {
                    if pk != owner && flags <= 3 && PublicKey::from_hex(&pk).is_ok() && since > 0 {
                        next.authors.insert(pk, (flags, since));
                    }
                }
            }
            next.ids = matches
                .into_iter()
                .take(100)
                .filter(|i| EventId::from_hex(i).is_ok())
                .collect();
            if !next.authors.is_empty() || !next.ids.is_empty() {
                next.owner = owner;
            }
        }
        self.install_watches(next, urls);
    }

    pub(super) fn install_watches(&self, next: Watches, urls: &[String]) {
        let mut current = self.watches.lock().unwrap();
        if *current == next {
            return;
        }
        self.watch_pool.unsubscribe("watched");
        if next.authors.is_empty() && next.ids.is_empty() {
            self.watch_pool.set_relays(&[]);
        } else {
            let mut filters = next.filters();
            if !next.authors.is_empty() {
                let mut deletions = filters[0].clone();
                deletions["kinds"] = serde_json::json!([5]);
                filters.push(deletions);
            }
            if !next.ids.is_empty() {
                filters.push(serde_json::json!({"kinds":[5],"#e":next.ids,"since":Timestamp::now().as_secs().saturating_sub(7*86400)}));
            }
            let requests: Vec<_> = filters
                .into_iter()
                .map(|mut f| {
                    // Allow a one-second overlap at the registration boundary;
                    // the inclusive per-author check remains local.
                    f["since"] = f["since"].as_u64().unwrap().saturating_sub(1).into();
                    f["limit"] = 500.into();
                    f.to_string()
                })
                .collect();
            self.watch_pool.subscribe("watched", &requests);
            self.watch_pool.set_relays(urls);
        }
        *current = next;
        self.watch_gen.fetch_add(1, Ordering::AcqRel);
        self.dirty.store(true, Ordering::Release);
    }

    pub(super) fn render_feed(&self, name: &str, notes: Vec<FeedNote>) -> Vec<FeedRow> {
        if name != "notifications" {
            let mut rows = self.feed_rows(notes);
            self.fetch_mentioned_in(&rows);
            self.add_statuses(name, &mut rows, Timestamp::now().as_secs());
            return rows;
        }
        let watches = self.watches.lock().unwrap().clone();
        let watched: HashSet<_> = notes
            .iter()
            .filter(|n| watches.matches(n))
            .map(|n| n.id.clone())
            .collect();
        let mut rows = self.feed_rows(notes);
        self.fetch_mentioned_in(&rows);
        for row in &mut rows {
            row.watched = watched.contains(&row.id);
        }
        rows
    }

    pub(super) fn notification_notes(
        &self,
        base: &serde_json::Value,
        limit: u32,
        before: Option<u64>,
        after: Option<u64>,
    ) -> Vec<FeedNote> {
        let watches = self.watches.lock().unwrap().clone();
        let mut direct = if let Some(since) = after {
            self.store
                .feed_after(base, since, limit, Timestamp::now().as_secs())
                .unwrap_or_default()
        } else {
            self.store.feed(base, limit, before).unwrap_or_default()
        };
        if (watches.authors.is_empty() && watches.ids.is_empty())
            || base["#p"][0].as_str() != Some(&watches.owner)
        {
            return direct;
        }
        let mut seen: HashSet<_> = direct.iter().map(|n| n.id.clone()).collect();
        for mut f in watches.filters() {
            let start = f["since"].as_u64().unwrap();
            let rows = if let Some(since) = after {
                self.store
                    .feed_after(
                        &f,
                        since.max(start - 1),
                        limit.max(500),
                        Timestamp::now().as_secs(),
                    )
                    .unwrap_or_default()
            } else {
                if before.is_some_and(|b| b <= start) {
                    continue;
                }
                if let Some(end) = before {
                    f["until"] = end.into();
                }
                self.store
                    .feed(&f, limit.max(500), None)
                    .unwrap_or_default()
            };
            direct.extend(
                rows.into_iter()
                    .filter(|n| watches.matches(n) && seen.insert(n.id.clone())),
            );
        }
        direct.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
        if after.is_some() {
            direct.truncate(limit as usize);
        } else {
            direct.drain(..direct.len().saturating_sub(limit as usize));
        }
        direct
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_author_filters_and_unread_union() {
        let author = Keys::generate();
        let pk = author.public_key().to_hex();
        let dir = std::env::temp_dir().join(format!("watch-{}", pk));
        let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
        e.set_fallback_relays(vec!["ws://localhost:1/".into()]);
        e.configure_cluster(false);
        let keys = Keys::generate();
        let me = keys.public_key().to_hex();
        *e.keys.lock().unwrap() = Some(Signer::Local(keys));
        let start = Timestamp::now().as_secs() - 30;
        let watch = |flags| {
            e.replace_watches(
                me.clone(),
                HashMap::from([(pk.clone(), flags)]),
                HashMap::from([(pk.clone(), start)]),
                vec![],
                &[],
            )
        };
        let store = |kind: u16, text: &str, tags: Vec<Tag>, time| {
            let ev = EventBuilder::new(Kind::Custom(kind), text)
                .tags(tags)
                .custom_created_at(Timestamp::from_secs(time))
                .finalize(&author)
                .unwrap();
            e.store.ingest_own_event(&ev.as_json()).unwrap();
            ev.id.to_hex()
        };
        store(1, "before", vec![], start - 1);
        let id = store(1, "post", vec![], start);
        let root = Tag::parse(["e", &id, "", "root"]).unwrap();
        let reply = store(1, "reply", vec![root.clone()], start + 1);
        store(42, "chat", vec![root], start + 2);
        store(1, "both", vec![Tag::parse(["p", &me]).unwrap()], start + 3);
        let check = |expected: Vec<&str>| {
            let rows = e.feed("notifications".into(), 20, None);
            assert_eq!(
                rows.iter().map(|r| r.content.as_str()).collect::<Vec<_>>(),
                expected
            );
            assert_eq!(e.unread_notifications(start - 2), expected.len() as u32);
            assert_eq!(
                e.feed_after("notifications".into(), start - 2, 20)
                    .iter()
                    .map(|r| r.id.clone())
                    .collect::<Vec<_>>(),
                rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>()
            );
        };
        e.replace_watches(
            me.clone(),
            HashMap::new(),
            HashMap::new(),
            vec![reply.clone()],
            &[],
        );
        check(vec!["reply", "both"]);
        e.replace_watches(
            me.clone(),
            HashMap::from([(pk.clone(), 1)]),
            HashMap::from([(pk.clone(), start)]),
            vec![reply],
            &[],
        );
        check(vec!["post", "reply", "both"]);
        watch(0);
        check(vec!["post", "both"]);
        watch(1);
        check(vec!["post", "reply", "both"]);
        watch(2);
        check(vec!["post", "chat", "both"]);
        watch(3);
        check(vec!["post", "reply", "chat", "both"]);
        assert_eq!(e.unread_notifications(start + 3), 0);
        assert_eq!(e.feed("notifications".into(), 20, Some(start + 1)).len(), 1);
        e.set_muted_local(pk.clone(), true).unwrap();
        check(vec![]);
        e.set_muted_local(pk.clone(), false).unwrap();
        store(5, "", vec![Tag::parse(["e", &id]).unwrap()], start + 4);
        check(vec!["reply", "chat", "both"]);
        e.install_watches(Watches::default(), &[]);
        check(vec!["both"]);
        watch(0);
        e.logout();
        check(vec![]);
        assert!(e.watches.lock().unwrap().authors.is_empty());
    }
    #[test]
    #[ignore = "requires nak serve on loopback"]
    fn watched_posts_from_local_relay_only() {
        use std::process::{Child, Command, Stdio};
        struct Local(Child);
        impl Drop for Local {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port().to_string();
        drop(socket);
        let url = format!("ws://127.0.0.1:{port}/");
        let _local = Local(
            Command::new("nak")
                .args(["serve", "--port", &port])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let a = Keys::generate();
        let pk = a.public_key().to_hex();
        let e = Engine::new(
            std::env::temp_dir()
                .join(format!("watch-relay-{pk}"))
                .to_string_lossy()
                .into_owned(),
        )
        .unwrap();
        e.set_fallback_relays(vec!["ws://localhost:1/".into()]);
        e.configure_cluster(false);
        let me = Keys::generate();
        let owner = me.public_key().to_hex();
        *e.keys.lock().unwrap() = Some(Signer::Local(me));
        std::thread::sleep(Duration::from_millis(700));
        let ev = EventBuilder::new(Kind::TextNote, "local watch")
            .finalize(&a)
            .unwrap();
        let old = EventBuilder::new(Kind::TextNote, "history")
            .finalize(&a)
            .unwrap();
        e.rt.block_on(crate::relay::send_once(
            &url,
            &format!("[\"EVENT\",{}]", old.as_json()),
        ))
        .unwrap();
        e.replace_watches(
            owner,
            HashMap::from([(pk.clone(), 0)]),
            HashMap::from([(pk, ev.created_at.as_secs())]),
            vec![],
            std::slice::from_ref(&url),
        );
        std::thread::sleep(Duration::from_millis(600));
        e.rt.block_on(crate::relay::send_once(
            &url,
            &format!("[\"EVENT\",{}]", ev.as_json()),
        ))
        .unwrap();
        for _ in 0..50 {
            if e.unread_notifications(ev.created_at.as_secs() - 1) == 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let rows = e.feed("notifications".into(), 10, None);
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r.watched));
        assert!(rows.iter().any(|r| r.id == ev.id.to_hex()));
        assert!(!e.pool.urls().iter().any(|s| s.contains(&port)));
        e.install_watches(Watches::default(), &[]);
        assert!(e.watch_pool.urls().is_empty());
    }
}
