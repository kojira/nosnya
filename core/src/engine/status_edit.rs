//! Writing our general status (NIP-38: kind 30315, d = "general"). What the relays
//! have now is read first, so the new version is later than it and keeps its other
//! tags. The song (d = "music") has its own rules and is never touched here.
use super::badge_edit::{newer, note_of, sign_list};
use super::feed_status::TEXT_MAX;
use super::music_status::{expires_at, now_secs, KIND_STATUS};
use super::*;
use crate::content::{emoji_map, status_segments, Segment};
use crate::store::FeedNote;
use futures_util::{stream::FuturesUnordered, StreamExt};
use std::sync::atomic::{AtomicU64, Ordering};

const GENERAL: &str = "general";
const NOT_READ: &str = "今のステータスをリレーで確かめられませんでした。まだ保存していません。もう一度試してください";
const CHANGED: &str = "保存している間に、別の端末でステータスが変わりました。もう一度保存してください";
const TOO_LONG: &str = "ステータスが長すぎて保存できません";
const ENDED: &str = "期限が過ぎています。選び直してください";
const ALTERED: &str = "署名アプリが内容を変えたため、保存していません";
const SAVING: &str = "前の保存がまだ終わっていません";
const SWITCHED: &str = "アカウントが変わったため、保存していません";
/// once more than half of the relays answered, the others get this long
const GRACE: Duration = Duration::from_secs(1);
/// What links the old text to something, or describes it (NIP-38, NIP-31).
const ABOUT_THE_TEXT: [&str; 7] = ["r", "p", "e", "a", "q", "i", "alt"];

/// Our status as the edit sheet starts with it.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct EditableStatus {
    /// whose it is (hex), for `save_status`
    pub pubkey: String,
    /// one line; empty when there is none, or it has ended
    pub text: String,
    /// unix seconds
    pub expires: Option<u64>,
    /// its custom emoji, for `status_preview`
    pub emojis: Vec<CustomEmoji>,
}

/// When a status goes away by itself.
#[derive(uniffi::Enum, Clone, Debug, PartialEq)]
pub enum StatusExpiry {
    Never,
    HalfHour,
    OneHour,
    FourHours,
    /// at the next midnight of this device
    Today,
    /// as it was (unix seconds)
    Keep { at: u64 },
}

impl StatusExpiry {
    fn at(&self, now: u64) -> Option<u64> {
        match self {
            Self::Never => None,
            Self::HalfHour => Some(now + 1800),
            Self::OneHour => Some(now + 3600),
            Self::FourHours => Some(now + 4 * 3600),
            Self::Today => Some(next_midnight(now)),
            Self::Keep { at } => Some(*at),
        }
    }
}

pub(super) struct StatusEdit {
    /// one save at a time
    saving: Mutex<()>,
    /// when the next status shown on a profile ends (unix seconds, MAX = none does)
    ends: AtomicU64,
}

impl Default for StatusEdit {
    fn default() -> Self {
        Self { saving: Mutex::new(()), ends: AtomicU64::new(u64::MAX) }
    }
}

