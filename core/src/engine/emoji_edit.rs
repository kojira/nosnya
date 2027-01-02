//! Our custom emoji (NIP-51 kind 10030) and emoji sets (kind 30030): what the
//! editing screens show, and saving. A save puts only our own changes onto the
//! newest version the write relays have, and nothing is written when that could
//! not be read for certain.
use super::badge_edit::{newer, sign_list};
use super::badges::*;
use super::*;
use crate::store::FeedNote;
use std::collections::HashSet;
use std::sync::atomic::Ordering;

type Tags = Vec<Vec<String>>;
/// whether a tag is the one meant
type Is<'a> = &'a dyn Fn(&[String]) -> bool;

const KIND_EMOJIS: u32 = 10030;
const KIND_EMOJI_SET: u32 = 30030;
/// pictures shown for a set in a list
const PREVIEW: usize = 6;
/// our own sets, and stored sets looked through for an emoji
const SETS_MAX: u32 = 500;
/// what relays take in one event, as in `sign_list`
const BYTES_MAX: usize = 127_000;
const CODE_MAX: usize = 64;

const NOT_READ: &str = "今の絵文字の一覧をリレーで確かめられませんでした。変更は保存していません。もう一度試してください";
const CHANGED: &str = "保存している間に、別の端末で絵文字が変わりました。もう一度保存してください";
const TOO_BIG: &str = "絵文字が多すぎて保存できません。別のセットに分けてください";
const SAVING: &str = "前の保存がまだ終わっていません";
const SWITCHED: &str = "アカウントが切り替わったため、保存していません";
const NOT_MINE: &str = "自分が作ったセットではありません";
const GONE: &str = "このセットは見つからないか、もう消されています";

#[derive(uniffi::Record, Clone, PartialEq, Debug)]
pub struct EmojiSetInfo {
    /// `30030:<author>:<d>` as the list has it
    pub address: String,
    pub title: String,
    pub pubkey: String,
    pub author: String,
    pub mine: bool,
    /// on our own list
    pub used: bool,
    /// false: not found yet
    pub found: bool,
    pub deleted: bool,
    pub count: u32,
    /// the first few
    pub preview: Vec<CustomEmoji>,
}

#[derive(uniffi::Record, Clone, PartialEq, Debug)]
pub struct EmojiList {
    /// whose it is: give this back when saving
    pub pubkey: String,
    pub can_edit: bool,
    /// put on the list one by one
    pub emojis: Vec<CustomEmoji>,
    /// sets on the list, in its order
    pub sets: Vec<EmojiSetInfo>,
    /// sets we made that are not on the list
    pub unused: Vec<EmojiSetInfo>,
}

#[derive(uniffi::Record, Clone, PartialEq, Debug)]
pub struct EmojiSet {
    pub info: EmojiSetInfo,
    pub emojis: Vec<CustomEmoji>,
}

/// About an emoji shown large.
#[derive(uniffi::Record, Clone, PartialEq, Debug)]
pub struct EmojiDetails {
    /// already among ours
    pub have: bool,
    pub can_add: bool,
    /// address of a set it is in, when one is known
    pub set: Option<String>,
}

/// One change. Others made meanwhile on another device are kept.
#[derive(uniffi::Enum, Clone, Debug)]
pub enum EmojiChange {
    /// at the end
    Add { shortcode: String, url: String },
    Remove { shortcode: String, url: String },
    /// to just before another one, or to the end
    Move { shortcode: String, url: String, before: Option<EmojiKey> },
    AddSet { address: String },
    RemoveSet { address: String },
    MoveSet { address: String, before: Option<String> },
}

#[derive(uniffi::Record, Clone, PartialEq, Debug)]
pub struct EmojiKey {
    pub shortcode: String,
    pub url: String,
}

fn set_address(a: &str) -> Option<(String, String)> {
    let mut parts = a.splitn(3, ':');
    let (kind, author, d) = (parts.next()?, parts.next()?, parts.next()?);
    (kind == "30030" && is_hex64(author)).then(|| (author.to_lowercase(), d.to_string()))
}

fn emoji_of(t: &[String]) -> Option<(&str, &str)> {
    match t {
        [name, code, url, ..] if name == "emoji" && !code.is_empty() && url.starts_with("http") => Some((code, url)),
        _ => None,
    }
}

/// The emoji of a list or set, each once.
fn emojis(tags: &[Vec<String>], set: &str) -> Vec<CustomEmoji> {
    let mut seen = HashSet::new();
    tags.iter().filter_map(|t| emoji_of(t)).filter(|e| seen.insert(*e)).map(|(code, url)| CustomEmoji { shortcode: code.into(), url: url.into(), set: set.into() }).collect()
}

fn title_of(n: &FeedNote) -> String {
    let title = ["title", "name"].iter().filter_map(|k| n.tags.iter().find_map(|t| named(t, k))).map(|t| one_line(t, NAME_MAX)).find(|t| !t.is_empty());
    title.unwrap_or_else(|| one_line(d_of(n), NAME_MAX))
}

/// Takes the tags `is` holds for to just before the first one of the same name
/// `before` holds for (None: to the end). Only places held by tags of that name
/// change hands: every other tag stays where it is.
fn reorder(tags: &mut Tags, name: &str, is: Is, before: Option<Is>) {
    let slots: Vec<usize> = (0..tags.len()).filter(|i| tags[*i].first().is_some_and(|n| n == name)).collect();
    let (moved, mut rest): (Tags, Tags) = slots.iter().map(|i| tags[*i].clone()).partition(|t| is(t));
    let at = match before {
        None => rest.len(),
        Some(b) => match rest.iter().position(|t| b(t)) {
            Some(at) => at,
            // taken off on another device: leave the order alone
            None => return,
        },
    };
    rest.splice(at..at, moved);
    for (i, t) in slots.into_iter().zip(rest) {
        tags[i] = t;
    }
}

/// The name of a new emoji (NIP-30: ASCII letters, digits and underscores).
fn checked_code(code: &str) -> Result<&str, NosnyaError> {
    if code.is_empty() || code.len() > CODE_MAX || !code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(NosnyaError::Msg("名前に使えるのは半角の英数字と _ だけです（64 文字まで）".into()));
    }
    Ok(code)
}

