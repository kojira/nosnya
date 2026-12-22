//! Reactions to the posts on screen keep arriving: the ids shown lately stay in
//! a few long-lived subscriptions. Only the newest one is sent again when posts
//! are added, so a busy timeline does not resend every id each time.
use std::collections::{HashSet, VecDeque};
use std::time::Duration;

use super::*;

const GROUP: usize = 250;
/// More than one list ever shows at once (600 rows), so ids on screen are never dropped.
const GROUPS: usize = 4;
/// Shorter than a one-shot request stays open (15 s), which covers the wait.
const DELAY: Duration = Duration::from_secs(12);

#[derive(Default)]
pub(crate) struct LiveReactions {
    /// oldest group first: (number, ids)
    groups: VecDeque<(u64, Vec<String>)>,
    known: HashSet<String>,
    next: u64,
    /// groups changed since they were last sent
    changed: HashSet<u64>,
    dropped: Vec<u64>,
    scheduled: bool,
}

impl LiveReactions {
    /// Adds ids; returns those not followed yet.
    fn add(&mut self, ids: &[String]) -> Vec<String> {
        let mut new = vec![];
        for id in ids {
            if !self.known.insert(id.clone()) {
                continue;
            }
            new.push(id.clone());
            if self.groups.back().is_none_or(|g| g.1.len() >= GROUP) {
                self.groups.push_back((self.next, vec![]));
                self.next += 1;
            }
            if let Some(g) = self.groups.back_mut() {
                g.1.push(id.clone());
                self.changed.insert(g.0);
            }
            while self.groups.len() > GROUPS {
                if let Some((n, old)) = self.groups.pop_front() {
                    for i in &old {
                        self.known.remove(i);
                    }
                    self.changed.remove(&n);
                    self.dropped.push(n);
                }
            }
        }
        new
    }

    /// What to send now: (groups to open or replace, groups to close).
    fn take(&mut self) -> (Vec<(u64, Vec<String>)>, Vec<u64>) {
        self.scheduled = false;
        let changed = std::mem::take(&mut self.changed);
        let open = self.groups.iter().filter(|g| changed.contains(&g.0)).cloned().collect();
        (open, std::mem::take(&mut self.dropped))
    }
}

impl Engine {
    /// These posts are shown: ask for their reactions, and for new ones from now on.
    pub(crate) fn follow_reactions(&self, ids: &[String]) {
        let (new, schedule) = {
            let mut live = self.live_reactions.lock().unwrap();
            let new = live.add(ids);
            let schedule = !new.is_empty() && !live.scheduled;
            live.scheduled |= schedule;
            (new, schedule)
        };
        for chunk in new.chunks(150) {
            self.pool.request_once("rx", &[serde_json::json!({"kinds": [7], "#e": chunk}).to_string()]);
        }
        if !schedule {
            return;
        }
        let pool = self.pool.clone();
        let live = self.live_reactions.clone();
        self.rt.spawn(async move {
            tokio::time::sleep(DELAY).await;
            let (open, close) = live.lock().unwrap().take();
            for n in close {
                pool.unsubscribe(&format!("rxlive-{n}"));
            }
            // the one-shot request brought the older ones
            let since = Timestamp::now().as_secs().saturating_sub(60);
            for (n, ids) in open {
                pool.subscribe(&format!("rxlive-{n}"), &[serde_json::json!({"kinds": [7], "#e": ids, "since": since}).to_string()]);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(r: std::ops::Range<usize>) -> Vec<String> {
        r.map(|i| i.to_string()).collect()
    }

    #[test]
    fn only_the_newest_group_is_sent_again() {
        let mut l = LiveReactions::default();
        assert_eq!(l.add(&ids(0..300)).len(), 300);
        assert_eq!(l.take().0.iter().map(|g| (g.0, g.1.len())).collect::<Vec<_>>(), [(0, 250), (1, 50)]);
        // shown again: nothing to do
        assert!(l.add(&ids(0..300)).is_empty());
        assert!(l.take().0.is_empty());
        l.add(&ids(300..301));
        assert_eq!(l.take().0.iter().map(|g| (g.0, g.1.len())).collect::<Vec<_>>(), [(1, 51)]);
    }

    #[test]
    fn oldest_group_is_closed_and_can_come_back() {
        let mut l = LiveReactions::default();
        l.add(&ids(0..1000));
        assert!(l.take().1.is_empty());
        l.add(&ids(1000..1001));
        let (open, close) = l.take();
        assert_eq!(open.iter().map(|g| g.0).collect::<Vec<_>>(), [4]);
        assert_eq!(close, [0]);
        assert_eq!(l.add(&ids(0..1)), ids(0..1));
    }
}