/// In the device's time zone, like `local_month_day`.
fn next_midnight(now: u64) -> u64 {
    let t = now as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    (tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec, tm.tm_isdst) = (tm.tm_mday + 1, 0, 0, 0, -1);
    unsafe { libc::mktime(&mut tm) as u64 }
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Those of `mine` (the emoji tags a post with this text would get) whose name has
/// no picture in the tags `old` of the status so far.
fn added_emoji(old: &[Vec<String>], mine: Vec<Vec<String>>) -> Vec<Vec<String>> {
    let known = emoji_map(old);
    mine.into_iter().filter(|t| t.get(1).is_some_and(|code| !known.contains_key(code))).collect()
}

/// (tags, content) of the version after `old`; an empty `text` clears it. `mine`: see `added_emoji`.
fn next_version(old: Option<&FeedNote>, text: &str, expires: Option<u64>, mine: Vec<Vec<String>>) -> (Vec<Vec<String>>, String) {
    let text = one_line(text);
    let same = old.filter(|o| one_line(&o.content) == text);
    let keep = |t: &&Vec<String>| match t.first().map(String::as_str) {
        None | Some("d" | "expiration") => false,
        _ if same.is_some() => true,
        Some("emoji") => t.get(1).is_some_and(|code| text.contains(&format!(":{code}:"))),
        Some(name) => !ABOUT_THE_TEXT.contains(&name),
    };
    let mut tags = vec![vec!["d".to_string(), GENERAL.into()]];
    tags.extend(old.iter().flat_map(|o| &o.tags).filter(keep).cloned());
    tags.extend(added_emoji(old.map_or(&[], |o| &o.tags), mine));
    tags.extend(expires.filter(|_| !text.is_empty()).map(|at| vec!["expiration".into(), at.to_string()]));
    (tags, same.map_or(text, |o| o.content.clone()))
}

impl Engine {
    /// Our newest general status, and whether any connected relay told us its own.
    fn newest_general(&self, me: &str) -> (Option<FeedNote>, bool) {
        let filter = serde_json::json!({"kinds": [KIND_STATUS], "authors": [me], "#d": [GENERAL], "limit": 1}).to_string();
        let urls: Vec<String> = self.pool.statuses().into_iter().filter(|s| s.state == ConnState::Connected).map(|s| s.url).collect();
        let (read, answers) = self.rt.block_on(async {
            let mut open: FuturesUnordered<_> = urls.iter().map(|u| self.pool.snapshot_of(u, &filter, 8)).collect();
            let mut stop = tokio::time::Instant::now() + badges::POOL_TIMEOUT;
            let (mut newest, mut answers) = (None, 0);
            while let Ok(Some(answer)) = tokio::time::timeout_at(stop, open.next()).await {
                let Some(raw) = answer else { continue };
                answers += 1;
                for t in raw {
                    let Ok((_, _, ev)) = serde_json::from_str::<(String, String, Event)>(&t) else { continue };
                    let n = note_of(&ev);
                    if n.pubkey == me && n.kind == u32::from(KIND_STATUS) && ev.tags.identifier().as_deref() == Some(GENERAL) && ev.verify().is_ok() {
                        newest = newer(newest, Some(n));
                    }
                }
                if answers * 2 > urls.len() {
                    stop = stop.min(tokio::time::Instant::now() + GRACE);
                }
            }
            (newest, answers)
        });
        (newer(self.newest_status(me, GENERAL), read), answers > 0)
    }

    fn my_emoji_tags(&self, text: &str) -> Vec<Vec<String>> {
        self.custom_emoji_tags(text).into_iter().map(|t| t.to_vec()).collect()
    }

    /// `sign` may wait for minutes (a remote signer: `slow`).
    fn save_status_as(&self, me: &str, text: &str, expiry: &StatusExpiry, sign: impl Fn(EventBuilder) -> Result<Event, NosnyaError>, slow: bool) -> Result<Vec<String>, NosnyaError> {
        let err = |m: &str| NosnyaError::Msg(m.into());
        let _one = self.status_edit.saving.try_lock().map_err(|_| err(SAVING))?;
        let (old, read) = self.newest_general(me);
        if !read {
            return Err(err(NOT_READ));
        }
        let now = now_secs();
        let expires = expiry.at(now);
        if !one_line(text).is_empty() && expires.is_some_and(|at| at <= now) {
            return Err(err(ENDED));
        }
        let (tags, content) = next_version(old.as_ref(), text, expires, self.my_emoji_tags(&one_line(text)));
        let prev = old.as_ref().map_or(0, |o| o.created_at);
        let (ev, json) = sign_list(me, KIND_STATUS.into(), &tags, &content, prev, &sign, TOO_LONG)?;
        if ev.created_at.as_secs() <= prev {
            return Err(err(ALTERED));
        }
        if slow {
            let (now, read) = self.newest_general(me);
            if !read {
                return Err(err(NOT_READ));
            }
            if now.map(|n| n.id) != old.map(|n| n.id) {
                return Err(err(CHANGED));
            }
        }
        if self.my_pubkey().as_deref() != Some(me) {
            return Err(err(SWITCHED));
        }
        self.store.ingest_own_event(&json)?;
        let sent = self.pool.publish_signed(&ev, &json);
        self.dirty.store(true, Ordering::Release);
        Ok(sent)
    }

    /// A profile on screen shows `p`: it is told when the status ends.
    pub(super) fn status_shown(&self, p: &Profile) {
        if p.status.is_some() {
            if let Some(at) = self.newest_status(&p.pubkey, GENERAL).as_ref().and_then(expires_at) {
                self.status_edit.ends.fetch_min(at, Ordering::AcqRel);
            }
        }
    }

    /// The profiles on screen read again once a status has ended.
    pub(super) fn poll_status_end(&self, now: u64) {
        let ends = &self.status_edit.ends;
        if ends.try_update(Ordering::AcqRel, Ordering::Acquire, |at| (at <= now).then_some(u64::MAX)).is_ok() {
            self.dirty.store(true, Ordering::Release);
        }
    }
}

#[uniffi::export]
impl Engine {
    /// Our status for the edit sheet. Asks the relays first (up to 5 s), like
    /// `my_profile_fields`; without an answer it is the one known here.
    pub fn my_status(&self) -> Result<EditableStatus, NosnyaError> {
        let me = self.my_pubkey().ok_or_else(|| NosnyaError::Msg("鍵を設定してください".into()))?;
        let now = now_secs();
        let live = self.newest_general(&me).0.filter(|n| expires_at(n).is_none_or(|at| at > now));
        let text = live.as_ref().map(|n| one_line(&n.content)).unwrap_or_default();
        let expires = live.as_ref().filter(|_| !text.is_empty()).and_then(expires_at);
        let emojis = live.iter().flat_map(|n| emoji_map(&n.tags)).map(|(shortcode, url)| CustomEmoji { shortcode, url, set: String::new() }).collect();
        Ok(EditableStatus { pubkey: me, text, expires, emojis })
    }

    /// How `text` will look once saved; empty when it has no custom emoji to draw.
    /// `emojis` are those of the status so far (`EditableStatus.emojis`).
    pub fn status_preview(&self, text: String, emojis: Vec<CustomEmoji>) -> Vec<Segment> {
        let text = one_line(&text);
        let mut tags: Vec<Vec<String>> = emojis.into_iter().map(|e| vec!["emoji".into(), e.shortcode, e.url]).collect();
        tags.extend(added_emoji(&tags, self.my_emoji_tags(&text)));
        status_segments(&text, &tags, TEXT_MAX)
    }

    /// Publish our status, or clear it with an empty `text`. `pubkey` is the account
    /// the sheet was opened for. Waits for a remote signer, like `update_profile`.
    pub fn save_status(&self, pubkey: String, text: String, expiry: StatusExpiry) -> Result<Vec<String>, NosnyaError> {
        let signer = self.keys.lock().unwrap().clone().ok_or_else(|| NosnyaError::Msg("鍵を設定してください".into()))?;
        if matches!(signer, Signer::ReadOnly(_)) {
            return Err(NosnyaError::Msg("閲覧専用のため変更できません".into()));
        }
        if signer.pubkey().to_hex() != pubkey {
            return Err(NosnyaError::Msg(SWITCHED.into()));
        }
        self.save_status_as(&pubkey, &text, &expiry, |b| self.sign_now(b, &signer), matches!(signer, Signer::Remote(_)))
    }
}

#[cfg(test)]
mod tests {
    use super::profile_refresh::tests::{relay, until, Shared};
    use super::*;

    fn status(who: &Keys, d: &str, text: &str, at: u64, tags: &[&[&str]]) -> Event {
        let tags = tags.iter().map(|t| Tag::parse(t.iter().copied()).unwrap());
        EventBuilder::new(Kind::from(KIND_STATUS), text).tag(Tag::identifier(d)).tags(tags).custom_created_at(Timestamp::from(at)).finalize(who).unwrap()
    }

    fn strings(tags: &[&[&str]]) -> Vec<Vec<String>> {
        tags.iter().map(|t| t.iter().map(|s| s.to_string()).collect()).collect()
    }

    fn message<T: std::fmt::Debug>(r: Result<T, NosnyaError>) -> String {
        r.unwrap_err().to_string()
    }

    struct World {
        _rt: tokio::runtime::Runtime,
        e: Arc<Engine>,
        me: Keys,
        hex: String,
        events: Shared<Event>,
        log: Shared<serde_json::Value>,
    }

    impl World {
        fn new(events: impl Fn(&Keys) -> Vec<Event>) -> Self {
            let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
            let me = Keys::generate();
            let events: Shared<Event> = Arc::new(Mutex::new(events(&me)));
            let (url, log) = relay(&rt, events.clone());
            let e = crate::engine::follows::tests::engine("status-edit", &me);
            e.set_fallback_relays(vec![url]);
            e.clone().start();
            until("connected", || e.connected_relays() == 1);
            Self { _rt: rt, e, hex: me.public_key().to_hex(), me, events, log }
        }

        fn save(&self, text: &str, expiry: StatusExpiry) -> Result<Vec<String>, NosnyaError> {
            self.e.save_status(self.hex.clone(), text.into(), expiry)
        }

        /// What the relay was sent.
        fn sent(&self) -> Vec<Event> {
            let log = self.log.lock().unwrap();
            log.iter().filter(|v| v[0] == "EVENT" && v[1]["kind"] == KIND_STATUS).map(|v| Event::from_json(v[1].to_string()).unwrap()).collect()
        }

        fn sent_nth(&self, n: usize) -> FeedNote {
            until("sent", || self.sent().len() >= n);
            assert_eq!(self.sent().len(), n);
            note_of(&self.sent()[n - 1])
        }
    }

    #[test]
    fn a_new_text_drops_what_was_about_the_old_one() {
        let k = Keys::generate();
        let other: &[&[&str]] = &[&["r", "https://example.com/"], &["emoji", "cat", "https://example.com/c.png"], &["emoji", "dog", "https://example.com/d.png"], &["expiration", "99"], &["alt", "x"], &["x-mine", "1", "2"]];
        let old = note_of(&status(&k, GENERAL, "with\n:cat: :dog:", 10, other));
        let (tags, content) = next_version(Some(&old), " with :cat:  :dog: ", Some(500), vec![]);
        assert_eq!(content, "with\n:cat: :dog:", "the same text");
        assert_eq!(tags, strings(&[&["d", GENERAL], other[0], other[1], other[2], other[4], other[5], &["expiration", "500"]]));
        let (tags, content) = next_version(Some(&old), "only\r\n:cat:", None, vec![]);
        assert_eq!(content, "only :cat:");
        assert_eq!(tags, strings(&[&["d", GENERAL], other[1], other[5]]));
        let (tags, content) = next_version(Some(&old), " \n", Some(500), vec![]);
        assert_eq!((tags, content.as_str()), (strings(&[&["d", GENERAL], other[5]]), ""), "cleared, without an expiry");
        assert_eq!(next_version(None, "hi", None, vec![]), (strings(&[&["d", GENERAL]]), "hi".to_string()));
    }

    #[test]
    fn emoji_tags_of_the_old_status_come_first_and_ours_fill_in() {
        let k = Keys::generate();
        let theirs: &[&[&str]] = &[&["emoji", "cat", "https://other.example/cat.png"], &["emoji", "dog", "https://other.example/dog.png"], &["emoji", "bad"]];
        let old = note_of(&status(&k, GENERAL, ":cat: :dog: :bad:", 10, theirs));
        let ours: &[&[&str]] = &[&["emoji", "cat", "https://ours.example/cat.png"], &["emoji", "fox", "https://ours.example/fox.png"]];
        let (tags, _) = next_version(Some(&old), ":cat::fox:", None, strings(ours));
        assert_eq!(tags, strings(&[&["d", GENERAL], theirs[0], ours[1]]), "dog was taken out, cat stays theirs");
        let (tags, _) = next_version(Some(&old), ":cat: :dog: :bad:", None, strings(&[ours[0], &["emoji", "bad", "https://ours.example/bad.png"]]));
        assert_eq!(tags, strings(&[&["d", GENERAL], theirs[0], theirs[1], theirs[2], &["emoji", "bad", "https://ours.example/bad.png"]]), "one without a picture is no emoji");
        assert_eq!(next_version(None, ":fox:", None, strings(&[ours[1]])).0, strings(&[&["d", GENERAL], ours[1]]));
    }

    #[test]
    fn expiries() {
        let now = now_secs();
        let at = |e: StatusExpiry| e.at(now).map(|t| t - now);
        assert_eq!([at(StatusExpiry::Never), at(StatusExpiry::HalfHour), at(StatusExpiry::OneHour), at(StatusExpiry::FourHours), at(StatusExpiry::Keep { at: now + 7 })], [None, Some(1800), Some(3600), Some(14400), Some(7)]);
        let midnight = StatusExpiry::Today.at(now).unwrap();
        assert!(midnight > now && midnight <= now + 25 * 3600);
        assert_eq!(next_midnight(midnight - 1), midnight);
        assert!(next_midnight(midnight) >= midnight + 23 * 3600, "the whole of the next day");
    }

    #[test]
    fn saved_with_emoji_of_our_list_and_of_the_status_so_far() {
        let other = ["emoji", "cat", "https://other.example/cat.png"];
        let w = World::new(|me| vec![status(me, GENERAL, "old :cat:", 1000, &[&other])]);
        let list = [["emoji", "cat", "https://ours.example/cat.png"], ["emoji", "fox", "https://ours.example/fox.png"], ["emoji", "owl", "https://ours.example/owl.png"]];
        let list = EventBuilder::new(Kind::from(10030), "").tags(list.iter().map(|t| Tag::parse(t.iter().copied()).unwrap())).finalize(&w.me).unwrap();
        w.e.store.ingest_own_event(&list.as_json()).unwrap();
        until("the list", || w.e.my_emojis().len() == 3);
        let now = w.e.my_status().unwrap();
        assert_eq!(now.emojis, [CustomEmoji { shortcode: "cat".into(), url: other[2].into(), set: String::new() }]);

        let text = ":cat::fox: :none:";
        let emoji = |code: &str, url: &str| Segment::Emoji { shortcode: code.into(), url: url.into() };
        let shown = [emoji("cat", other[2]), emoji("fox", "https://ours.example/fox.png"), Segment::Text { text: " :none:".into() }];
        assert_eq!(w.e.status_preview(text.into(), now.emojis.clone()), shown);
        assert_eq!(w.e.status_preview("no emoji".into(), now.emojis), []);
        w.save(text, StatusExpiry::Never).unwrap();
        assert_eq!(w.sent_nth(1).tags, strings(&[&["d", GENERAL], &other, &["emoji", "fox", "https://ours.example/fox.png"]]));
        assert_eq!(w.e.profile(w.hex.clone()).status_segments, shown, "as in the preview");
    }

    #[test]
    fn saved_after_the_newest_of_the_relays_and_cleared_with_the_song_left_alone() {
        // the relay has a later one than this device, from a clock that is ahead
        let ahead = now_secs() + 100;
        let w = World::new(|me| vec![status(me, GENERAL, "from elsewhere", ahead, &[&["r", "https://example.com/"]]), status(me, "music", "Song - Band", ahead, &[])]);
        w.e.store.ingest_own_event(&status(&w.me, GENERAL, "old", 1000, &[]).as_json()).unwrap();
        w.e.store.ingest_own_event(&w.events.lock().unwrap()[1].as_json()).unwrap();
        assert_eq!(w.e.my_status().unwrap(), EditableStatus { pubkey: w.hex.clone(), text: "from elsewhere".into(), expires: None, emojis: vec![] });

        // the same text with an end: its link stays
        w.save("from elsewhere", StatusExpiry::OneHour).unwrap();
        let first = w.sent_nth(1);
        assert_eq!((first.kind, first.created_at, first.content.as_str()), (30315, ahead + 1, "from elsewhere"));
        let end = first.tags[2][1].parse::<u64>().unwrap();
        assert!((3590..=3600).contains(&(end - now_secs())));
        assert_eq!(first.tags, strings(&[&["d", GENERAL], &["r", "https://example.com/"], &["expiration", &end.to_string()]]));
        assert_eq!(w.e.my_status().unwrap().expires, Some(end));
        assert_eq!(w.e.profile(w.hex.clone()).status.as_deref(), Some("from elsewhere"), "on the profile right away");

        w.save("at\nwork", StatusExpiry::Keep { at: end }).unwrap();
        let second = w.sent_nth(2);
        assert_eq!((second.created_at, second.content.as_str()), (ahead + 2, "at work"));
        assert_eq!(second.tags, strings(&[&["d", GENERAL], &["expiration", &end.to_string()]]));

        w.save("", StatusExpiry::Never).unwrap();
        let third = w.sent_nth(3);
        assert_eq!((third.created_at, third.content.as_str(), third.tags), (ahead + 3, "", strings(&[&["d", GENERAL]])));
        assert_eq!(w.e.my_status().unwrap(), EditableStatus { pubkey: w.hex.clone(), text: String::new(), expires: None, emojis: vec![] });
        let p = w.e.profile(w.hex.clone());
        assert_eq!((p.status, p.music.as_deref()), (None, Some("Song - Band")));
        assert!(w.sent().iter().all(|ev| ev.tags.identifier().as_deref() == Some(GENERAL)));
    }

    #[test]
    fn nothing_is_sent_when_it_cannot_be_saved() {
        let w = World::new(|_| vec![]);
        assert_eq!(message(w.save("x", StatusExpiry::Keep { at: now_secs() })), ENDED);
        // the signer refuses, changes the text, or the account changes while it is asked
        let as_me = |sign: &dyn Fn(EventBuilder) -> Result<Event, NosnyaError>, slow| w.e.save_status_as(&w.hex, "x", &StatusExpiry::Never, sign, slow);
        assert_eq!(message(as_me(&|_| Err(NosnyaError::Msg("no".into())), true)), "no");
        assert!(message(as_me(&|_| Ok(status(&w.me, GENERAL, "y", now_secs(), &[])), true)).contains("内容を変えた"));
        // a second tap while the signer is asked
        let twice = as_me(&|_| {
            assert_eq!(message(w.save("x", StatusExpiry::Never)), SAVING);
            Err(NosnyaError::Msg("no".into()))
        }, true);
        assert_eq!(message(twice), "no");
        // another device was faster than the signer
        let raced = as_me(&|b| {
            w.events.lock().unwrap().push(status(&w.me, GENERAL, "elsewhere", now_secs(), &[]));
            Ok(b.finalize(&w.me)?)
        }, true);
        assert_eq!(message(raced), CHANGED);
        let switched = as_me(&|b| {
            *w.e.keys.lock().unwrap() = Some(Signer::Local(Keys::generate()));
            Ok(b.finalize(&w.me)?)
        }, false);
        assert_eq!(message(switched), SWITCHED);
        assert_eq!(message(w.save("x", StatusExpiry::Never)), SWITCHED, "a sheet of the account before");
        *w.e.keys.lock().unwrap() = Some(Signer::ReadOnly(w.me.public_key()));
        assert_eq!(message(w.save("x", StatusExpiry::Never)), "閲覧専用のため変更できません");
        *w.e.keys.lock().unwrap() = Some(Signer::Local(w.me.clone()));
        std::thread::sleep(Duration::from_millis(200));
        assert!(w.sent().is_empty());
        assert_eq!(w.e.profile(w.hex.clone()).status.as_deref(), Some("elsewhere"));
        // and then it can be saved
        w.save("x", StatusExpiry::Never).unwrap();
        assert_eq!(w.sent_nth(1).content, "x");

        let offline = crate::engine::follows::tests::engine("status-offline", &w.me);
        assert_eq!(message(offline.save_status(w.hex.clone(), "x".into(), StatusExpiry::Never)), NOT_READ);
        assert_eq!(offline.my_status().unwrap().text, "");
    }

    #[test]
    fn shown_in_the_timeline_and_on_an_open_profile_until_it_ends() {
        let w = World::new(|_| vec![]);
        w.e.set_feed_statuses(true);
        let post = EventBuilder::new(Kind::TextNote, "hi").finalize(&w.me).unwrap();
        w.e.store.ingest_own_event(&post.as_json()).unwrap();
        let line = || w.e.feed("global".into(), 10, None).first().map(|r| r.status.clone());
        until("the post", || line() == Some(None));
        let end = now_secs() + 3;
        w.save("soon over", StatusExpiry::Keep { at: end }).unwrap();
        until("in the timeline", || line() == Some(Some("soon over".into())));
        let p = w.e.profile(w.hex.clone());
        assert_eq!(p.status.as_deref(), Some("soon over"));
        assert_eq!(w.e.status_edit.ends.load(Ordering::Acquire), end);
        until("told", || w.e.status_edit.ends.load(Ordering::Acquire) == u64::MAX);
        assert_eq!(w.e.profile(w.hex.clone()).status, None);
        assert_eq!(w.e.my_status().unwrap().text, "");
        until("gone from the timeline", || line() == Some(None));
    }
}