fn taken(code: &str) -> NosnyaError {
    NosnyaError::Msg(format!("この名前の絵文字はもうあります（:{code}:）"))
}

/// `others`: emoji that come with the sets on the list.
fn apply(mut tags: Tags, changes: &[EmojiChange], others: &[CustomEmoji]) -> Result<Tags, NosnyaError> {
    let is = |t: &[String], code: &str, url: &str| emoji_of(t) == Some((code, url));
    let same_set = |t: &[String], a: &str| named(t, "a").is_some_and(|x| x == a || set_address(x).is_some_and(|x| Some(x) == set_address(a)));
    for c in changes {
        match c {
            EmojiChange::Add { shortcode, url } => {
                if tags.iter().any(|t| is(t, shortcode, url)) {
                    continue;
                }
                // names already in use elsewhere may have other characters
                if shortcode.is_empty() || shortcode.contains(':') || shortcode.chars().any(|c| c.is_whitespace() || c.is_control()) || picture_url(url).as_deref() != Some(url) {
                    return Err(NosnyaError::Msg("この絵文字は追加できません".into()));
                }
                let used = tags.iter().any(|t| named(t, "emoji") == Some(shortcode)) || others.iter().any(|e| e.shortcode == *shortcode && e.url != *url);
                if used {
                    return Err(taken(shortcode));
                }
                tags.push(vec!["emoji".into(), shortcode.clone(), url.clone()]);
            }
            EmojiChange::Remove { shortcode, url } => tags.retain(|t| !is(t, shortcode, url)),
            EmojiChange::Move { shortcode, url, before } => match before {
                Some(b) => reorder(&mut tags, "emoji", &|t| is(t, shortcode, url), Some(&|t| is(t, &b.shortcode, &b.url))),
                None => reorder(&mut tags, "emoji", &|t| is(t, shortcode, url), None),
            },
            EmojiChange::AddSet { address } => {
                let (author, d) = set_address(address).ok_or_else(|| NosnyaError::Msg(GONE.into()))?;
                if !tags.iter().any(|t| same_set(t, address)) {
                    tags.push(vec!["a".into(), format!("{KIND_EMOJI_SET}:{author}:{d}")]);
                }
            }
            EmojiChange::RemoveSet { address } => tags.retain(|t| !same_set(t, address)),
            EmojiChange::MoveSet { address, before } => match before {
                Some(b) => reorder(&mut tags, "a", &|t| same_set(t, address), Some(&|t| same_set(t, b))),
                None => reorder(&mut tags, "a", &|t| same_set(t, address), None),
            },
        }
    }
    Ok(tags)
}

/// The moves that turn `old` into `new` (the same items in another order), as few
/// as possible: items that are in order already stay. Each goes before the next
/// one of `new`, from the end on, so that one is always in its place by then.
fn moves<T: PartialEq + Clone>(old: &[T], new: &[T]) -> Vec<(T, Option<T>)> {
    let at: Vec<Option<usize>> = new.iter().map(|n| old.iter().position(|o| o == n)).collect();
    // the longest run of items in order already, ending at each one
    let mut run: Vec<(usize, Option<usize>)> = vec![];
    for i in 0..at.len() {
        let before = (0..i).filter(|j| at[*j] < at[i]).max_by_key(|j| run[*j].0);
        run.push((before.map_or(1, |j| run[j].0 + 1), before));
    }
    let mut stay = HashSet::new();
    let mut next = (0..run.len()).max_by_key(|i| run[*i].0);
    while let Some(i) = next {
        stay.insert(i);
        next = run[i].1;
    }
    (0..new.len()).rev().filter(|i| !stay.contains(i)).map(|i| (new[i].clone(), new.get(i + 1).cloned())).collect()
}

/// What was done to a list on a screen, as changes: `old` as it was read, `new` as
/// it should be.
#[uniffi::export]
pub fn emoji_changes(old: Vec<CustomEmoji>, new: Vec<CustomEmoji>) -> Vec<EmojiChange> {
    let key = |l: &[CustomEmoji]| l.iter().map(|e| (e.shortcode.clone(), e.url.clone())).collect::<Vec<_>>();
    let (old, new) = (key(&old), key(&new));
    let (had, has): (HashSet<_>, HashSet<_>) = (old.iter().collect(), new.iter().collect());
    let (gone, added) = (old.iter().filter(|e| !has.contains(e)), new.iter().filter(|e| !had.contains(e)));
    let now: Vec<_> = old.iter().filter(|e| has.contains(e)).chain(added.clone()).cloned().collect();
    gone.map(|(shortcode, url)| EmojiChange::Remove { shortcode: shortcode.clone(), url: url.clone() })
        .chain(added.map(|(shortcode, url)| EmojiChange::Add { shortcode: shortcode.clone(), url: url.clone() }))
        .chain(moves(&now, &new).into_iter().map(|((shortcode, url), b)| EmojiChange::Move { shortcode, url, before: b.map(|(shortcode, url)| EmojiKey { shortcode, url }) }))
        .collect()
}

/// The same for the addresses of the sets on our list.
#[uniffi::export]
pub fn emoji_set_changes(old: Vec<String>, new: Vec<String>) -> Vec<EmojiChange> {
    let now: Vec<String> = old.iter().filter(|a| new.contains(a)).chain(new.iter().filter(|a| !old.contains(a))).cloned().collect();
    old.iter()
        .filter(|a| !new.contains(a))
        .map(|a| EmojiChange::RemoveSet { address: a.clone() })
        .chain(new.iter().filter(|a| !old.contains(a)).map(|a| EmojiChange::AddSet { address: a.clone() }))
        .chain(moves(&now, &new).into_iter().map(|(address, before)| EmojiChange::MoveSet { address, before }))
        .collect()
}

fn with_title(mut tags: Tags, title: &str) -> Tags {
    let has = |tags: &Tags, k: &str| tags.iter().any(|t| t.first().is_some_and(|n| n == k));
    for t in tags.iter_mut().filter(|t| t.len() > 1 && (t[0] == "title" || t[0] == "name")) {
        t[1] = title.to_string();
    }
    if !has(&tags, "title") {
        let at = tags.iter().position(|t| t.first().is_some_and(|n| n == "d")).map_or(0, |i| i + 1);
        tags.insert(at, vec!["title".into(), title.into()]);
    }
    tags
}

