//! Going back in a timeline or a channel without holes. What is stored on the
//! device is only what happened to arrive, so a stored page can miss posts in
//! between. Here we remember which stretches of time the relays have answered
//! for; the app shows older rows only down to there and asks for the next one.
use super::*;
use crate::relay::PageAnswer;

const LIMIT: usize = 200;
/// Authors per filter: each gets its own LIMIT.
const AUTHORS: usize = 500;
/// A relay that sends fewer than this had no more (relay caps are well above it).
const FEW: usize = 50;
const TIMEOUT: Duration = Duration::from_secs(10);

/// Stretches [from, to) of time already asked about, newest first, not touching.
#[derive(Clone, Default)]
pub(crate) struct Spans(pub(super) Vec<(u64, u64)>);

impl Spans {
    pub(super) fn add(&mut self, from: u64, to: u64) {
        if from >= to {
            return;
        }
        let (mut from, mut to) = (from, to);
        self.0.retain(|s| {
            let apart = s.1 < from || s.0 > to;
            if !apart {
                from = from.min(s.0);
                to = to.max(s.1);
            }
            apart
        });
        self.0.push((from, to));
        self.0.sort_by_key(|s| std::cmp::Reverse(s.0));
    }

    /// How far back everything just before `before` is known (`before`: nothing is).
    fn down_from(&self, before: u64) -> u64 {
        self.0.iter().find(|s| s.0 < before && before <= s.1).map_or(before, |s| s.0)
    }

    /// Up to where (exclusive) everything after `after` is known (`after + 1`: nothing is).
    fn up_from(&self, after: u64) -> u64 {
        self.0.iter().find(|s| s.0 <= after + 1 && after + 1 < s.1).map_or(after + 1, |s| s.1)
    }

    /// The newest stretch inside [from, to) not asked about yet.
    pub(super) fn newest_gap(&self, from: u64, to: u64) -> Option<(u64, u64)> {
        let mut to = to;
        for s in &self.0 {
            if s.0 >= to {
                continue;
            }
            if s.1 < to {
                return (from < to).then_some((from.max(s.1), to));
            }
            to = s.0;
        }
        (from < to).then_some((from, to))
    }

    /// Where the next known stretch above `after` starts.
    fn next_above(&self, after: u64) -> Option<u64> {
        self.0.iter().map(|s| s.0).filter(|from| *from > after + 1).min()
    }
}

/// How far back a page that ends before `before` is complete: the relay that got
/// least far decides. None when no relay answered.
pub(super) fn covered(answers: &[PageAnswer], before: u64) -> Option<u64> {
    answers
        .iter()
        // cut short by the clock, a long answer still says how far it got
        .filter(|a| a.complete || a.events.len() >= FEW)
        .map(|a| {
            if a.events.len() < FEW {
                return 0;
            }
            // the oldest second may be cut in the middle
            let oldest = a.events.iter().map(|e| e.1).min().unwrap_or(0);
            (oldest + 1).min(before.saturating_sub(1))
        })
        .max()
}

#[uniffi::export]
impl Engine {
    /// How far back the list is known to have no holes, going down from `before`
    /// (exclusive). `before` itself: not asked yet. 0: to the very beginning.
    /// `name`: a feed name, or "ch:<channel id>".
    pub fn history_covered(&self, name: String, before: u64) -> u64 {
        self.history.lock().unwrap().get(&self.history_key(&name)).map_or(before, |s| s.down_from(before))
    }

