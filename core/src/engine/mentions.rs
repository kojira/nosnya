//! Names of the people mentioned in the posts on screen. Their profiles are asked
//! for like the authors' (only when we have none, once), but with limits: a post
//! can name hundreds of people.
use std::time::{Duration, Instant};

use super::*;
use crate::content::Segment;

/// People asked about for one post (the first ones it names).
const MAX_PER_POST: usize = 10;
/// People asked about for one page of posts. The rest follow when the page is read again.
const MAX_PER_PAGE: usize = 100;
/// After the first relay connects, how long the others get before the profiles are asked for.
const SETTLE: Duration = Duration::from_secs(2);

/// The first people a post names, each once.
fn first_named(body: &[Segment]) -> Vec<&str> {
    let mut out: Vec<&str> = vec![];
    for s in body {
        if let Segment::Mention { pubkey, .. } = s {
            if !out.contains(&pubkey.as_str()) {
                out.push(pubkey);
                if out.len() == MAX_PER_POST {
                    break;
                }
            }
        }
    }
    out
}

impl Engine {
    /// `bodies`: parsed posts whose labels are filled in, the most wanted first.
    pub(super) fn fetch_mentioned<'a>(&self, bodies: impl Iterator<Item = &'a [Segment]>) {
        // filling in the labels has just put the known names in `names`: no store lookup for them
        let unknown = bodies.flat_map(first_named).filter(|p| !self.names.lock().unwrap().contains_key(*p));
        self.fetch_profiles_up_to(unknown, MAX_PER_PAGE);
    }

    /// The same for timeline rows (oldest first), with the reposted posts.
    pub(super) fn fetch_mentioned_in(&self, rows: &[FeedRow]) {
        self.fetch_mentioned(rows.iter().rev().map(|r| r.reposted.as_ref().map_or(&r.segments[..], |o| &o.segments[..])));
    }

    /// Profiles wanted while no relay was connected (rows are shown from the store
    /// at launch), and quotes the channel list waits for: ask once connected. `online`: since when we are, kept by the caller.
    pub(super) fn send_waiting(&self, online: &mut Option<Instant>) {
        if self.waiting_profiles.lock().unwrap().is_empty() && self.waiting_quotes.lock().unwrap().is_empty() {
            return;
        }
        let relays = self.pool.statuses();
        if !relays.iter().any(|r| r.state == ConnState::Connected) {
            *online = None;
            return;
        }
        let since = online.get_or_insert_with(Instant::now);
        if since.elapsed() < SETTLE && relays.iter().any(|r| r.state == ConnState::Connecting) {
            return;
        }
        let want = std::mem::take(&mut *self.waiting_profiles.lock().unwrap());
        self.ask_profiles(&want);
        let quotes = std::mem::take(&mut *self.waiting_quotes.lock().unwrap());
        if !quotes.is_empty() {
            self.pool.request_once("linequotes", &quotes);
        }
    }
}