impl Engine {
    fn stored_emoji_list(&self, me: &str) -> Option<FeedNote> {
        self.store.feed(&serde_json::json!({"kinds": [KIND_EMOJIS], "authors": [me]}), 1, None).ok()?.pop()
    }

    fn set_deleted(&self, set: &FeedNote) -> bool {
        let f = serde_json::json!({"kinds": [5], "authors": [set.pubkey], "#a": [format!("{KIND_EMOJI_SET}:{}:{}", set.pubkey, d_of(set))]});
        self.is_deleted(&set.id, &set.pubkey) || self.store.feed(&f, 1, None).is_ok_and(|v| v.iter().any(|n| n.created_at >= set.created_at))
    }

    /// The title and emoji of a stored set; empty once its author deleted it.
    pub(super) fn emoji_set_content(&self, author: &str, d: &str) -> Option<(String, Tags)> {
        let set = addressed(&self.store, KIND_EMOJI_SET, author, d)?;
        let tags = if self.set_deleted(&set) { vec![] } else { set.tags.clone() };
        Some((title_of(&set), tags))
    }

    fn set_info(&self, address: &str, author: &str, d: &str, me: &str, used: bool) -> EmojiSetInfo {
        let set = addressed(&self.store, KIND_EMOJI_SET, author, d);
        let deleted = set.as_ref().is_some_and(|s| self.set_deleted(s));
        let title = set.as_ref().map_or_else(|| one_line(d, NAME_MAX), title_of);
        let all = set.as_ref().filter(|_| !deleted).map(|s| emojis(&s.tags, &title)).unwrap_or_default();
        EmojiSetInfo {
            address: address.into(),
            pubkey: author.into(),
            author: self.name_of(author),
            mine: author == me,
            used,
            found: set.is_some(),
            deleted,
            count: all.len() as u32,
            preview: all.into_iter().take(PREVIEW).collect(),
            title,
        }
    }

    /// The signer, as long as it is still that of `pubkey`.
    fn emoji_signer(&self, pubkey: &str) -> Result<Signer, NosnyaError> {
        let signer = self.keys.lock().unwrap().clone().ok_or_else(|| NosnyaError::Msg("鍵を設定してください".into()))?;
        if matches!(signer, Signer::ReadOnly(_)) {
            return Err(NosnyaError::Msg("閲覧専用のため変更できません".into()));
        }
        if signer.pubkey().to_hex() != pubkey {
            return Err(NosnyaError::Msg(SWITCHED.into()));
        }
        Ok(signer)
    }

    /// The newest version of our list (`d` None) or set, and whether it was
    /// deleted; an error unless the write relays could be read for certain.
    fn newest_emojis(&self, me: &str, d: Option<&str>) -> Result<Option<FeedNote>, NosnyaError> {
        let filter = match d {
            None => serde_json::json!({"kinds": [KIND_EMOJIS], "authors": [me], "limit": 1}).to_string(),
            Some(d) => format!(
                "{},{}",
                serde_json::json!({"kinds": [KIND_EMOJI_SET], "authors": [me], "#d": [d], "limit": 1}),
                serde_json::json!({"kinds": [5], "authors": [me], "#a": [format!("{KIND_EMOJI_SET}:{me}:{d}")], "limit": 1})
            ),
        };
        let read = self.read_own(me, &filter, 8).ok_or_else(|| NosnyaError::Msg(NOT_READ.into()))?;
        // the stored one counts too: a save of a moment ago may not be on the relays yet
        let stored = match d {
            None => self.stored_emoji_list(me),
            Some(d) => addressed(&self.store, KIND_EMOJI_SET, me, d),
        };
        let (deletions, read): (Vec<_>, Vec<_>) = read.into_iter().partition(|n| n.kind == 5);
        let wanted = |n: &FeedNote| match d {
            None => n.kind == KIND_EMOJIS,
            Some(d) => n.kind == KIND_EMOJI_SET && d_of(n) == d,
        };
        let newest = read.into_iter().filter(wanted).fold(stored, |a, n| newer(a, Some(n)));
        if let (Some(d), Some(n)) = (d, &newest) {
            let a = format!("{KIND_EMOJI_SET}:{me}:{d}");
            let names_it = |x: &FeedNote| x.created_at >= n.created_at && x.tags.iter().any(|t| named(t, "a") == Some(&a));
            if self.set_deleted(n) || deletions.iter().any(names_it) {
                return Ok(None);
            }
        }
        Ok(newest)
    }

    /// Signs and sends the next version made by `next` from the newest tags.
    /// `sign` may wait for minutes (a remote signer: `slow`).
    fn save_emojis(
        &self,
        me: &str,
        d: Option<&str>,
        must_exist: bool,
        next: impl Fn(Tags) -> Result<Tags, NosnyaError>,
        sign: impl Fn(EventBuilder) -> Result<Event, NosnyaError>,
        slow: bool,
    ) -> Result<(), NosnyaError> {
        let err = |m: &str| NosnyaError::Msg(m.into());
        let _one = self.emoji_saving.try_lock().map_err(|_| err(SAVING))?;
        let old = self.newest_emojis(me, d)?;
        if must_exist && old.is_none() {
            return Err(err(GONE));
        }
        let (before, content, prev) = old.as_ref().map(|n| (n.tags.clone(), n.content.clone(), n.created_at)).unwrap_or_default();
        let tags = next(before.clone())?;
        if old.is_some() && tags == before {
            // changed so on another device: have that version here too
            self.keep_emojis(old.as_ref());
            return Ok(());
        }
        // before anyone is asked to sign it
        if serde_json::to_string(&tags).map_or(0, |t| t.len()) + content.len() + 400 > BYTES_MAX {
            return Err(err(TOO_BIG));
        }
        let kind = if d.is_some() { KIND_EMOJI_SET } else { KIND_EMOJIS };
        let (ev, json) = sign_list(me, kind, &tags, &content, prev, &sign, TOO_BIG)?;
        if slow && self.newest_emojis(me, d)?.map(|n| n.id) != old.map(|n| n.id) {
            return Err(err(CHANGED));
        }
        self.send_emojis(me, &ev, &json)
    }