    /// Ask relays for the part of the list just before `before` and store it.
    /// Blocks (call off the main thread). False when no relay answered.
    pub fn load_history(&self, name: String, before: u64) -> bool {
        let before = self.history_covered(name.clone(), before);
        if before == 0 {
            return true;
        }
        let asked_at = Timestamp::now().as_secs();
        let relays = self.relays_version();
        let emptied = self.history_gen.load(std::sync::atomic::Ordering::Acquire);
        let key = self.history_key(&name);
        let Some(filters) = self.history_filters(&name, before) else { return false };
        let outside = name.strip_prefix("user:").map(|p| self.outside_relays_of(p)).unwrap_or_default();
        let answers = self.rt.block_on(async {
            // just launched or back in the foreground: wait for the relays still
            // connecting, or what only they have would be missed
            for i in 0..40 {
                let st = self.pool.statuses();
                let up = st.iter().any(|s| s.state == ConnState::Connected);
                let coming = st.iter().any(|s| s.state == ConnState::Connecting);
                if up && (!coming || i >= 15) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            let others = futures_util::future::join_all(outside.iter().map(|u| fetch_page(u, &filters[0], &self.store)));
            let (mut a, b) = tokio::join!(self.pool.query_pages(&filters, TIMEOUT), others);
            a.extend(b);
            a
        });
        let Some(from) = covered(&answers, before) else { return false };
        // what is posted from now on is not known yet
        let before = before.min(asked_at + 1);
        self.wait_stored(answers);
        {
            let mut history = self.history.lock().unwrap();
            // other relays are in use by now: they have to be asked too; or some of
            // it was deleted meanwhile
            if self.relays_version() == relays && self.history_gen.load(std::sync::atomic::Ordering::Acquire) == emptied {
                history.entry(key).or_default().add(from, before);
            }
        }
        self.fetch_missing_meta();
        true
    }

    /// Up to where (exclusive) the list is known to have no holes, going up from
    /// `after` (exclusive). `after + 1`: not asked yet.
    pub fn history_covered_after(&self, name: String, after: u64) -> u64 {
        self.history.lock().unwrap().get(&self.history_key(&name)).map_or(after + 1, |s| s.up_from(after))
    }

    /// Ask relays for the `span` seconds just after `after`. Relays answer newest
    /// first, so the stretch is filled from its top down. Blocks. False when it
    /// could not be filled (what arrived is kept for the next try).
    pub fn load_history_after(&self, name: String, after: u64, span: u64) -> bool {
        let from = self.history_covered_after(name.clone(), after);
        let next = self.history.lock().unwrap().get(&self.history_key(&name)).and_then(|s| s.next_above(from - 1));
        let top = (from + span.max(60)).min(Timestamp::now().as_secs() + 1).min(next.unwrap_or(u64::MAX));
        if top <= from {
            return true;
        }
        for _ in 0..12 {
            if self.history_covered(name.clone(), top) <= from {
                return true;
            }
            if !self.load_history(name.clone(), top) {
                return false;
            }
        }
        self.history_covered(name, top) <= from
    }

    /// Stored rows of a feed after `after` and before `ceil` (both exclusive),
    /// oldest first: the oldest page of them that has anything to show.
    pub fn feed_page_after(&self, name: String, limit: u32, after: u64, ceil: u64) -> Vec<FeedRow> {
        let Some(base) = self.feed_filter(&name) else { return vec![] };
        // the store hands out the newest first: halve the stretch until it fits a page
        let (mut lo, mut hi, mut top) = (after, ceil, ceil);
        while lo + 1 < hi {
            let mut raw = if name == "notifications" {
                self.notification_notes(&base, limit + 1, Some(hi), None)
            } else {
                self.store.feed(&base, limit + 1, Some(hi)).unwrap_or_default()
            };
            raw.retain(|n| n.created_at > lo && n.created_at < hi);
            if raw.len() > limit as usize && hi - lo > 2 {
                top = hi;
                hi = lo + 1 + (hi - lo - 1) / 2;
                continue;
            }
            let rows = if raw.is_empty() { vec![] } else { self.render_feed(&name, raw) };
            if !rows.is_empty() {
                return rows;
            }
            // nothing to show here: go on above it
            lo = hi - 1;
            hi = if hi < top { top } else { ceil };
            top = ceil.max(hi);
        }
        vec![]
    }

    /// Stored rows of a feed from `floor` up to `before` (exclusive), oldest
    /// first: the newest page of them that has anything to show.
    pub fn feed_page(&self, name: String, limit: u32, before: u64, floor: u64) -> Vec<FeedRow> {
        let mut before = before;
        while before > floor {
            let raw = match self.feed_filter(&name) {
                Some(base) if name == "notifications" => self.notification_notes(&base, limit, Some(before), None),
                Some(base) => self.store.feed(&base, limit, Some(before)).unwrap_or_default(),
                None => vec![],
            };
            let Some(oldest) = raw.iter().map(|n| n.created_at).min() else { break };
            let rows = self.render_feed(&name, raw.into_iter().filter(|n| n.created_at >= floor && n.created_at < before).collect());
            if !rows.is_empty() {
                return rows;
            }
            // all of them hidden (muted, deleted): look further back
            before = oldest.min(before - 1);
        }
        vec![]
    }

    /// The same for the messages of a channel.
    pub fn messages_page(&self, channel_id: String, limit: u32, before: u64, floor: u64) -> Vec<Message42> {
        let mut before = before;
        while before > floor {
            let raw = self.store.channel_messages(&channel_id, limit, Some(before)).unwrap_or_default();
            let Some(oldest) = raw.iter().map(|n| n.created_at).min() else { break };
            let rows = self.to_rows(raw.into_iter().filter(|n| n.created_at >= floor && n.created_at < before).collect());
            if !rows.is_empty() {
                return rows;
            }
            before = oldest.min(before - 1);
        }
        vec![]
    }
}

impl Engine {
    /// Following someone else changes what the timeline should hold.
    fn history_key(&self, name: &str) -> String {
        if name.starts_with("ch:") || name.starts_with("user:") {
            return name.to_string();
        }
        let me = self.my_pubkey().unwrap_or_default();
        let n = if name == "home" { self.store.follows(&me).len() } else { 0 };
        format!("{name}:{me}:{n}")
    }

