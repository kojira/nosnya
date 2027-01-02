//! The song being listened to as a NIP-38 status (kind 30315, d = "music"), for
//! accounts that turned it on. The app tells what plays while it is in front; the
//! rules here say when something is sent. Any other status is left alone.
use super::feed_status::TEXT_MAX;
use super::*;
use crate::content::{status_segments, Segment};
use crate::cover::{song_links, web_url, CoverMissing, SongLinks, SongSource};
use crate::now_playing::{status_text, NowPlayingSong};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

pub(super) const KIND_STATUS: u16 = 30315;
const MUSIC: &str = "music";
const FILE: &str = "music-status.json";

/// A song counts once it has played this long; also how long to wait for the next
/// one after the end of a song.
const SETTLE: u64 = 15;
/// Nothing plays for a moment between two songs: only this much later it has stopped.
const STOPPED: u64 = 5;
/// Between two events.
const GAP: u64 = 60;
/// How long a song of unknown length is shown.
const UNKNOWN: u64 = 600;
const LONGEST: u64 = 3600;
/// With less left of the song it is not worth an event.
const SHORTEST: u64 = 10;
/// Songs whose links are remembered.
const KNOWN: usize = 50;
const REFUSED: &str = "リレーに受け付けられませんでした";

/// Whether the account shows its songs, and why that stopped by itself.
#[derive(uniffi::Record, Clone, Debug, Default, PartialEq)]
pub struct MusicStatus {
    pub on: bool,
    pub error: Option<String>,
}

/// Kept on this device, by account (hex pubkey).
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Saved {
    #[serde(default)]
    on: BTreeSet<String>,
    #[serde(default)]
    errors: BTreeMap<String, String>,
}

#[derive(Debug, PartialEq)]
enum Step {
    Show { content: String, expires: u64 },
    Clear,
    Wait(u64),
    Idle,
}

struct Playing {
    content: String,
    since: u64,
    ends: Option<u64>,
}

struct Shown {
    content: String,
    links: SongLinks,
    expires: u64,
    /// sent a second time, because the song went on after it expired
    extended: bool,
    event: String,
}

/// What plays and what was sent, for one account. Times are unix seconds.
#[derive(Default)]
struct Flow {
    in_front: bool,
    playing: Option<Playing>,
    /// since when nothing plays
    quiet: u64,
    shown: Option<Shown>,
    last_sent: Option<u64>,
    /// waiting for the signer
    sending: bool,
    /// waiting for the links of the song, before the signer is asked
    looking: bool,
}

impl Flow {
    fn heard(&mut self, content: Option<String>, left: Option<u64>, now: u64) {
        let was_in_front = std::mem::replace(&mut self.in_front, true);
        let Some(content) = content else {
            if self.playing.take().is_some() || !was_in_front {
                self.quiet = now;
            }
            self.shown.take_if(|s| s.expires <= now);
            return;
        };
        let since = self.playing.as_ref().filter(|p| was_in_front && p.content == content).map_or(now, |p| p.since);
        self.playing = Some(Playing { content, since, ends: left.map(|l| now + l) });
    }

    fn live(&self, now: u64) -> bool {
        self.shown.as_ref().is_some_and(|s| s.expires > now)
    }

    fn next(&self, now: u64) -> Step {
        if self.sending || self.looking || !self.in_front {
            return Step::Idle;
        }
        let free = self.last_sent.map_or(0, |t| t + GAP);
        let Some(p) = &self.playing else {
            let at = free.max(self.quiet + STOPPED);
            return match self.live(now) {
                false => Step::Idle,
                true if at > now => Step::Wait(at),
                true => Step::Clear,
            };
        };
        let mut at = now.max(free).max(p.since + SETTLE);
        if let Some(s) = self.shown.as_ref().filter(|s| s.content == p.content) {
            if s.extended {
                return Step::Idle;
            }
            at = at.max(s.expires + SETTLE);
        }
        let expires = match p.ends {
            // it should be over soon: see whether it really is
            Some(end) if at < end + SETTLE && at + SHORTEST > end => return Step::Wait(end + SETTLE),
            Some(end) if at < end => end.min(at + LONGEST),
            _ => at + UNKNOWN,
        };
        if at > now {
            return Step::Wait(at);
        }
        Step::Show { content: p.content.clone(), expires }
    }

    /// The signed event may still go out: the song is the same and not over.
    fn wants(&self, content: &str, expires: u64, now: u64) -> bool {
        expires > now && self.playing.as_ref().is_some_and(|p| p.content == content)
    }

    fn sent(&mut self, content: String, links: SongLinks, expires: u64, event: String) {
        let extended = self.shown.as_ref().is_some_and(|s| s.content == content);
        self.shown = Some(Shown { content, links, expires, extended, event });
    }
}

/// The song as the device told it, and where its cover is.
type Origin = (NowPlayingSong, SongSource);

#[derive(Default)]
struct State {
    saved: Saved,
    flow: Flow,
    /// of what plays now
    origin: Option<Origin>,
    /// what Apple said, newest last
    known: VecDeque<(Origin, SongLinks)>,
    /// moves when what waits for links or a signature must not go out any more
    turn: u64,
    /// newest `created_at` used: a later event must replace it
    last_at: u64,
    /// newest event, so that an undelivered one is not sent after it
    last_event: Option<String>,
    timer: Option<tokio::task::JoinHandle<()>>,
}

impl State {
    fn stop_timer(&mut self) {
        if let Some(t) = self.timer.take() {
            t.abort();
        }
    }