    /// Asks for a version that only the relays have.
    fn keep_emojis(&self, n: Option<&FeedNote>) {
        if let Some(n) = n.filter(|n| !self.store.has_note(&n.id)) {
            self.pool.request_once("emoji", &[serde_json::json!({"ids": [n.id]}).to_string()]);
        }
    }

    fn send_emojis(&self, me: &str, ev: &Event, json: &str) -> Result<(), NosnyaError> {
        if self.my_pubkey().as_deref() != Some(me) {
            return Err(NosnyaError::Msg(SWITCHED.into()));
        }
        self.store.ingest_own_event(json)?;
        self.pool.publish_signed(ev, json);
        self.meta_gen.fetch_add(1, Ordering::AcqRel);
        self.dirty.store(true, Ordering::Release);
        Ok(())
    }

    /// Emoji that came with the sets on our list.
    fn emojis_of_sets(&self) -> Vec<CustomEmoji> {
        self.my_emojis().into_iter().filter(|e| !e.set.is_empty()).collect()
    }

    fn own_set_d(address: &str, me: &str) -> Result<String, NosnyaError> {
        set_address(address).filter(|(author, _)| author == me).map(|(_, d)| d).ok_or_else(|| NosnyaError::Msg(NOT_MINE.into()))
    }

    fn delete_set(&self, me: &str, d: &str, sign: impl Fn(EventBuilder) -> Result<Event, NosnyaError>) -> Result<(), NosnyaError> {
        let _one = self.emoji_saving.try_lock().map_err(|_| NosnyaError::Msg(SAVING.into()))?;
        let Some(set) = self.newest_emojis(me, Some(d))? else { return Ok(()) };
        let tags: Tags = vec![vec!["e".into(), set.id.clone()], vec!["a".into(), format!("{KIND_EMOJI_SET}:{me}:{d}")], vec!["k".into(), KIND_EMOJI_SET.to_string()]];
        let (ev, json) = sign_list(me, 5, &tags, "", set.created_at, &sign, TOO_BIG)?;
        self.send_emojis(me, &ev, &json)?;
        self.del_gen.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }

    /// Asks our relays, and the authors' own, for sets and their deletions.
    fn ask_sets(&self, sets: &[(String, String, Vec<String>)]) {
        let mut f: Vec<String> = vec![];
        let mut urls: Vec<String> = vec![];
        let ours = self.pool.urls();
        for (author, d, hints) in sets {
            f.push(hidden::address_filter(KIND_EMOJI_SET, author, d).to_string());
            f.push(serde_json::json!({"kinds": [5], "authors": [author], "#a": [format!("{KIND_EMOJI_SET}:{author}:{d}")]}).to_string());
            if addressed(&self.store, KIND_EMOJI_SET, author, d).is_none() {
                let write = self.store.relay_list(author).unwrap_or_default().into_iter().filter(|(_, _, w)| *w).map(|(u, _, _)| u).take(2);
                for u in hints.iter().take(2).cloned().chain(write).filter_map(|u| stranger_relay(&u)) {
                    if !ours.contains(&u) && !urls.contains(&u) && urls.len() < OTHER_RELAYS {
                        urls.push(u);
                    }
                }
            }
        }
        if f.is_empty() {
            return;
        }
        self.rt.block_on(async {
            // some relays refuse requests with many filters
            let inside = async {
                for part in f.chunks(10) {
                    self.pool.query(part, POOL_TIMEOUT).await;
                }
            };
            let outside = async {
                if !urls.is_empty() {
                    ask_all(urls, &f, &self.store).await;
                }
            };
            tokio::join!(inside, outside);
            settle().await;
        });
    }
}

#[uniffi::export]
impl Engine {
    /// Asks the relays for our emoji, the sets on our list and those we made.
    /// Waits for them: call off the main thread.
    pub fn refresh_emoji_list(&self) {
        let Some(me) = self.my_pubkey() else { return };
        let f = [
            serde_json::json!({"kinds": [KIND_EMOJIS, 10002], "authors": [me]}).to_string(),
            serde_json::json!({"kinds": [KIND_EMOJI_SET], "authors": [me], "limit": SETS_MAX}).to_string(),
            serde_json::json!({"kinds": [5], "authors": [me], "#k": [KIND_EMOJI_SET.to_string()], "limit": SETS_MAX}).to_string(),
        ];
        let ours = self.pool.urls();
        let outside: Vec<String> = self.pool.write_relays(&me).into_iter().filter(|u| !ours.contains(u)).filter_map(|u| stranger_relay(&u)).take(OTHER_RELAYS).collect();
        self.rt.block_on(async {
            tokio::join!(self.pool.query(&f, POOL_TIMEOUT), ask_all(outside, &f, &self.store));
        });
        let sets: Vec<_> = self
            .stored_emoji_list(&me)
            .iter()
            .flat_map(|l| &l.tags)
            .filter_map(|t| named(t, "a").and_then(set_address).map(|(author, d)| (author, d, t.get(2).cloned().into_iter().collect())))
            .collect();
        self.ask_sets(&sets);
    }

    /// Our emoji for the editing screen, as known here.
    pub fn emoji_list(&self) -> Option<EmojiList> {
        let me = self.my_pubkey()?;
        let can_edit = self.keys.lock().unwrap().as_ref().is_some_and(|k| !matches!(k, Signer::ReadOnly(_)));
        let tags = self.stored_emoji_list(&me).map(|l| l.tags).unwrap_or_default();
        let mut seen = HashSet::new();
        let mut sets = vec![];
        for a in tags.iter().filter_map(|t| named(t, "a")) {
            if let Some((author, d)) = set_address(a).filter(|s| seen.insert(s.clone())) {
                sets.push(self.set_info(a, &author, &d, &me, true));
            }
        }
        let mut own = self.store.feed(&serde_json::json!({"kinds": [KIND_EMOJI_SET], "authors": [me]}), SETS_MAX, None).unwrap_or_default();
        own.reverse();
        let unused = own
            .iter()
            .map(|n| d_of(n).to_string())
            .filter(|d| seen.insert((me.clone(), d.clone())))
            .map(|d| self.set_info(&format!("{KIND_EMOJI_SET}:{me}:{d}"), &me, &d, &me, false))
            .filter(|s| !s.deleted)
            .collect();
        Some(EmojiList { emojis: emojis(&tags, ""), sets, unused, can_edit, pubkey: me })
    }

