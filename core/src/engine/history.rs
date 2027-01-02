//! Going back in a timeline or a channel without holes. What is stored on the
//! device is only what happened to arrive, so a stored page can miss posts in
//! between. Here we remember which stretches of time the relays have answered
//! for: the app shows what is stored at once and asks for the rest, from the newest
//! hole down. `answered` keeps them over restarts.
use super::*;
use crate::relay::PageAnswer;

pub(super) mod answered;
#[cfg(test)]
mod tests;

const LIMIT: usize = 200;
/// Authors per filter: each gets its own LIMIT.
const AUTHORS: usize = 500;
/// A relay that sends fewer than this had no more (relay caps are well above it).
const FEW: usize = 50;
const TIMEOUT: Duration = Duration::from_secs(10);
/// Answers that come in this time are written down together.
const SAVE_AFTER: Duration = Duration::from_secs(2);

/// The list (`history_key`) and the time before which a page is asked for.
pub(super) type Page = (String, u64);
/// Held by the one who asks; then whether a relay answered, for who else wants the page.
pub(super) type PageResult = Arc<Mutex<Option<bool>>>;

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

    /// Where the next known stretch below `before` ends (0: there is none).
    fn next_below(&self, before: u64) -> u64 {
        self.0.iter().map(|s| s.1).filter(|to| *to < before).max().unwrap_or(0)
    }

    /// What is in both.
    fn both(&self, other: &Self) -> Self {
        let mut out = Self::default();
        for a in &self.0 {
            for b in &other.0 {
                out.add(a.0.max(b.0), a.1.min(b.1));
            }
        }
        out
    }

    /// Where the next known stretch above `after` starts.
    fn next_above(&self, after: u64) -> Option<u64> {
        self.0.iter().map(|s| s.0).filter(|from| *from > after + 1).min()
    }
}

/// How far back a page that ends before `before` is complete: the relay that got
/// least far decides. None when no relay answered.
pub(super) fn covered(answers: &[PageAnswer], before: u64) -> Option<u64> {
    covered_since(answers, 0, before)
}

/// The same when only posts from `since` on were asked for.
fn covered_since(answers: &[PageAnswer], since: u64, before: u64) -> Option<u64> {
    answers
        .iter()
        // cut short by the clock, a long answer still says how far it got
        .filter(|a| a.complete || a.events.len() >= FEW)
        .map(|a| {
            if a.events.len() < FEW {
                return since;
            }
            // the oldest second may be cut in the middle
            let oldest = a.events.iter().map(|e| e.1).min().unwrap_or(0);
            (oldest + 1).min(before.saturating_sub(1)).max(since)
        })
        .max()
}

#[uniffi::export]
impl Engine {
    /// How far back the list is known to have no holes, going down from `before`
    /// (exclusive). `before` itself: not asked yet. 0: to the very beginning.
    /// `name`: a feed name, or "ch:<channel id>".
    pub fn history_covered(&self, name: String, before: u64) -> u64 {
        self.known(&name).down_from(before)
    }

    /// Ask relays for the part of the list just before `before` and store it.
    /// Blocks (call off the main thread). False when no relay answered.
    pub fn load_history(&self, name: String, before: u64) -> bool {
        let known = self.known(&name);
        let before = known.down_from(before);
        if before == 0 {
            return true;
        }
        // filling a hole and going on to older rows can want the same page at once
        let page = (self.history_key(&name), before);
        let result = Arc::new(Mutex::new(None));
        let mut mine = result.lock().unwrap();
        let other = match self.asking.lock().unwrap().entry(page.clone()) {
            std::collections::hash_map::Entry::Occupied(o) => Some(o.get().clone()),
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(result.clone());
                None
            }
        };
        if let Some(other) = other {
            return other.lock().is_ok_and(|r| *r == Some(true));
        }
        let _asking = Asking(self, page);
        let ok = self.ask_for_page(name, known, before);
        *mine = Some(ok);
        ok
    }
}

/// Takes the page off the list of those being asked for, however it ended.
struct Asking<'a>(&'a Engine, Page);