    /// The links of what plays now, or what has to be asked first.
    fn links(&self, content: &str) -> Result<SongLinks, Origin> {
        // sent once more: as it was, unless Apple did not answer then
        if let Some(s) = self.flow.shown.as_ref().filter(|s| s.content == content && s.links.missing != Some(CoverMissing::NoAnswer)) {
            return Ok(s.links.clone());
        }
        let Some(origin) = &self.origin else { return Ok(SongLinks::default()) };
        if let SongSource::Pictures { .. } = origin.1 {
            return Ok(song_links(&origin.1, &origin.0).unwrap_or_default());
        }
        self.known.iter().find(|(o, _)| o == origin).map(|(_, l)| l.clone()).ok_or_else(|| origin.clone())
    }

    fn remember(&mut self, origin: Origin, links: SongLinks) {
        if self.known.len() >= KNOWN {
            self.known.pop_front();
        }
        self.known.push_back((origin, links));
    }

    /// Forget the song and what was shown; whether something was still shown.
    fn reset(&mut self, now: u64) -> bool {
        let live = self.flow.live(now);
        self.stop_timer();
        self.turn += 1;
        self.flow = Flow { last_sent: self.flow.last_sent, ..Default::default() };
        live
    }
}

type LookUp = dyn Fn(&SongSource, &NowPlayingSong) -> Option<SongLinks> + Send + Sync;

pub(super) struct Music {
    path: std::path::PathBuf,
    /// `song_links`; the tests answer themselves
    look_up: Mutex<Arc<LookUp>>,
    state: Mutex<State>,
}

impl Music {
    pub(super) fn open(data_dir: &str) -> Self {
        let path = Path::new(data_dir).join(FILE);
        let saved = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { path, look_up: Mutex::new(Arc::new(song_links)), state: Mutex::new(State { saved, ..Default::default() }) }
    }

    fn save(&self, saved: &Saved) {
        let tmp = self.path.with_extension("tmp");
        if serde_json::to_vec(saved).is_ok_and(|b| std::fs::write(&tmp, b).is_ok()) {
            let _ = std::fs::rename(&tmp, &self.path);
        }
    }

    /// Off for `me`, with the reason: the signer or the relays are not asked again.
    fn fail(&self, st: &mut State, me: &str, reason: String, now: u64) {
        st.reset(now);
        st.saved.on.remove(me);
        st.saved.errors.insert(me.into(), reason);
        self.save(&st.saved);
    }
}

fn can_sign(s: &Signer) -> bool {
    !matches!(s, Signer::ReadOnly(_))
}

pub(super) fn now_secs() -> u64 {
    Timestamp::now().as_secs()
}

/// The event of `content` (empty: nothing is played), always d = "music".
fn status_event(content: &str, links: &SongLinks, expires: Option<u64>, at: u64) -> EventBuilder {
    let link = |name: &str, url: &Option<String>| url.as_ref().map(|u| Tag::custom(name, [u.as_str()]));
    let tags = [Some(Tag::identifier(MUSIC)), expires.map(|e| Tag::expiration(Timestamp::from(e))), link("r", &links.page), link("image", &links.picture)];
    EventBuilder::new(Kind::from(KIND_STATUS), content).tags(tags.into_iter().flatten()).custom_created_at(Timestamp::from(at))
}

/// When a status ends by itself (NIP-40, unix seconds).
pub(super) fn expires_at(n: &crate::store::FeedNote) -> Option<u64> {
    n.tags.iter().filter(|t| t.first().is_some_and(|k| k == "expiration")).filter_map(|t| t.get(1)?.parse().ok()).min()
}

async fn sign(b: EventBuilder, signer: &Signer) -> Result<Event, String> {
    match signer {
        Signer::Local(keys) => b.finalize(keys).map_err(|e| e.to_string()),
        Signer::Remote(r) => r.sign(b.finalize_unsigned(r.user_pubkey())).await,
        Signer::ReadOnly(_) => Err("閲覧専用のため投稿できません".into()),
    }
}

#[uniffi::export]
impl Engine {
    /// For the account in use.
    pub fn music_status(&self) -> MusicStatus {
        let Some(signer) = self.keys.lock().unwrap().clone().filter(can_sign) else { return MusicStatus::default() };
        let me = signer.pubkey().to_hex();
        let st = self.music.state.lock().unwrap();
        MusicStatus { on: st.saved.on.contains(&me), error: st.saved.errors.get(&me).cloned() }
    }

    /// Show the songs of the account in use on its profile. Off also clears what is shown.
    pub fn set_music_status(&self, on: bool) {
        self.set_music_status_at(on, now_secs());
    }

    /// The song playing now, None when nothing plays. Tell every change, and once when
    /// the app comes to the front. `left`: seconds to the end of the song, if known.
    /// `source`: where its cover is, if the device knows; looked up only for a song that is sent.
    pub fn music_playing(&self, song: Option<NowPlayingSong>, source: Option<SongSource>, left: Option<u32>) {
        self.music_playing_at(song, source, left, now_secs());
    }

    /// The app is not in front any more. What is shown stays until it expires.
    pub fn music_away(&self) {
        self.music_away_at(now_secs());
    }
}

impl Engine {
    fn set_music_status_at(&self, on: bool, now: u64) {
        let Some(signer) = self.keys.lock().unwrap().clone().filter(can_sign) else { return };
        let me = signer.pubkey().to_hex();
        let mut st = self.music.state.lock().unwrap();
        st.saved.errors.remove(&me);
        if on {
            st.saved.on.insert(me);
        } else {
            st.saved.on.remove(&me);
            if st.reset(now) {
                self.music_goodbye(&mut st, signer, now);
            }
        }
        self.music.save(&st.saved);
    }