    /// Asks the relays for a set (`relays`: hints). Waits for them, like
    /// `refresh_emoji_list`.
    pub fn refresh_emoji_set(&self, address: String, relays: Vec<String>) {
        if let Some((author, d)) = set_address(&address) {
            self.ask_sets(&[(author, d, relays)]);
        }
    }

    /// A set as known here.
    pub fn emoji_set(&self, address: String) -> Option<EmojiSet> {
        let (author, d) = set_address(&address)?;
        let me = self.my_pubkey().unwrap_or_default();
        let list = self.stored_emoji_list(&me);
        let used = list.iter().flat_map(|l| &l.tags).filter_map(|t| named(t, "a")).filter_map(set_address).any(|s| s == (author.clone(), d.clone()));
        let info = self.set_info(&address, &author, &d, &me, used);
        let (title, tags) = self.emoji_set_content(&author, &d)?;
        Some(EmojiSet { info, emojis: emojis(&tags, &title) })
    }

    /// About an emoji of the post `note`, of a reaction to it, or of a status.
    pub fn emoji_details(&self, shortcode: String, url: String, note: Option<String>) -> EmojiDetails {
        let signs = self.keys.lock().unwrap().as_ref().is_some_and(|k| !matches!(k, Signer::ReadOnly(_)));
        let have = self.my_emojis().iter().any(|e| e.shortcode == shortcode && e.url == url);
        // the tag may name the set (NIP-30)
        let named_set = |n: &FeedNote| n.tags.iter().filter(|t| emoji_of(t) == Some((&shortcode, &url))).filter_map(|t| t.get(3)).find(|a| set_address(a).is_some()).cloned();
        let of_note = note.and_then(|id| {
            let reactions = || self.store.feed(&serde_json::json!({"kinds": [7], "#e": [id]}), SETS_MAX, None).unwrap_or_default();
            self.store.note(&id).and_then(|n| named_set(&n)).or_else(|| reactions().iter().find_map(named_set))
        });
        let set = of_note.or_else(|| {
            let sets = self.store.feed(&serde_json::json!({"kinds": [KIND_EMOJI_SET]}), SETS_MAX, None).unwrap_or_default();
            let has = |n: &&FeedNote| n.tags.iter().any(|t| emoji_of(t) == Some((&shortcode, &url)));
            // an older version may be stored beside the newest one
            let current = |n: &&FeedNote| addressed(&self.store, KIND_EMOJI_SET, &n.pubkey, d_of(n)).is_some_and(|c| c.id == n.id) && !self.set_deleted(n);
            sets.iter().rev().filter(has).find(current).map(|n| format!("{KIND_EMOJI_SET}:{}:{}", n.pubkey, d_of(n)))
        });
        EmojiDetails { have, can_add: signs && !have, set }
    }

    /// Why a new emoji cannot have this name; None when it can. `set`: the set it
    /// is for, None for our own list.
    pub fn emoji_name_problem(&self, name: String, set: Option<String>) -> Option<String> {
        if let Err(e) = checked_code(&name) {
            return Some(e.to_string());
        }
        let all = match set {
            Some(a) => self.emoji_set(a).map(|s| s.emojis).unwrap_or_default(),
            None => self.my_emojis(),
        };
        all.iter().any(|e| e.shortcode == name).then(|| taken(&name).to_string())
    }

    /// Changes our emoji list. `pubkey`: the account the screen was opened for.
    /// Waits for the relays and a remote signer: call off the main thread. After
    /// an error nothing was published, and the same call can be made again.
    pub fn edit_emoji_list(&self, pubkey: String, changes: Vec<EmojiChange>) -> Result<(), NosnyaError> {
        let signer = self.emoji_signer(&pubkey)?;
        let others = self.emojis_of_sets();
        self.save_emojis(&pubkey, None, false, |t| apply(t, &changes, &others), |b| self.sign_now(b, &signer), matches!(signer, Signer::Remote(_)))
    }

    /// Changes a set of ours, or makes one (`address` None, which needs a title).
    /// Returns its address. Otherwise like `edit_emoji_list`.
    pub fn save_emoji_set(&self, pubkey: String, address: Option<String>, title: Option<String>, changes: Vec<EmojiChange>) -> Result<String, NosnyaError> {
        let signer = self.emoji_signer(&pubkey)?;
        let title = title.map(|t| one_line(&t, NAME_MAX));
        if title.as_ref().map_or(address.is_none(), |t| t.is_empty()) {
            return Err(NosnyaError::Msg("セットの名前を入れてください".into()));
        }
        if changes.iter().any(|c| matches!(c, EmojiChange::AddSet { .. } | EmojiChange::RemoveSet { .. } | EmojiChange::MoveSet { .. })) {
            return Err(NosnyaError::Msg("セットの中にセットは入れられません".into()));
        }
        let d = match &address {
            Some(a) => Self::own_set_d(a, &pubkey)?,
            // random: never one that is already used, here or on another device
            None => Keys::generate().public_key().to_hex()[..20].to_string(),
        };
        let next = |mut tags: Tags| {
            if tags.is_empty() {
                tags.push(vec!["d".into(), d.clone()]);
            }
            let tags = apply(tags, &changes, &[])?;
            Ok(match &title {
                Some(t) => with_title(tags, t),
                None => tags,
            })
        };
        self.save_emojis(&pubkey, Some(&d), address.is_some(), next, |b| self.sign_now(b, &signer), matches!(signer, Signer::Remote(_)))?;
        Ok(format!("{KIND_EMOJI_SET}:{pubkey}:{d}"))
    }