impl Drop for Asking<'_> {
    fn drop(&mut self) {
        self.0.asking.lock().unwrap().remove(&self.1);
    }
}

impl Engine {
    fn ask_for_page(&self, name: String, known: Spans, before: u64) -> bool {
        // only the hole, when it has an end
        let since = known.next_below(before);
        let asked_at = Timestamp::now().as_secs();
        let relays = self.relays_version();
        let emptied = self.history_gen.load(std::sync::atomic::Ordering::Acquire);
        let (generation, failures) = (self.answered.generation(), self.store.write_failures());
        let key = self.history_key(&name);
        let Some(filters) = self.history_filters(&name, since, before) else { return false };
        let outside = self.outside_relays(&name);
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
        let Some(from) = covered_since(&answers, since, before) else { return false };
        // what is posted from now on is not known yet
        let before = before.min(asked_at + 1);
        let missing = self.wait_stored(&answers);
        {
            let mut history = self.history.lock().unwrap();
            // other relays are in use by now: they have to be asked too; or some of
            // it was deleted meanwhile
            if self.relays_version() == relays && self.history_gen.load(std::sync::atomic::Ordering::Acquire) == emptied {
                history.entry(key.clone()).or_default().add(from, before);
            }
        }
        if self.store.write_failures() == failures {
            let mut save = false;
            for (relay, from) in each_covered(&answers, filters.len(), since, before, &missing) {
                save |= self.answered.add(generation, &key, &relay, (from, before), asked_at);
            }
            if save {
                let (store, answered) = (self.store.clone(), self.answered.clone());
                self.rt.spawn(async move {
                    tokio::time::sleep(SAVE_AFTER).await;
                    let _ = tokio::task::spawn_blocking(move || answered.save(&store)).await;
                });
            }
        }
        self.fetch_missing_meta();
        true
    }
}

#[uniffi::export]
impl Engine {
    /// Up to where (exclusive) the list is known to have no holes, going up from
    /// `after` (exclusive). `after + 1`: not asked yet.
    pub fn history_covered_after(&self, name: String, after: u64) -> u64 {
        self.known(&name).up_from(after)
    }

    /// Ask relays for the `span` seconds just after `after`. Relays answer newest
    /// first, so the stretch is filled from its top down. Blocks. False when it
    /// could not be filled (what arrived is kept for the next try).
    pub fn load_history_after(&self, name: String, after: u64, span: u64) -> bool {
        let from = self.history_covered_after(name.clone(), after);
        let next = self.known(&name).next_above(from - 1);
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
    /// first: the newest `limit` that can be shown.
    pub fn feed_page(&self, name: String, limit: u32, before: u64, floor: u64) -> Vec<FeedRow> {
        self.feed_before(&name, limit, Some(before), floor)
    }

    /// The same for the messages of a channel.
    pub fn messages_page(&self, channel_id: String, limit: u32, before: u64, floor: u64) -> Vec<Message42> {
        self.messages_before(&channel_id, limit, Some(before), floor)
    }
}

impl Engine {
    pub(super) fn feed_before(&self, name: &str, limit: u32, before: Option<u64>, floor: u64) -> Vec<FeedRow> {
        let Some(base) = self.feed_filter(name) else { return vec![] };
        let read = |limit, before| match name {
            "notifications" => self.notification_notes(&base, limit, before, None),
            _ => self.store.feed(&base, limit, before).unwrap_or_default(),
        };
        Self::page_of(limit, before, floor, read, |n| (&n.id, n.created_at), |raw| self.render_feed(name, raw))
    }

    pub(super) fn messages_before(&self, channel_id: &str, limit: u32, before: Option<u64>, floor: u64) -> Vec<Message42> {
        let read = |limit, before| self.store.channel_messages(channel_id, limit, before).unwrap_or_default();
        Self::page_of(limit, before, floor, read, |m| (&m.id, m.created_at), |raw| self.to_rows(raw))
    }

    /// What is known to have no holes: answered since the start, or kept from before.
    fn known(&self, name: &str) -> Spans {
        let key = self.history_key(name);
        let mut known = self.answered.spans(&key, &self.relays_to_ask(name), Timestamp::now().as_secs());
        if let Some(s) = self.history.lock().unwrap().get(&key) {
            s.0.iter().for_each(|s| known.add(s.0, s.1));
        }
        known
    }