#[uniffi::export]
impl Engine {
    /// Changes when names / pictures or what is muted may have changed (cheap:
    /// counters that only grow). For views that keep a post they read once, like a quote.
    pub fn names_version(&self) -> u64 {
        self.meta_gen.load(std::sync::atomic::Ordering::Acquire) + self.mute_gen.load(std::sync::atomic::Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::super::profile_refresh::tests::{relay, until, Shared};
    use super::*;

    fn people(n: usize) -> Vec<Keys> {
        (0..n).map(|_| Keys::generate()).collect()
    }

    fn naming(who: &[Keys]) -> String {
        who.iter().map(|k| format!("nostr:{} ", k.public_key().to_bech32().unwrap())).collect()
    }

    fn hex(k: &Keys) -> String {
        k.public_key().to_hex()
    }

    fn engine(tag: &str) -> (Arc<Engine>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("nosnya-mentions-{tag}-{}", hex(&Keys::generate())));
        let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
        e.configure_cluster(false);
        // signing in connects to the default relays otherwise
        e.set_fallback_relays(vec![]);
        (e, dir)
    }

    fn post(e: &Engine, by: &Keys, kind: u16, text: &str, at: u64, tags: &[&[&str]]) -> String {
        let tags = tags.iter().map(|t| Tag::parse(t.iter().copied()).unwrap());
        let ev = EventBuilder::new(Kind::from(kind), text).tags(tags).custom_created_at(Timestamp::from(at)).finalize(by).unwrap();
        e.store.ingest_own_event(&ev.as_json()).unwrap();
        let id = ev.id.to_hex();
        until("stored", || e.store.has_note(&id));
        id
    }

    /// Everyone waiting to be asked about (no relay is connected in these tests).
    fn wanted(e: &Engine) -> Vec<String> {
        e.waiting_profiles.lock().unwrap().clone()
    }

    #[test]
    fn a_post_with_many_names_asks_for_the_first_ten_once() {
        let (e, dir) = engine("limits");
        let author = Keys::generate();
        let crowd = people(150);
        let now = Timestamp::now().as_secs() - 1000;
        // the first name twice: it counts once
        post(&e, &author, 1, &(naming(&crowd[..1]) + &naming(&crowd)), now, &[]);
        let feed = format!("user:{}", hex(&author));
        assert_eq!(e.feed(feed.clone(), 50, None).len(), 1);
        let first: Vec<String> = std::iter::once(&author).chain(&crowd[..10]).map(hex).collect();
        assert_eq!(wanted(&e), first);
        e.feed(feed.clone(), 50, None);
        assert_eq!(wanted(&e), first, "nobody twice");

        // a page of such posts: 100 people at a time, the newest post first
        for (i, ten) in crowd[10..].chunks(10).enumerate() {
            post(&e, &author, 1, &naming(ten), now + 1 + i as u64, &[]);
        }
        e.waiting_profiles.lock().unwrap().clear();
        e.feed(feed.clone(), 50, None);
        assert_eq!(wanted(&e).len(), 100);
        assert_eq!(wanted(&e)[..10], crowd[140..].iter().map(hex).collect::<Vec<_>>());
        e.feed(feed, 50, None);
        assert_eq!(wanted(&e).len(), 140, "then the rest");
        drop(e);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn every_kind_of_screen_asks_and_known_people_are_left_out() {
        let (e, dir) = engine("screens");
        let me = Keys::generate();
        e.login_readonly(me.public_key().to_bech32().unwrap()).unwrap();
        let (by, who) = (Keys::generate(), people(7));
        let known = &who[0];
        let profile = EventBuilder::new(Kind::Metadata, "{\"name\":\"known\"}").finalize(known).unwrap();
        e.store.ingest_own_event(&profile.as_json()).unwrap();
        until("profile", || e.store.display_name(&hex(known)).is_some());
        let now = Timestamp::now().as_secs() - 1000;
        let asks = |name: &str, who: &Keys, show: &dyn Fn()| {
            assert!(!wanted(&e).contains(&hex(who)), "{name}: too early");
            show();
            assert!(wanted(&e).contains(&hex(who)), "{name}");
        };
        let both = |k: &Keys| naming(&[known.clone(), k.clone()]);
        let mine = hex(&me);

        let root = post(&e, &by, 1, &both(&who[1]), now, &[]);
        asks("a post, or a quoted one", &who[1], &|| assert!(e.quoted_note(root.clone(), vec![]).is_some()));
        post(&e, &by, 1, &both(&who[2]), now + 1, &[&["e", &root, "", "root"]]);
        asks("replies", &who[2], &|| assert_eq!(e.replies(root.clone(), 50).len(), 1));
        let ch = "ab".repeat(32);
        post(&e, &by, 42, &both(&who[3]), now + 2, &[&["e", &ch, "", "root"]]);
        asks("chat", &who[3], &|| assert_eq!(e.messages(ch.clone(), 50, None).len(), 1));
        post(&e, &by, 1, &both(&who[4]), now + 3, &[&["p", &mine]]);
        asks("notifications", &who[4], &|| assert_eq!(e.feed("notifications".into(), 50, None).len(), 1));
        let (other, reposter) = (Keys::generate(), Keys::generate());
        let original = post(&e, &other, 1, &both(&who[5]), now + 4, &[]);
        post(&e, &reposter, 6, "", now + 5, &[&["e", &original], &["p", &hex(&other)]]);
        asks("a reposted post", &who[5], &|| assert_eq!(e.feed(format!("user:{}", hex(&reposter)), 50, None).len(), 1));
        let about = serde_json::json!({"name": "by", "about": both(&who[6])}).to_string();
        let ev = EventBuilder::new(Kind::Metadata, about).finalize(&by).unwrap();
        e.store.ingest_own_event(&ev.as_json()).unwrap();
        until("about", || e.store.profile(&hex(&by)).is_some());
        asks("a profile's text", &who[6], &|| assert_eq!(e.profile(hex(&by)).name, "by"));

        assert!(!wanted(&e).contains(&hex(known)));
        let mut all = wanted(&e);
        all.sort();
        all.dedup();
        assert_eq!(all.len(), wanted(&e).len(), "nobody twice");
        drop(e);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_name_wanted_before_connecting_reaches_the_rows() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let (by, who) = (Keys::generate(), Keys::generate());
        let pk = hex(&who);
        let events: Shared<Event> = Arc::default();
        events.lock().unwrap().push(EventBuilder::new(Kind::Metadata, "{\"name\":\"mentioned\"}").finalize(&who).unwrap());
        let (url, log) = relay(&rt, events);
        let (e, dir) = engine("arrives");
        let now = Timestamp::now().as_secs() - 1000;
        let ch = "ab".repeat(32);
        let id = post(&e, &by, 1, &naming(std::slice::from_ref(&who)), now, &[]);
        post(&e, &by, 42, &naming(std::slice::from_ref(&who)), now, &[&["e", &ch, "", "root"]]);
        let feed = format!("user:{}", hex(&by));
        let label = |s: &[Segment]| s.iter().find_map(|s| if let Segment::Mention { label, .. } = s { Some(label.clone()) } else { None }).unwrap();
        let labels = || {
            [
                label(&e.feed(feed.clone(), 10, None)[0].segments),
                label(&e.messages(ch.clone(), 10, None)[0].segments),
                label(&e.quoted_note(id.clone(), vec![]).unwrap().segments),
            ]
        };
        assert!(labels().iter().all(|l| l.starts_with("npub1")), "{:?}", labels());
        let versions = || (e.feed_version(feed.clone()), e.channel_version(ch.clone(), 10), e.names_version());
        let before = versions();

        e.set_fallback_relays(vec![url]);
        e.clone().start();
        until("the name", || labels().iter().all(|l| l == "mentioned"));
        until("open lists are told to redraw", || {
            let after = versions();
            before.0 != after.0 && before.1 != after.1 && before.2 != after.2
        });
        let asked = log.lock().unwrap().iter().filter(|v| v[0] == "REQ").flat_map(|v| v.as_array().unwrap()[2..].to_vec()).filter(|f| f["kinds"] == serde_json::json!([0]) && f["authors"].as_array().is_some_and(|a| a.contains(&serde_json::json!(pk)))).count();
        assert_eq!(asked, 1);
        drop(e);
        let _ = std::fs::remove_dir_all(dir);
    }
}