    /// Deletes a set of ours for everyone who uses it. Our own list keeps its
    /// reference (`EmojiChange::RemoveSet` takes it off).
    pub fn delete_emoji_set(&self, pubkey: String, address: String) -> Result<(), NosnyaError> {
        let signer = self.emoji_signer(&pubkey)?;
        let d = Self::own_set_d(&address, &pubkey)?;
        self.delete_set(&pubkey, &d, |b| self.sign_now(b, &signer))
    }

    /// Uploads a picture for a new emoji, never with metadata, and returns its URL.
    pub fn upload_emoji(&self, pubkey: String, data: Vec<u8>, server: String) -> Result<String, NosnyaError> {
        self.emoji_signer(&pubkey)?;
        let picture = crate::emoji_image::clean(&data).map_err(NosnyaError::Msg)?;
        if picture.redraw {
            return Err(NosnyaError::Msg("画像が大きすぎます".into()));
        }
        Ok(self.upload_media(picture.data, picture.mime, server)?.url)
    }
}

#[cfg(test)]
mod tests {
    use super::super::badge_edit::tests::{world, World};
    use super::super::badges::tests::*;
    use super::super::profile_refresh::tests::until;
    use super::*;

    fn url(n: &str) -> String {
        format!("https://e.example/{n}.webp")
    }

    fn em(n: &str) -> Vec<String> {
        t(&["emoji", n, &url(n)])
    }

    fn add(n: &str) -> EmojiChange {
        EmojiChange::Add { shortcode: n.into(), url: url(n) }
    }

    fn remove(n: &str) -> EmojiChange {
        EmojiChange::Remove { shortcode: n.into(), url: url(n) }
    }

    fn mv(n: &str, before: Option<&str>) -> EmojiChange {
        EmojiChange::Move { shortcode: n.into(), url: url(n), before: before.map(|b| EmojiKey { shortcode: b.into(), url: url(b) }) }
    }

    #[test]
    fn what_was_done_on_a_screen_becomes_changes() {
        let list = |names: &str| names.chars().map(|c| CustomEmoji { shortcode: c.into(), url: url(&c.to_string()), set: String::new() }).collect::<Vec<_>>();
        for (old, new, count) in [("abcde", "abcde", 0), ("abcde", "eabcd", 1), ("abcde", "bcdea", 1), ("abcde", "edcba", 4), ("abcde", "dbe", 3), ("abc", "cxa", 3), ("", "ab", 2), ("ab", "", 2)] {
            let changes = emoji_changes(list(old), list(new));
            assert_eq!(changes.len(), count, "{old} {new}: {changes:?}");
            let tags = apply(list(old).iter().map(|e| em(&e.shortcode)).collect(), &changes, &[]).unwrap();
            assert_eq!(emojis(&tags, ""), list(new), "{old} {new}");

            let sets = |names: &str| names.chars().map(|c| format!("30030:{}:{c}", "a".repeat(64))).collect::<Vec<_>>();
            let tags = apply(sets(old).iter().map(|a| t(&["a", a])).collect(), &emoji_set_changes(sets(old), sets(new)), &[]).unwrap();
            assert_eq!(tags.iter().map(|t| t[1].clone()).collect::<Vec<_>>(), sets(new), "{old} {new}");
        }
    }

    fn edit(w: &World, changes: &[EmojiChange]) -> Result<(), NosnyaError> {
        w.e.edit_emoji_list(hex_of(&w.me), changes.to_vec())
    }

    fn set(w: &World, a: &str, changes: &[EmojiChange]) -> Result<String, NosnyaError> {
        w.e.save_emoji_set(hex_of(&w.me), Some(a.into()), None, changes.to_vec())
    }

    fn message<T: std::fmt::Debug>(r: Result<T, NosnyaError>) -> String {
        r.unwrap_err().to_string()
    }

    /// A list like a real one: sets not known here, tags of other apps, and more
    /// in a tag than this app reads.
    fn mixed(other: &Keys) -> Vec<Vec<String>> {
        let mut a = em("a");
        a.push("30030:x:y".into());
        vec![t(&["x", "1", "2"]), a, t(&["a", &format!("30030:{}:one", hex_of(other)), "wss://r.example", "z"]), em("b"), t(&["emoji", "odd"]), t(&["a", "30030:broken"]), em("c"), t(&["a", &format!("30030:{}:two:2", hex_of(other))])]
    }

    #[test]
    fn a_change_leaves_everything_else_as_it_was() {
        let w = world("emoji-keep");
        let other = Keys::generate();
        let old = mixed(&other);
        // what is stored here is older than what the relay has
        put(&w.e, &[&event(&w.me, KIND_EMOJIS, &[em("stale")], 50)]);
        let ahead = Timestamp::now().as_secs() + 500;
        w.list(KIND_EMOJIS, &old, "private", ahead);
        edit(&w, &[add("new")]).unwrap();
        assert!(w.e.my_emojis().iter().any(|e| e.shortcode == "new"), "the palette has it at once");
        edit(&w, &[remove("b")]).unwrap();
        edit(&w, &[mv("new", Some("a"))]).unwrap();
        let one = format!("30030:{}:one", hex_of(&other));
        edit(&w, &[EmojiChange::MoveSet { address: one.clone(), before: None }]).unwrap();
        edit(&w, &[EmojiChange::RemoveSet { address: format!("30030:{}:two:2", hex_of(&other)) }]).unwrap();
        let sent = w.sent();
        assert_eq!(sent.len(), 5);
        assert!(sent.iter().all(|n| n.kind == KIND_EMOJIS && n.content == "private"));
        assert_eq!(sent.iter().map(|n| n.created_at).collect::<Vec<_>>(), (1..=5).map(|i| ahead + i).collect::<Vec<_>>());
        assert_eq!(sent[0].tags, [&old[..], &[em("new")]].concat());
        let less = [&old[..3], &old[4..], &[em("new")]].concat();
        assert_eq!(sent[1].tags, less);
        // x, a, one, odd, broken, c, two, new: only places of the same kind change hands
        let moved = [old[0].clone(), em("new"), old[2].clone(), old[1].clone(), old[5].clone(), old[4].clone(), old[7].clone(), old[6].clone()];
        assert_eq!(sent[2].tags, moved);
        let mut sets = moved.to_vec();
        (sets[2], sets[4], sets[6]) = (old[5].clone(), old[7].clone(), old[2].clone());
        assert_eq!(sent[3].tags, sets);
        sets.remove(4);
        assert_eq!(sent[4].tags, sets);
        // already so, or about something that is gone: nothing is signed
        edit(&w, &[add("new"), remove("b"), mv("a", Some("b")), EmojiChange::AddSet { address: one }]).unwrap();
        assert_eq!(w.sent().len(), 5);
    }