    /// The relays whose answers from before are needed. One that cannot be reached
    /// has nothing to add now; once it is back it has to have answered too.
    fn relays_to_ask(&self, name: &str) -> Vec<String> {
        let all = self.pool.statuses();
        let mut urls: Vec<String> = all.iter().filter(|s| s.state != ConnState::GaveUp).map(|s| s.url.clone()).collect();
        if urls.is_empty() {
            urls = all.into_iter().map(|s| s.url).collect();
        }
        if !urls.is_empty() {
            urls.extend(self.outside_relays(name));
        }
        urls
    }

    /// The account and what is asked for (not in which order): following someone
    /// else, or asking for other kinds, makes another list.
    pub(super) fn history_key(&self, name: &str) -> String {
        use sha2::{Digest, Sha256};
        let me = self.my_pubkey().unwrap_or_default();
        let Some(mut f) = self.history_base(name) else { return format!("{name}:{me}") };
        for list in f.as_object_mut().into_iter().flat_map(|f| f.values_mut()).filter_map(|v| v.as_array_mut()) {
            list.sort_by_cached_key(|v| v.to_string());
            list.dedup();
        }
        hex::encode(Sha256::digest(format!("{me}{f}")))
    }

    fn history_base(&self, name: &str) -> Option<serde_json::Value> {
        match name.strip_prefix("ch:") {
            Some(id) => Some(serde_json::json!({"kinds": [42], "#e": [id]})),
            None => self.feed_filter(name),
        }
    }

    fn history_filters(&self, name: &str, since: u64, before: u64) -> Option<Vec<String>> {
        let mut f = self.history_base(name)?;
        if since > 0 {
            f["since"] = since.into();
        }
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
    fn outside_relays(&self, name: &str) -> Vec<String> {
        let Some(who) = name.strip_prefix("user:") else { return vec![] };
        let pk = PublicKey::parse(who).map(|p| p.to_hex()).unwrap_or_else(|_| who.to_string());
        self.store.relay_list(&pk).map(|l| outside_write_relays(&l, &self.pool.urls(), PROFILE_WRITE_RELAYS)).unwrap_or_default()
    }

    /// nostrdb writes in the background: wait until the page can be read
    /// (not for ever: an event with a bad signature is never stored).
    /// Returns what cannot be.
    pub(super) fn wait_stored(&self, answers: &[PageAnswer]) -> std::collections::HashSet<String> {
        let mut ids: std::collections::HashSet<String> = answers.iter().flat_map(|a| &a.events).map(|e| e.0.clone()).collect();
        for _ in 0..30 {
            ids.retain(|i| !self.store.has_note(i));
            if ids.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        ids
    }
}

/// How far back each relay has answered, of those that answered all `filters` to the
/// end. Nothing at or below a post that is `missing` on the device counts.
fn each_covered(answers: &[PageAnswer], filters: usize, since: u64, before: u64, missing: &std::collections::HashSet<String>) -> Vec<(String, u64)> {
    let mut by_relay: HashMap<&str, Vec<&PageAnswer>> = HashMap::new();
    for a in answers {
        by_relay.entry(&a.relay).or_default().push(a);
    }
    by_relay
        .into_iter()
        .filter(|(_, all)| all.len() == filters && all.iter().all(|a| a.complete))
        .filter_map(|(relay, all)| {
            let from = all.iter().filter_map(|a| covered_since(std::slice::from_ref(*a), since, before)).max()?;
            let lost = all.iter().flat_map(|a| &a.events).filter(|e| missing.contains(&e.0)).map(|e| e.1 + 1).max();
            Some((relay.to_string(), from.max(lost.unwrap_or(0))))
        })
        .collect()
}

/// One history page from a relay we are not connected to.
async fn fetch_page(url: &str, filter: &str, store: &Store) -> PageAnswer {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let mut a = PageAnswer { relay: url.to_string(), ..Default::default() };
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