    fn music_playing_at(&self, song: Option<NowPlayingSong>, source: Option<SongSource>, left: Option<u32>, now: u64) {
        let content = song.as_ref().map(status_text).filter(|c| !c.is_empty());
        {
            let mut st = self.music.state.lock().unwrap();
            st.origin = song.zip(source);
            st.flow.heard(content, left.map(u64::from), now);
        }
        self.music_step(now);
    }

    fn music_away_at(&self, now: u64) {
        let signer = self.keys.lock().unwrap().clone();
        let mut st = self.music.state.lock().unwrap();
        st.stop_timer();
        st.flow.in_front = false;
        // nothing is sent behind other apps
        if std::mem::take(&mut st.flow.looking) {
            st.turn += 1;
        }
        // stopped a moment ago: there is no later to clear it
        if st.flow.playing.is_none() && !st.flow.sending && st.flow.live(now) {
            st.flow.shown = None;
            if let Some(signer) = signer {
                self.music_goodbye(&mut st, signer, now);
            }
        }
    }

    /// Another account (or none), or another way to sign: the songs of `old` end here.
    pub(super) fn music_session_changed(&self, old: Option<Signer>, new: Option<&Signer>) {
        let Some(old) = old else { return };
        if new.is_some_and(|n| n.pubkey() == old.pubkey() && can_sign(n)) {
            return;
        }
        let now = now_secs();
        let mut st = self.music.state.lock().unwrap();
        if st.reset(now) {
            self.music_goodbye(&mut st, old, now);
        }
    }

    /// Do what is due now, or wait for it with one timer.
    fn music_step(&self, now: u64) {
        let Some(signer) = self.keys.lock().unwrap().clone().filter(can_sign) else { return };
        let me = signer.pubkey().to_hex();
        let mut st = self.music.state.lock().unwrap();
        st.stop_timer();
        if !st.saved.on.contains(&me) {
            return;
        }
        let step = st.flow.next(now);
        if let Step::Wait(at) = step {
            let weak = self.me.lock().unwrap().clone();
            st.timer = Some(self.rt.spawn(async move {
                tokio::time::sleep(Duration::from_secs(at.saturating_sub(now))).await;
                if let Some(e) = weak.upgrade() {
                    e.music_step(now_secs().max(at));
                }
            }));
            return;
        }
        if step == Step::Idle {
            return;
        }
        if st.flow.shown.as_ref().is_some_and(|s| self.pool.refused(&s.event)) {
            self.music.fail(&mut st, &me, REFUSED.into(), now);
            self.dirty.store(true, std::sync::atomic::Ordering::Release);
            return;
        }
        let Step::Show { content, expires } = step else {
            return self.music_sign(&mut st, signer, String::new(), SongLinks::default(), None, now);
        };
        match st.links(&content) {
            Ok(links) => self.music_sign(&mut st, signer, content, links, Some(expires), now),
            Err(origin) => self.music_look_up(&mut st, signer, content, expires, origin, now),
        }
    }