    #[test]
    fn nothing_is_written_without_most_of_the_write_relays() {
        let w = world("emoji-unread");
        put(&w.e, &[&event(&w.me, KIND_EMOJIS, &[em("a")], 100)]);
        let up = w.e.pool.urls()[0].clone();
        let relays = [t(&["r", &up]), t(&["r", "ws://127.0.0.1:1"]), t(&["r", "ws://127.0.0.1:2"])];
        put(&w.e, &[&event(&w.me, 10002, &relays, Timestamp::now().as_secs())]);
        assert_eq!(message(edit(&w, &[add("b")])), NOT_READ);
        assert_eq!(message(w.e.save_emoji_set(hex_of(&w.me), None, Some("Set".into()), vec![])), NOT_READ);
        let a = format!("30030:{}:mine", hex_of(&w.me));
        put(&w.e, &[&event(&w.me, KIND_EMOJI_SET, &[t(&["d", "mine"]), em("a")], 100)]);
        assert_eq!(message(set(&w, &a, &[add("b")])), NOT_READ);
        assert_eq!(message(w.e.delete_emoji_set(hex_of(&w.me), a)), NOT_READ);
        assert!(w.sent().is_empty());
    }

    #[test]
    fn a_signer_may_refuse_take_long_or_change_the_list() {
        let w = world("emoji-signer");
        let me = hex_of(&w.me);
        w.list(KIND_EMOJIS, &[em("a")], "", 100);
        let next = |t: Tags| apply(t, &[add("b")], &[]);
        let save = |sign: &dyn Fn(EventBuilder) -> Result<Event, NosnyaError>| w.e.save_emojis(&me, None, false, next, sign, true);
        assert!(save(&|_| Err(NosnyaError::Msg("no".into()))).is_err());
        // another device saved while the signer waited
        let r = save(&|b| {
            w.list(KIND_EMOJIS, &[em("a"), em("z")], "", 200);
            Ok(b.finalize(&w.me)?)
        });
        assert_eq!(message(r), CHANGED);
        // it dropped a tag
        assert!(save(&|_| Ok(EventBuilder::new(Kind::from(KIND_EMOJIS as u16), "").finalize(&w.me)?)).is_err());
        // the account was switched meanwhile
        let other = Keys::generate();
        let r = save(&|b| {
            *w.e.keys.lock().unwrap() = Some(Signer::Local(other.clone()));
            Ok(b.finalize(&w.me)?)
        });
        assert_eq!(message(r), SWITCHED);
        assert_eq!(message(edit(&w, &[add("b")])), SWITCHED);
        assert_eq!(message(w.e.upload_emoji(me.clone(), vec![], "https://e.example".into())), SWITCHED);
        assert!(w.sent().is_empty());
        *w.e.keys.lock().unwrap() = Some(Signer::ReadOnly(w.me.public_key()));
        assert!(edit(&w, &[add("b")]).is_err());
        assert!(!w.e.emoji_list().unwrap().can_edit);
        *w.e.keys.lock().unwrap() = Some(Signer::Local(w.me.clone()));
        edit(&w, &[add("b")]).unwrap();
        assert_eq!(w.sent()[0].tags, [em("a"), em("z"), em("b")]);
    }

    #[test]
    fn names_are_checked_and_never_used_twice() {
        let w = world("emoji-names");
        let other = Keys::generate();
        let a = format!("30030:{}:s", hex_of(&other));
        put(&w.e, &[&event(&other, KIND_EMOJI_SET, &[t(&["d", "s"]), t(&["name", "Their set"]), em("dog")], 100)]);
        put(&w.e, &[&event(&w.me, KIND_EMOJIS, &[em("cat"), t(&["a", &a])], 100)]);
        let problem = |n: &str| w.e.emoji_name_problem(n.into(), None);
        for bad in ["", "a b", "a-b", "猫", ":a:", &"x".repeat(65)] {
            assert!(problem(bad).is_some(), "{bad}");
        }
        assert_eq!(problem("Cat_2"), None);
        assert!(problem("cat").unwrap().contains(":cat:"));
        assert!(problem("dog").is_some());
        assert_eq!(w.e.emoji_name_problem("cat".into(), Some(a.clone())), None);
        // also when it is only known to the relay, or comes with a set
        w.list(KIND_EMOJIS, &[em("cat"), em("bird"), t(&["a", &a])], "", 200);
        for n in ["bird", "dog"] {
            let other_picture = EmojiChange::Add { shortcode: n.into(), url: url("x") };
            assert_eq!(message(edit(&w, &[other_picture])), taken(n).to_string());
        }
        for (n, u) in [("a:b", url("x")), ("x", "javascript:1".into()), ("", url("x"))] {
            assert!(edit(&w, &[EmojiChange::Add { shortcode: n.into(), url: u }]).is_err());
        }
        assert!(w.sent().is_empty());
        // names of other apps can be taken over as they are
        edit(&w, &[add("blob-cat")]).unwrap();
        let list = w.e.emoji_list().unwrap();
        assert_eq!(list.emojis.iter().map(|e| e.shortcode.as_str()).collect::<Vec<_>>(), ["cat", "bird", "blob-cat"]);
        assert_eq!((list.sets[0].title.as_str(), list.sets[0].mine, list.sets[0].count), ("Their set", false, 1));
    }