    fn history_filters(&self, name: &str, before: u64) -> Option<Vec<String>> {
        let mut f = match name.strip_prefix("ch:") {
            Some(id) => serde_json::json!({"kinds": [42], "#e": [id]}),
            None => self.feed_filter(name)?,
        };
        f["until"] = (before - 1).into();
        f["limit"] = LIMIT.into();
        let authors = f.get("authors").and_then(|a| a.as_array()).cloned().unwrap_or_default();
        if authors.len() <= AUTHORS {
            return Some(vec![f.to_string()]);
        }
        Some(
            authors
                .chunks(AUTHORS)
                .map(|c| {
                    f["authors"] = c.into();
                    f.to_string()
                })
                .collect(),
        )
    }

    /// Someone's posts are often only on the relays they write to.
    fn outside_relays_of(&self, who: &str) -> Vec<String> {
        let pk = PublicKey::parse(who).map(|p| p.to_hex()).unwrap_or_else(|_| who.to_string());
        self.store.relay_list(&pk).map(|l| outside_write_relays(&l, &self.pool.urls(), PROFILE_WRITE_RELAYS)).unwrap_or_default()
    }

    /// nostrdb writes in the background: wait until the page can be read
    /// (not for ever: an event with a bad signature is never stored).
    fn wait_stored(&self, answers: Vec<PageAnswer>) {
        let mut ids: Vec<String> = answers.into_iter().flat_map(|a| a.events).map(|e| e.0).collect();
        ids.sort();
        ids.dedup();
        for _ in 0..30 {
            ids.retain(|i| !self.store.has_note(i));
            if ids.is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// One history page from a relay we are not connected to.
async fn fetch_page(url: &str, filter: &str, store: &Store) -> PageAnswer {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let mut a = PageAnswer::default();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    let Ok(Ok((mut ws, _))) = tokio::time::timeout_at(deadline, crate::tls::connect_ws(url)).await else { return a };
    if ws.send(Message::text(format!("[\"REQ\",\"h\",{filter}]"))).await.is_err() {
        return a;
    }
    while let Ok(Some(Ok(m))) = tokio::time::timeout_at(deadline, ws.next()).await {
        let Message::Text(t) = m else { continue };
        if t.starts_with("[\"EOSE\"") {
            a.complete = true;
            break;
        }
        if t.starts_with("[\"EVENT\"") && store.ingest_from(t.as_str(), url).is_ok() {
            if let (Some(id), Some(at)) = (crate::relay::id_of(&t), crate::relay::created_at_of(&t)) {
                a.events.push((id, at));
            }
        }
    }
    let _ = tokio::time::timeout(Duration::from_secs(1), ws.close(None)).await;
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_join_and_leave_holes() {
        let mut s = Spans::default();
        s.add(80, 100);
        s.add(20, 40);
        assert_eq!((s.down_from(100), s.down_from(90), s.down_from(80), s.down_from(60), s.down_from(101)), (80, 80, 80, 60, 101));
        assert_eq!((s.up_from(19), s.up_from(30), s.up_from(39), s.up_from(60), s.up_from(99)), (40, 40, 40, 61, 100));
        assert_eq!((s.next_above(39), s.next_above(5), s.next_above(90)), (Some(80), Some(20), None));
        s.add(40, 80);
        assert_eq!(s.down_from(100), 20);
        s.add(0, 25);
        assert_eq!(s.down_from(100), 0);
    }

    #[test]
    fn the_relay_that_got_least_far_decides() {
        let full = |from: u64| PageAnswer { events: (from..from + 60).map(|t| (t.to_string(), t)).collect(), complete: true, ended: true };
        let few = PageAnswer { events: vec![("a".into(), 5)], complete: true, ended: true };
        let cut = PageAnswer { events: vec![("b".into(), 990)], complete: false, ended: false };
        assert_eq!(covered(&[full(500), full(900), few, cut], 1000), Some(901));
        assert_eq!(covered(&[PageAnswer { events: vec![], complete: true, ended: true }], 1000), Some(0));
        assert_eq!(covered(&[PageAnswer::default()], 1000), None);
        // a page of posts from one second still moves on
        let same = PageAnswer { events: (0..60).map(|i| (i.to_string(), 999)).collect(), complete: true, ended: true };
        assert_eq!(covered(&[same], 1000), Some(999));
    }
}