    /// Ask for the links of a song that is due, then have it signed.
    fn music_look_up(&self, st: &mut State, signer: Signer, content: String, expires: u64, origin: Origin, now: u64) {
        st.flow.looking = true;
        let (turn, weak, look_up) = (st.turn, self.me.lock().unwrap().clone(), self.music.look_up.lock().unwrap().clone());
        self.rt.spawn_blocking(move || {
            let found = look_up(&origin.1, &origin.0);
            if let Some(e) = weak.upgrade() {
                e.music_looked_up(found, turn, signer, content, expires, origin, now);
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn music_looked_up(&self, found: Option<SongLinks>, turn: u64, signer: Signer, content: String, expires: u64, origin: Origin, asked: u64) {
        let now = now_secs().max(asked);
        let mut st = self.music.state.lock().unwrap();
        // turned off, logged out or behind another app meanwhile
        if st.turn != turn {
            return;
        }
        st.flow.looking = false;
        // no answer: the song goes out without links, and is asked about again another time
        let links = found.clone().unwrap_or_else(|| SongLinks::none(CoverMissing::NoAnswer));
        let same = st.origin.as_ref() == Some(&origin);
        if let Some(found) = found {
            st.remember(origin, found);
        }
        if same && st.flow.wants(&content, expires, now) {
            return self.music_sign(&mut st, signer, content, links, Some(expires), now);
        }
        drop(st);
        self.music_step(now);
    }

    /// Have one event signed and sent; without `expires` it clears what is shown.
    fn music_sign(&self, st: &mut State, signer: Signer, content: String, links: SongLinks, expires: Option<u64>, now: u64) {
        let me = signer.pubkey().to_hex();
        st.flow.sending = true;
        st.flow.last_sent = Some(now);
        let event = status_event(&content, &links, expires, self.music_created_at(st, &me, now));
        let (turn, weak) = (st.turn, self.me.lock().unwrap().clone());
        self.rt.spawn(async move {
            let signed = sign(event, &signer).await;
            if let Some(e) = weak.upgrade() {
                e.music_signed(signed, turn, &me, (content, links), expires, now);
            }
        });
    }

    fn music_signed(&self, signed: Result<Event, String>, turn: u64, me: &str, (content, links): (String, SongLinks), expires: Option<u64>, asked: u64) {
        let now = now_secs().max(asked);
        let mut st = self.music.state.lock().unwrap();
        // turned off or logged out meanwhile
        if st.turn != turn {
            return;
        }
        st.flow.sending = false;
        match signed {
            Err(reason) => self.music.fail(&mut st, me, reason, now),
            Ok(ev) => match expires {
                Some(expires) if st.flow.wants(&content, expires, now) => {
                    self.music_send(&mut st, &ev);
                    st.flow.sent(content, links, expires, ev.id.to_hex());
                }
                Some(_) => {}
                None => {
                    self.music_send(&mut st, &ev);
                    st.flow.shown = None;
                }
            },
        }
        drop(st);
        self.dirty.store(true, std::sync::atomic::Ordering::Release);
        self.music_step(now);
    }

    /// Clear what is shown, once, whatever happens to the account afterwards.
    fn music_goodbye(&self, st: &mut State, signer: Signer, now: u64) {
        st.flow.last_sent = Some(now);
        let event = status_event("", &SongLinks::default(), None, self.music_created_at(st, &signer.pubkey().to_hex(), now));
        let weak = self.me.lock().unwrap().clone();
        self.rt.spawn(async move {
            let signed = sign(event, &signer).await;
            if let (Some(e), Ok(ev)) = (weak.upgrade(), signed) {
                e.music_send(&mut e.music.state.lock().unwrap(), &ev);
            }
        });
    }

    fn music_send(&self, st: &mut State, ev: &Event) {
        let json = ev.as_json();
        if let Some(old) = st.last_event.replace(ev.id.to_hex()) {
            self.pool.forget(&old);
        }
        self.pool.publish_signed(ev, &json);
        let _ = self.store.ingest_own_event(&json);
    }

    /// Later than every music status of `me` we know of.
    fn music_created_at(&self, st: &mut State, me: &str, now: u64) -> u64 {
        let newest = self.newest_status(me, MUSIC).map_or(0, |n| n.created_at);
        st.last_at = now.max(newest + 1).max(st.last_at + 1);
        st.last_at
    }

    pub(super) fn newest_status(&self, pubkey: &str, d: &str) -> Option<crate::store::FeedNote> {
        self.store.feed(&serde_json::json!({"kinds": [KIND_STATUS], "authors": [pubkey], "#d": [d]}), 1, None).ok()?.pop()
    }

    /// The NIP-38 status `d` of a profile: not expired, not empty, without muted words.
    /// With its custom emoji (`status_segments`).
    pub(super) fn user_status(&self, pubkey: &str, d: &str, now: u64) -> Option<(String, Vec<Segment>)> {
        self.shown_status(pubkey, d, now).map(|(text, n)| (text.clone(), status_segments(&text, &n.tags, TEXT_MAX)))
    }

    /// The song of a profile, with those of its links that are fit to be opened.
    pub(super) fn user_song(&self, pubkey: &str, now: u64) -> Option<(String, (Vec<Segment>, SongLinks))> {
        let (text, n) = self.shown_status(pubkey, MUSIC, now)?;
        let segments = status_segments(&text, &n.tags, usize::MAX);
        Some((text, (segments, self.links_of_song(&n))))
    }

    pub(super) fn links_of_song(&self, n: &crate::store::FeedNote) -> SongLinks {
        let link = |name: &str| n.tags.iter().filter(|t| t.first().is_some_and(|k| k == name)).find_map(|t| web_url(t.get(1)?));
        let (page, picture) = (link("r"), link("image"));
        // ours: this device knows why there is no cover
        let missing = self.music.state.lock().unwrap().flow.shown.as_ref().filter(|s| s.event == n.id).and_then(|s| s.links.missing);
        SongLinks { page, picture, missing }
    }

    fn shown_status(&self, pubkey: &str, d: &str, now: u64) -> Option<(String, crate::store::FeedNote)> {
        let n = self.newest_status(pubkey, d)?;
        let expired = expires_at(&n).is_some_and(|x| x <= now);
        let text = n.content.trim().to_string();
        (!expired && !text.is_empty() && !crate::mute_rules::has_muted_word(&self.mutes().words, &text)).then_some((text, n))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: u64 = 1_000_000;

    fn show(content: &str, expires: u64) -> Step {
        Step::Show { content: content.into(), expires }
    }

    /// Hears `content` with `left` seconds to go.
    fn hear(f: &mut Flow, content: &str, left: Option<u64>, now: u64) -> Step {
        f.heard(Some(content.into()), left, now);
        f.next(now)
    }

    fn send(f: &mut Flow, now: u64) {
        let Step::Show { content, expires } = f.next(now) else { panic!("nothing to show at {}", now - T) };
        f.last_sent = Some(now);
        f.sent(content, SongLinks::default(), expires, "id".into());
    }

    #[test]
    fn a_song_is_shown_after_fifteen_seconds_until_it_ends() {
        let mut f = Flow::default();
        assert_eq!(hear(&mut f, "A", Some(200), T), Step::Wait(T + 15));
        assert_eq!(hear(&mut f, "A", Some(190), T + 10), Step::Wait(T + 15), "the same song goes on");
        assert_eq!(hear(&mut f, "B", Some(300), T + 14), Step::Wait(T + 29), "another song starts again");
        assert_eq!(f.next(T + 29), show("B", T + 314));
    }

    #[test]
    fn the_expiry_has_a_default_and_a_limit() {
        let mut f = Flow::default();
        hear(&mut f, "radio", None, T);
        assert_eq!(f.next(T + 15), show("radio", T + 615));
        hear(&mut f, "mix", Some(9000), T);
        assert_eq!(f.next(T + 15), show("mix", T + 3615));
        assert_eq!(hear(&mut f, "nearly over", Some(20), T), Step::Wait(T + 35), "not worth an event");
    }

    #[test]
    fn a_song_is_sent_once_and_once_more_when_it_goes_on() {
        let mut f = Flow::default();
        hear(&mut f, "A", Some(100), T);
        send(&mut f, T + 15);
        assert_eq!(f.next(T + 16), Step::Wait(T + 115), "after its end, leaving time for the next song");
        assert_eq!(hear(&mut f, "A", Some(50), T + 50), Step::Wait(T + 115));
        assert_eq!(f.next(T + 115), show("A", T + 715));
        send(&mut f, T + 115);
        for now in [T + 116, T + 800, T + 90_000] {
            assert_eq!(f.next(now), Step::Idle);
        }
    }

    #[test]
    fn events_are_a_minute_apart() {
        let mut f = Flow::default();
        hear(&mut f, "A", Some(200), T);
        send(&mut f, T + 15);
        assert_eq!(hear(&mut f, "B", Some(200), T + 20), Step::Wait(T + 75));
        assert_eq!(f.next(T + 75), show("B", T + 220));
        // back to the one that is shown
        assert_eq!(hear(&mut f, "A", Some(120), T + 40), Step::Wait(T + 215));
    }

    #[test]
    fn stopping_clears_once_and_a_short_pause_sends_nothing() {
        let mut f = Flow::default();
        hear(&mut f, "A", Some(300), T);
        f.heard(None, None, T + 5);
        assert_eq!(f.next(T + 5), Step::Idle, "nothing was shown");
        hear(&mut f, "A", Some(300), T + 10);
        send(&mut f, T + 25);
        f.heard(None, None, T + 30);
        assert_eq!(f.next(T + 30), Step::Wait(T + 85));
        assert_eq!(hear(&mut f, "A", Some(270), T + 40), Step::Wait(T + 325), "on again: still shown");
        f.heard(None, None, T + 100);
        assert_eq!(f.next(T + 100), Step::Wait(T + 105), "perhaps between two songs");
        f.heard(None, None, T + 104);
        assert_eq!(f.next(T + 105), Step::Clear);
        f.shown = None;
        assert_eq!(f.next(T + 200), Step::Idle);
    }

    #[test]
    fn nothing_is_due_behind_other_apps_or_while_the_signer_is_asked() {
        let mut f = Flow::default();
        hear(&mut f, "A", Some(300), T);
        f.in_front = false;
        assert_eq!(f.next(T + 20), Step::Idle);
        assert_eq!(hear(&mut f, "A", Some(200), T + 100), Step::Wait(T + 115), "fifteen seconds in front");
        f.sending = true;
        assert_eq!(f.next(T + 115), Step::Idle);
    }

    fn engine(tag: &str) -> (Arc<Engine>, Keys) {
        let me = Keys::generate();
        let e = crate::engine::follows::tests::engine(tag, &me);
        *e.me.lock().unwrap() = Arc::downgrade(&e);
        (e, me)
    }

    fn song(title: &str) -> Option<NowPlayingSong> {
        Some(NowPlayingSong { title: title.into(), artist: "Band".into(), album: "Album".into() })
    }

    fn statuses(e: &Engine, k: &Keys) -> Vec<crate::store::FeedNote> {
        e.store.feed(&serde_json::json!({"kinds": [30315], "authors": [k.public_key().to_hex()]}), 50, None).unwrap()
    }

    fn until(what: &str, ok: impl Fn() -> bool) {
        for _ in 0..500 {
            if ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("{what}");
    }

    fn listen(e: &Engine, k: &Keys, title: &str, now: u64) {
        e.music_playing_at(song(title), None, Some(200), now);
        e.music_step(now + SETTLE);
        until("the song is shown", || e.user_status(&k.public_key().to_hex(), "music", now).map(|s| s.0) == Some(status_text(&song(title).unwrap())));
        until("the event is noted", || !e.music.state.lock().unwrap().flow.sending);
    }

    fn cleared(e: &Engine, k: &Keys) {
        until("cleared", || e.newest_status(&k.public_key().to_hex(), "music").is_some_and(|n| n.content.is_empty()));
    }

    #[test]
    fn the_event_is_a_music_status_and_general_stays() {
        let (e, me) = engine("music-event");
        let now = now_secs();
        let general = EventBuilder::new(Kind::from(KIND_STATUS), "at work").tag(Tag::identifier("general")).finalize(&me).unwrap();
        e.store.ingest_own_event(&general.as_json()).unwrap();
        e.music_playing_at(song("off"), None, None, now);
        e.music_step(now + 20);
        assert_eq!(statuses(&e, &me).len(), 1, "off at first");
        e.set_music_status_at(true, now);
        listen(&e, &me, "A #1", now);
        let hex = me.public_key().to_hex();
        let n = e.newest_status(&hex, "music").unwrap();
        assert_eq!(n.content, "A ＃1 - Band");
        assert_eq!(n.tags, [vec!["d".to_string(), "music".into()], vec!["expiration".into(), (now + 200).to_string()]]);
        let p = e.profile(hex.clone());
        assert_eq!((p.status.as_deref(), p.music.as_deref()), (Some("at work"), Some("A ＃1 - Band")));
        e.set_muted_word_local("band".into(), true).unwrap();
        assert_eq!(e.profile(hex.clone()).music, None);
        e.set_muted_word_local("band".into(), false).unwrap();
        assert_eq!(e.user_status(&hex, "music", now + 200), None, "expired");
        e.set_music_status_at(false, now + 30);
        cleared(&e, &me);
        assert_eq!(e.profile(hex.clone()).music, None);
        assert_eq!(e.newest_status(&hex, "general").unwrap().id, general.id.to_hex());
        assert!(statuses(&e, &me).iter().all(|n| n.id == general.id.to_hex() || n.tags[0] == ["d", "music"]));
    }

    #[test]
    fn logging_out_clears_and_another_account_shows_nothing() {
        let (e, me) = engine("music-accounts");
        let now = now_secs();
        e.set_music_status_at(true, now);
        listen(&e, &me, "A", now);
        let other = Keys::generate();
        e.set_mute_session(Some(Signer::Local(other.clone())));
        cleared(&e, &me);
        assert_eq!(e.music_status(), MusicStatus::default());
        e.music_playing_at(song("B"), None, None, now + 100);
        e.music_step(now + 200);
        std::thread::sleep(Duration::from_millis(100));
        assert!(statuses(&e, &other).is_empty());
        // the first account kept its setting
        e.set_mute_session(Some(Signer::Local(me.clone())));
        assert!(e.music_status().on);
        listen(&e, &me, "C", now + 300);
        e.logout();
        cleared(&e, &me);
        assert!(statuses(&e, &other).is_empty());
    }

    #[test]
    fn a_refusal_turns_it_off_with_the_reason() {
        let (e, me) = engine("music-refused");
        let now = now_secs();
        e.set_music_status_at(true, now);
        // looking at the account without its key sends nothing and keeps the setting
        *e.keys.lock().unwrap() = Some(Signer::ReadOnly(me.public_key()));
        e.music_playing_at(song("A"), None, Some(200), now);
        e.music_step(now + SETTLE);
        assert_eq!(e.music_status(), MusicStatus::default());
        *e.keys.lock().unwrap() = Some(Signer::Local(me.clone()));
        assert!(e.music_status().on);
        // the signer says no
        let turn = e.music.state.lock().unwrap().turn;
        e.music_signed(Err("no".into()), turn, &me.public_key().to_hex(), ("A - Band".into(), SongLinks::default()), Some(now + 200), now + SETTLE);
        assert_eq!(e.music_status(), MusicStatus { on: false, error: Some("no".into()) });
        e.music_playing_at(song("B"), None, Some(200), now + 100);
        e.music_step(now + 200);
        assert!(!e.music.state.lock().unwrap().flow.sending, "not asked again");
        // the reason is there after a restart, and goes when it is turned on again
        let saved: Saved = serde_json::from_slice(&std::fs::read(&e.music.path).unwrap()).unwrap();
        assert!(saved.on.is_empty() && saved.errors.len() == 1);
        e.set_music_status_at(true, now + 300);
        assert_eq!(e.music_status(), MusicStatus { on: true, error: None });
        // every relay said no to the first song: the next one is not sent
        listen(&e, &me, "C", now + 300);
        let id = e.newest_status(&me.public_key().to_hex(), "music").unwrap().id;
        e.pool.note_refused(&id);
        e.music_playing_at(song("D"), None, Some(200), now + 400);
        e.music_step(now + 415);
        assert_eq!(e.music_status(), MusicStatus { on: false, error: Some(REFUSED.into()) });
        assert_eq!(statuses(&e, &me).last().unwrap().content, "C - Band");
    }

    #[test]
    fn what_was_signed_after_turning_off_is_not_sent() {
        let (e, me) = engine("music-late");
        let now = now_secs();
        e.set_music_status_at(true, now);
        e.music_playing_at(song("A"), None, Some(200), now);
        let turn = e.music.state.lock().unwrap().turn;
        e.set_music_status_at(false, now + 1);
        let ev = status_event("A - Band", &SongLinks::default(), Some(now + 200), now).finalize(&me).unwrap();
        e.music_signed(Ok(ev), turn, &me.public_key().to_hex(), ("A - Band".into(), SongLinks::default()), Some(now + 200), now);
        assert!(statuses(&e, &me).is_empty());
    }

    #[test]
    fn leaving_right_after_the_music_stopped_clears() {
        let (e, me) = engine("music-away");
        let now = now_secs();
        e.set_music_status_at(true, now);
        listen(&e, &me, "A", now);
        e.music_away_at(now + 20);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(statuses(&e, &me).last().unwrap().content, "A - Band", "it plays on and expires by itself");
        e.music_playing_at(None, None, None, now + 25);
        e.music_away_at(now + 26);
        cleared(&e, &me);
    }

    const PAGE: &str = "https://music.apple.com/jp/album/a/1?i=7";
    const PICTURE: &str = "https://is1-ssl.mzstatic.com/image/thumb/a/200x200bb.jpg";

    fn apple() -> SongLinks {
        SongLinks { page: Some(PAGE.into()), picture: Some(PICTURE.into()), missing: None }
    }

    fn store(id: &str) -> Option<SongSource> {
        Some(SongSource::Store { id: id.into(), country: "jp".into() })
    }

    /// The engine with songs on, a look-up that gives `answer` once `open`, and how often it was asked.
    type Asked = Arc<std::sync::atomic::AtomicUsize>;
    fn linked(tag: &str, now: u64, open: bool, answer: Option<SongLinks>) -> (Arc<Engine>, Keys, Asked, std::sync::mpsc::Sender<()>) {
        let (e, me) = engine(tag);
        let asked = Asked::default();
        let (go, gate) = std::sync::mpsc::channel();
        let (count, gate) = (asked.clone(), Mutex::new(gate));
        *e.music.look_up.lock().unwrap() = Arc::new(move |_, _| {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if !open {
                let _ = gate.lock().unwrap().recv_timeout(Duration::from_secs(5));
            }
            answer.clone()
        });
        e.set_music_status_at(true, now);
        (e, me, asked, go)
    }

    fn count(asked: &Asked) -> usize {
        asked.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn idle(e: &Engine) {
        until("nothing is pending", || {
            let st = e.music.state.lock().unwrap();
            !st.flow.looking && !st.flow.sending
        });
    }

    /// Plays `title` for fifteen seconds; what is then shown.
    fn play(e: &Engine, k: &Keys, title: &str, source: Option<SongSource>, now: u64) -> crate::store::FeedNote {
        e.music_playing_at(song(title), source, Some(200), now);
        e.music_step(now + SETTLE);
        idle(e);
        let n = e.newest_status(&k.public_key().to_hex(), "music").unwrap();
        assert_eq!(n.content, format!("{title} - Band"));
        n
    }

    fn links_of(n: &crate::store::FeedNote) -> Vec<Vec<String>> {
        n.tags.iter().filter(|t| t[0] != "d" && t[0] != "expiration").cloned().collect()
    }

    fn apple_tags() -> Vec<Vec<String>> {
        vec![vec!["r".into(), PAGE.into()], vec!["image".into(), PICTURE.into()]]
    }

    #[test]
    fn the_links_go_out_with_the_song_and_stay_when_it_goes_on() {
        let now = now_secs();
        let (e, me, asked, _go) = linked("music-links", now, true, Some(apple()));
        let hex = me.public_key().to_hex();
        e.music_playing_at(song("A"), store("7"), Some(200), now);
        assert_eq!(count(&asked), 0, "not before the song is sent");
        assert_eq!(links_of(&play(&e, &me, "A", store("7"), now)), apple_tags());
        let p = e.profile(hex.clone());
        assert_eq!((p.music.as_deref(), p.music_page.as_deref(), p.music_cover.as_deref()), (Some("A - Band"), Some(PAGE), Some(PICTURE)));
        // it goes on after it expired: one more event, the same links, nobody is asked
        e.music_step(now + 200 + SETTLE);
        idle(&e);
        let n = e.newest_status(&hex, "music").unwrap();
        assert!(e.music.state.lock().unwrap().flow.shown.as_ref().unwrap().extended);
        assert_eq!((links_of(&n), count(&asked)), (apple_tags(), 1));
        // another song, then the first again: remembered
        play(&e, &me, "B", store("8"), now + 400);
        assert_eq!(links_of(&play(&e, &me, "A", store("7"), now + 600)), apple_tags());
        assert_eq!(count(&asked), 2);
        // without a number nobody is asked; the address of a music app is taken as it is
        assert!(links_of(&play(&e, &me, "C", None, now + 800)).is_empty());
        let pictures = Some(SongSource::Pictures { urls: vec!["https://i.scdn.co/image/a".into()] });
        assert_eq!(links_of(&play(&e, &me, "D", pictures, now + 1000)), [["image", "https://i.scdn.co/image/a"]]);
        assert_eq!(count(&asked), 2);
        e.set_music_status_at(false, now + 1020);
        cleared(&e, &me);
        assert!(links_of(&e.newest_status(&hex, "music").unwrap()).is_empty());
    }

    #[test]
    fn without_an_answer_the_song_goes_out_alone() {
        let now = now_secs();
        let (e, me, asked, _go) = linked("music-no-answer", now, true, None);
        assert!(links_of(&play(&e, &me, "A", store("7"), now)).is_empty());
        assert_eq!(e.music.state.lock().unwrap().flow.last_sent, Some(now + SETTLE));
        assert_eq!(e.music_status(), MusicStatus { on: true, error: None });
        play(&e, &me, "B", store("8"), now + 200);
        play(&e, &me, "A", store("7"), now + 400);
        assert_eq!(count(&asked), 3, "no answer is not remembered");
    }

    #[test]
    fn a_song_that_goes_on_is_asked_about_again_only_without_an_answer() {
        let now = now_secs();
        for (i, (first, asks)) in [(None, 2), (Some(SongLinks::none(CoverMissing::NotFound)), 1)].into_iter().enumerate() {
            let (e, me, asked, _go) = linked(&format!("music-again-{i}"), now, true, None);
            let count_up = asked.clone();
            *e.music.look_up.lock().unwrap() = Arc::new(move |_, _| match count_up.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
                0 => first.clone(),
                _ => Some(apple()),
            });
            assert!(links_of(&play(&e, &me, "A", store("7"), now)).is_empty());
            e.music_step(now + 199);
            assert_eq!(count(&asked), 1, "not before it is sent again");
            e.music_step(now + 200 + SETTLE);
            idle(&e);
            let n = e.newest_status(&me.public_key().to_hex(), "music").unwrap();
            assert!(e.music.state.lock().unwrap().flow.shown.as_ref().unwrap().extended);
            assert_eq!(links_of(&n), if asks == 2 { apple_tags() } else { vec![] });
            assert_eq!(count(&asked), asks);
            // no further event for it
            e.music_step(now + 5000);
            idle(&e);
            assert_eq!((e.newest_status(&me.public_key().to_hex(), "music").unwrap().id, count(&asked)), (n.id, asks));
        }
    }

    #[test]
    fn links_are_not_kept_over_a_restart() {
        let now = now_secs();
        let (e, me, _, _go) = linked("music-restart", now, true, None);
        play(&e, &me, "A", store("7"), now);
        let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&e.music.path).unwrap()).unwrap();
        assert!(saved.as_object().unwrap().keys().all(|k| k == "on" || k == "errors"));
        let dir = e.music.path.parent().unwrap().to_str().unwrap().to_string();
        let again = Music::open(&dir);
        let st = again.state.lock().unwrap();
        assert!(st.flow.shown.is_none() && st.known.is_empty(), "the song is asked about anew");
    }

    #[test]
    fn why_there_is_no_cover_is_known_here_only() {
        let now = now_secs();
        let answers = [
            (store("7"), None, CoverMissing::NoAnswer),
            (store("7"), Some(SongLinks::none(CoverMissing::NotFound)), CoverMissing::NotFound),
        ];
        for (i, (source, answer, why)) in answers.into_iter().enumerate() {
            let (e, me, _, _go) = linked(&format!("music-missing-{i}"), now, true, answer);
            let hex = me.public_key().to_hex();
            let n = play(&e, &me, "A", source, now);
            assert!(links_of(&n).is_empty(), "nothing of it in the event");
            assert_eq!(e.profile(hex.clone()).music_cover_missing, Some(why));
            assert_eq!(e.song_of_status(n.id.clone(), String::new()).cover_missing, Some(why), "from a row too");
            e.music_step(now + 200 + SETTLE);
            idle(&e);
            assert_ne!(e.newest_status(&hex, "music").unwrap().id, n.id);
            assert_eq!(e.profile(hex.clone()).music_cover_missing, Some(why), "the song went on");
            // a status of the same account from another device
            let ev = EventBuilder::new(Kind::from(KIND_STATUS), "A - Band").tag(Tag::identifier(MUSIC)).custom_created_at(Timestamp::from(now + 900)).finalize(&me).unwrap();
            e.store.ingest_own_event(&ev.as_json()).unwrap();
            assert_eq!(e.profile(hex).music_cover_missing, None);
        }
    }

    #[test]
    fn what_changed_during_the_look_up_is_not_sent() {
        let now = now_secs();
        type Change = fn(&Engine, u64);
        let changes: [(&str, Change); 5] = [
            ("song", |e, now| e.music_playing_at(song("B"), None, Some(200), now)),
            ("stop", |e, now| e.music_playing_at(None, None, None, now)),
            ("off", |e, now| e.set_music_status_at(false, now)),
            ("account", |e, _| e.set_mute_session(Some(Signer::Local(Keys::generate())))),
            ("away", |e, now| e.music_away_at(now)),
        ];
        for (name, change) in changes {
            let (e, me, asked, go) = linked(&format!("music-look-{name}"), now, false, Some(apple()));
            e.music_playing_at(song("A"), store("7"), Some(200), now);
            e.music_step(now + SETTLE);
            until("asked", || count(&asked) == 1);
            e.music_step(now + SETTLE + 1);
            change(&e, now + SETTLE + 1);
            go.send(()).unwrap();
            idle(&e);
            std::thread::sleep(Duration::from_millis(50));
            assert!(statuses(&e, &me).is_empty(), "{name}");
            let st = e.music.state.lock().unwrap();
            assert_eq!((st.flow.last_sent, st.turn > 0), (None, !matches!(name, "song" | "stop")), "{name}: the signer was not asked");
            assert_eq!(count(&asked), 1, "{name}");
        }
    }

    #[test]
    fn another_recording_of_the_same_name_gets_its_own_links() {
        let now = now_secs();
        let (e, me, asked, go) = linked("music-recording", now, false, Some(apple()));
        e.music_playing_at(song("A"), store("7"), Some(200), now);
        e.music_step(now + SETTLE);
        until("asked", || count(&asked) == 1);
        e.music_playing_at(song("A"), store("8"), Some(200), now + SETTLE + 1);
        go.send(()).unwrap();
        until("asked about the other", || count(&asked) == 2);
        assert!(statuses(&e, &me).is_empty());
        go.send(()).unwrap();
        until("sent once", || statuses(&e, &me).len() == 1);
    }

    #[test]
    fn strange_links_of_others_are_left_out() {
        let (e, _) = engine("music-strange");
        let read = |tags: &[&[&str]]| {
            let k = Keys::generate();
            let tags = tags.iter().map(|t| Tag::parse(t.iter().copied()).unwrap()).chain([Tag::identifier(MUSIC)]);
            let ev = EventBuilder::new(Kind::from(KIND_STATUS), "A").tags(tags).finalize(&k).unwrap();
            e.store.ingest_own_event(&ev.as_json()).unwrap();
            let p = e.profile(k.public_key().to_hex());
            assert_eq!(p.music.as_deref(), Some("A"));
            (p.music_page, p.music_cover)
        };
        assert_eq!(read(&[]), (None, None));
        assert_eq!(read(&[&["r"], &["image", ""]]), (None, None));
        assert_eq!(read(&[&["r", "javascript:alert(1)"], &["image", "http://example.com/a.jpg"]]), (None, None));
        assert_eq!(read(&[&["r", "spotify:track:1"], &["image", "https://192.168.1.2/a.jpg"]]), (None, None));
        let good = (Some("https://open.spotify.com/track/1".to_string()), Some("https://example.com/a.jpg".to_string()));
        assert_eq!(read(&[&["r", "spotify:track:1"], &["r", "https://open.spotify.com/track/1"], &["image", "https://example.com/a.jpg"]]), good);
    }

    #[test]
    fn an_open_song_is_told_when_a_mute_covers_it() {
        let (e, _) = engine("music-muted");
        let pk = Keys::generate().public_key().to_hex();
        let muted = || e.is_song_muted(pk.clone(), "Blue Sky - Band".into());
        assert!(!muted(), "there is no status any more: that alone is not a mute");
        e.set_muted_word_local("SKY".into(), true).unwrap();
        assert!(muted());
        e.set_muted_word_local("SKY".into(), false).unwrap();
        e.set_muted_local(pk.clone(), true).unwrap();
        assert!(muted());
        e.set_muted_local(pk.clone(), false).unwrap();
        assert!(!muted());
    }
}