    #[test]
    fn a_set_is_made_changed_and_deleted() {
        let w = world("emoji-set");
        let me = hex_of(&w.me);
        assert!(w.e.save_emoji_set(me.clone(), None, Some("  ".into()), vec![]).is_err());
        let a = w.e.save_emoji_set(me.clone(), None, Some("My set".into()), vec![add("a"), add("b")]).unwrap();
        let first = w.sent()[0].clone();
        let d = d_of(&first).to_string();
        assert_eq!((first.kind, a.clone()), (KIND_EMOJI_SET, format!("30030:{me}:{d}")));
        assert_eq!(first.tags, [t(&["d", &d]), t(&["title", "My set"]), em("a"), em("b")]);
        let list = w.e.emoji_list().unwrap();
        assert_eq!((list.sets.len(), list.unused.len()), (0, 1));
        // changed by another app, which calls the title "name"
        let theirs = [t(&["d", &d]), t(&["name", "Other", "x"]), t(&["image", "i"]), em("b"), em("a"), em("z")];
        w.list(KIND_EMOJI_SET, &theirs, "kept", first.created_at + 50);
        w.e.save_emoji_set(me.clone(), Some(a.clone()), Some("New".into()), vec![mv("a", Some("b")), remove("z")]).unwrap();
        let sent = w.sent().pop().unwrap();
        assert_eq!(sent.tags, [t(&["d", &d]), t(&["title", "New"]), t(&["name", "New", "x"]), t(&["image", "i"]), em("a"), em("b")]);
        assert_eq!(sent.content, "kept");
        edit(&w, &[EmojiChange::AddSet { address: a.clone() }]).unwrap();
        assert_eq!(w.e.my_emojis().len(), 2);
        // taking it off the list does not delete it
        edit(&w, &[EmojiChange::RemoveSet { address: a.clone() }]).unwrap();
        assert!(w.e.my_emojis().is_empty());
        assert_eq!(w.e.emoji_set(a.clone()).unwrap().emojis.len(), 2);
        edit(&w, &[EmojiChange::AddSet { address: a.clone() }]).unwrap();
        w.e.delete_emoji_set(me.clone(), a.clone()).unwrap();
        let sent = w.sent().pop().unwrap();
        assert_eq!((sent.kind, sent.tags[1].clone()), (5, t(&["a", &a])));
        until("deleted", || w.e.my_emojis().is_empty());
        let list = w.e.emoji_list().unwrap();
        assert!(list.sets[0].deleted && list.unused.is_empty());
        // an edit does not bring it back
        assert_eq!(message(set(&w, &a, &[add("c")])), GONE);
        let n = w.sent().len();
        w.e.delete_emoji_set(me.clone(), a).unwrap();
        // someone else's
        let other = Keys::generate();
        put(&w.e, &[&event(&other, KIND_EMOJI_SET, &[t(&["d", "s"]), em("dog")], 100)]);
        let b = format!("30030:{}:s", hex_of(&other));
        assert_eq!(message(set(&w, &b, &[add("c")])), NOT_MINE);
        assert_eq!(message(w.e.delete_emoji_set(me, b)), NOT_MINE);
        assert_eq!(w.sent().len(), n);
    }

    #[test]
    fn a_set_deleted_on_another_device_is_not_brought_back() {
        let w = world("emoji-gone");
        let me = hex_of(&w.me);
        let a = format!("30030:{me}:s");
        put(&w.e, &[&event(&w.me, KIND_EMOJI_SET, &[t(&["d", "s"]), em("a")], 100)]);
        w.list(5, &[t(&["a", &a])], "", 200);
        assert_eq!(message(set(&w, &a, &[add("b")])), GONE);
        assert!(w.sent().is_empty());
    }

    #[test]
    fn a_large_set() {
        let w = world("emoji-large");
        let many = |n: usize, u: usize| -> Vec<Vec<String>> { std::iter::once(t(&["d", "s"])).chain((0..n).map(|i| t(&["emoji", &format!("e{i}"), &format!("https://e.example/{i:0u$}.webp")]))).collect() };
        let a = format!("30030:{}:s", hex_of(&w.me));
        w.list(KIND_EMOJI_SET, &many(698, 64), "", 100);
        set(&w, &a, &[add("new")]).unwrap();
        assert_eq!(w.sent()[0].tags.len(), 700);
        assert_eq!(w.e.emoji_set(a.clone()).unwrap().emojis.len(), 699);
        // too large for the relays: refused before it is signed
        w.list(KIND_EMOJI_SET, &many(1500, 64), "", Timestamp::now().as_secs() + 50);
        assert_eq!(message(set(&w, &a, &[add("new")])), TOO_BIG);
        assert_eq!(w.sent().len(), 1);
    }

    #[test]
    fn about_an_emoji_shown_large() {
        let w = world("emoji-details");
        let other = Keys::generate();
        let (a, b) = (format!("30030:{}:s", hex_of(&other)), format!("30030:{}:named", hex_of(&other)));
        let mut tag = em("dog");
        tag.push(b.clone());
        let post = event(&other, 1, &[tag], 100);
        put(&w.e, &[&post, &event(&other, KIND_EMOJI_SET, &[t(&["d", "s"]), em("dog")], 100), &event(&w.me, KIND_EMOJIS, &[em("cat")], 100)]);
        let about = |n: &str, note: Option<String>| w.e.emoji_details(n.into(), url(n), note);
        assert_eq!(about("cat", None), EmojiDetails { have: true, can_add: false, set: None });
        assert_eq!(about("dog", None), EmojiDetails { have: false, can_add: true, set: Some(a.clone()) });
        assert_eq!(about("dog", Some(post.id.to_hex())).set, Some(b));
        // its newest version no longer has it
        put(&w.e, &[&event(&other, KIND_EMOJI_SET, &[t(&["d", "s"])], 200)]);
        assert_eq!(about("dog", None).set, None);
    }

    #[test]
    fn opening_the_list_fetches_it_and_its_sets() {
        let w = world("emoji-open");
        let other = Keys::generate();
        let a = format!("30030:{}:s", hex_of(&other));
        w.list(KIND_EMOJIS, &[t(&["a", &a])], "", 100);
        w.list(KIND_EMOJI_SET, &[t(&["d", "mine"]), em("a")], "", 100);
        w.relay.lock().unwrap().push(event(&other, KIND_EMOJI_SET, &[t(&["d", "s"]), em("dog")], 100));
        w.e.refresh_emoji_list();
        until("sets", || w.e.emoji_list().is_some_and(|l| l.sets.first().is_some_and(|s| s.found) && l.unused.len() == 1));
    }
}
