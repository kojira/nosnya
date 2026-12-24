//! Making badges (NIP-58 definitions, kind 30009), changing them, and giving
//! them to people (awards, kind 8).
use super::badges::*;
use super::*;
use crate::store::FeedNote;
use std::collections::HashSet;
use std::sync::atomic::Ordering;

const NOT_READ: &str = "前の記録をリレーで確かめられませんでした。まだ送っていません。もう一度試してください";
const CHANGED: &str = "署名している間に、別の端末でこのバッジが変わりました。もう一度保存してください";
/// definitions and awards of our own read at a time
const OWN_MAX: usize = 500;
/// people in one award
const PEOPLE_MAX: usize = 300;

/// A badge we made.
#[derive(uniffi::Record, Clone, PartialEq, Debug)]
pub struct MadeBadge {
    /// its address; never changes
    pub id: String,
    pub name: String,
    pub description: String,
    pub thumb: Option<String>,
    pub image: Option<String>,
    /// people known to have been given it (hex)
    pub given: Vec<String>,
}

#[derive(uniffi::Record, Clone, PartialEq, Debug)]
pub struct MadeBadges {
    /// changed last first
    pub items: Vec<MadeBadge>,
    pub loading: bool,
}

/// An uploaded square picture and its small copy.
#[derive(uniffi::Record, Clone, PartialEq, Debug)]
pub struct BadgePictureUrls {
    pub image: String,
    pub image_side: u32,
    pub thumb: String,
    pub thumb_side: u32,
}

/// What to save. None leaves that part as it is.
#[derive(uniffi::Record, Clone, Debug)]
pub struct BadgeDraft {
    /// None: a new badge, which needs a name and a picture
    pub id: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub picture: Option<BadgePictureUrls>,
}

/// `new` in place of every tag called `names`, where the first of them was.
fn replace(tags: &mut Vec<Vec<String>>, names: &[&str], new: Vec<Vec<String>>) {
    let is = |t: &Vec<String>| t.first().is_some_and(|k| names.contains(&k.as_str()));
    let at = tags.iter().position(is).unwrap_or(tags.len());
    tags.retain(|t| !is(t));
    tags.splice(at..at, new);
}

fn drafted(mut tags: Vec<Vec<String>>, draft: &BadgeDraft) -> Vec<Vec<String>> {
    let tag = |k: &str, v: &str| vec![k.to_string(), v.to_string()];
    if let Some(n) = &draft.name {
        replace(&mut tags, &["name"], vec![tag("name", n)]);
    }
    if let Some(d) = &draft.description {
        replace(&mut tags, &["description"], if d.is_empty() { vec![] } else { vec![tag("description", d)] });
    }
    if let Some(p) = &draft.picture {
        let sized = |k: &str, u: &str, n: u32| vec![k.to_string(), u.to_string(), format!("{n}x{n}")];
        replace(&mut tags, &["image", "thumb"], vec![sized("image", &p.image, p.image_side), sized("thumb", &p.thumb, p.thumb_side)]);
    }
    tags
}

fn same_address(tags: &[Vec<String>], issuer: &str, d: &str) -> bool {
    tags.iter().filter_map(|t| named(t, "a")).filter_map(definition_address).any(|(p, x)| p == issuer && x == d)
}

fn people_of(tags: &[Vec<String>]) -> impl Iterator<Item = String> + '_ {
    tags.iter().filter_map(|t| named(t, "p")).map(str::to_lowercase)
}

impl Engine {
    /// The signer, unless we are only looking.
    fn badge_signer(&self) -> Result<Signer, NosnyaError> {
        let signer = self.keys.lock().unwrap().clone().ok_or_else(|| NosnyaError::Msg("鍵を設定してください".into()))?;
        if matches!(signer, Signer::ReadOnly(_)) {
            return Err(NosnyaError::Msg("閲覧専用のため投稿できません".into()));
        }
        Ok(signer)
    }

    fn own_badge_d(id: &str, me: &str) -> Result<String, NosnyaError> {
        let own = definition_address(id).filter(|(issuer, _)| issuer == me).map(|(_, d)| d);
        own.ok_or_else(|| NosnyaError::Msg("自分が作ったバッジではありません".into()))
    }

    /// The newest version of our definition; an error unless that is certain.
    fn newest_definition(&self, me: &str, d: &str) -> Result<FeedNote, NosnyaError> {
        let f = serde_json::json!({"kinds": [KIND_DEFINITION], "authors": [me], "#d": [d], "limit": 1}).to_string();
        let read = self.read_own(me, &f, 4).ok_or_else(|| NosnyaError::Msg(NOT_READ.into()))?;
        let read = read.into_iter().filter(|n| n.kind == KIND_DEFINITION && d_of(n) == d);
        read.fold(definition(&self.store, me, d), |a, n| badge_edit::newer(a, Some(n))).ok_or_else(|| NosnyaError::Msg("バッジが見つかりません".into()))
    }

    fn send_badge_event(&self, ev: Event) -> Result<(), NosnyaError> {
        let json = ev.as_json();
        self.store.ingest_own_event(&json)?;
        self.pool.publish_signed(&ev, &json);
        self.badges_changed();
        Ok(())
    }

    fn save_definition(&self, me: &str, draft: &BadgeDraft, sign: impl Fn(EventBuilder) -> Result<Event, NosnyaError>, slow: bool) -> Result<String, NosnyaError> {
        let _one = self.badges.edit.saving.lock().unwrap();
        let mut draft = draft.clone();
        draft.name = draft.name.map(|n| one_line(&n, NAME_MAX));
        draft.description = draft.description.map(|d| d.trim().chars().take(DESCRIPTION_MAX).collect());
        if draft.name.as_ref().is_some_and(|n| n.is_empty()) || (draft.id.is_none() && (draft.name.is_none() || draft.picture.is_none())) {
            return Err(NosnyaError::Msg("絵と名前を入れてください".into()));
        }
        let (d, old) = match &draft.id {
            Some(id) => {
                let d = Self::own_badge_d(id, me)?;
                let old = self.newest_definition(me, &d)?;
                (d, Some(old))
            }
            // random: never one that is already used, here or on another device
            None => (Keys::generate().public_key().to_hex()[..20].to_string(), None),
        };
        let base = old.as_ref().map(|o| o.tags.clone()).unwrap_or_else(|| vec![vec!["d".into(), d.clone()]]);
        let tags = drafted(base.clone(), &draft);
        let address = format!("{KIND_DEFINITION}:{me}:{d}");
        if old.is_some() && tags == base {
            return Ok(address);
        }
        let parsed = tags.iter().map(|t| Tag::parse(t.iter().map(String::as_str))).collect::<Result<Vec<_>, _>>()?;
        let at = Timestamp::now().as_secs().max(old.as_ref().map_or(0, |o| o.created_at + 1));
        let content = old.as_ref().map_or("", |o| o.content.as_str());
        let ev = sign(EventBuilder::new(Kind::from(KIND_DEFINITION as u16), content).tags(parsed).custom_created_at(Timestamp::from(at)))?;
        if let Some(o) = old.as_ref().filter(|_| slow) {
            if self.newest_definition(me, &d)?.id != o.id {
                return Err(NosnyaError::Msg(CHANGED.into()));
            }
        }
        self.send_badge_event(ev)?;
        Ok(address)
    }

    fn give(&self, me: &str, id: &str, people: &[String], sign: impl Fn(EventBuilder) -> Result<Event, NosnyaError>) -> Result<u32, NosnyaError> {
        let _one = self.badges.edit.saving.lock().unwrap();
        let d = Self::own_badge_d(id, me)?;
        let def = definition(&self.store, me, &d).ok_or_else(|| NosnyaError::Msg("バッジが見つかりません".into()))?;
        let mut seen = HashSet::new();
        let mut to = vec![];
        for p in people {
            let p = PublicKey::parse(p).map_err(|_| NosnyaError::Msg("贈る相手が正しくありません".into()))?.to_hex();
            if seen.insert(p.clone()) {
                to.push(p);
            }
        }
        if to.len() > PEOPLE_MAX {
            return Err(NosnyaError::Msg("一度に贈れるのは 300 人までです".into()));
        }
        // also what was given from another device
        let f = serde_json::json!({"kinds": [KIND_AWARD], "authors": [me], "#p": to, "limit": OWN_MAX}).to_string();
        let read = if to.is_empty() { vec![] } else { self.read_own(me, &f, OWN_MAX + 1).ok_or_else(|| NosnyaError::Msg(NOT_READ.into()))? };
        let given: HashSet<String> = read.iter().filter(|n| n.kind == KIND_AWARD && same_address(&n.tags, me, &d)).flat_map(|n| people_of(&n.tags)).chain(self.given(me, &d)).collect();
        to.retain(|p| !given.contains(p));
        if to.is_empty() {
            return Err(NosnyaError::Msg("もう贈ってあります".into()));
        }
        let mut a = vec!["a".to_string(), format!("{KIND_DEFINITION}:{me}:{d}")];
        // where the badge itself can be read
        a.extend(self.store.seen_on(&def.id).into_iter().chain(self.pool.write_relays(me)).find(|u| u.starts_with("wss://")));
        let mut tags = vec![Tag::parse(a.iter().map(String::as_str))?];
        for p in &to {
            tags.push(Tag::parse(["p", p.as_str()])?);
        }
        let ev = sign(EventBuilder::new(Kind::from(KIND_AWARD as u16), "").tags(tags))?;
        self.send_badge_event(ev)?;
        Ok(to.len() as u32)
    }

    fn own_awards(&self, me: &str) -> Vec<FeedNote> {
        self.store.feed(&serde_json::json!({"kinds": [KIND_AWARD], "authors": [me]}), OWN_MAX as u32 * 4, None).unwrap_or_default()
    }

    fn given(&self, me: &str, d: &str) -> Vec<String> {
        self.own_awards(me).iter().filter(|n| same_address(&n.tags, me, d)).flat_map(|n| people_of(&n.tags).collect::<Vec<_>>()).collect()
    }
}

#[uniffi::export]
impl Engine {
    /// Asks our relays for the badges we made and whom they were given to.
    pub fn open_made_badges(&self) {
        let Some(me) = self.my_pubkey() else { return };
        let slot = format!("made:{me}");
        if !self.badges.running.lock().unwrap().insert(slot.clone()) {
            return;
        }
        let running = Running(self.badges.clone(), self.dirty.clone(), slot);
        let fetch = Fetch { owner: me.clone(), store: self.store.clone(), pool: self.pool.clone(), state: self.badges.clone() };
        self.rt.spawn(async move {
            let _running = running;
            fetch.connected().await;
            let f = [KIND_DEFINITION, KIND_AWARD].map(|k| serde_json::json!({"kinds": [k], "authors": [me], "limit": OWN_MAX}).to_string());
            let ours = fetch.pool.urls();
            let outside: Vec<String> = fetch.pool.write_relays(&me).into_iter().filter(|u| !ours.contains(u)).filter_map(|u| stranger_relay(&u)).take(8).collect();
            tokio::join!(fetch.pool.query(&f, POOL_TIMEOUT), ask_all(outside, &f, &fetch.store));
            settle().await;
        });
    }

    /// Changes when `made_badges` may.
    pub fn made_badges_version(&self) -> String {
        let loading = self.my_pubkey().is_some_and(|me| self.badges.running.lock().unwrap().contains(&format!("made:{me}")));
        format!("{}:{loading}", self.badges.generation.load(Ordering::Acquire))
    }

    pub fn made_badges(&self, px: u32) -> MadeBadges {
        let Some(me) = self.my_pubkey() else { return MadeBadges { items: vec![], loading: false } };
        let loading = self.badges.running.lock().unwrap().contains(&format!("made:{me}"));
        let awards = self.own_awards(&me);
        let mut defs = self.store.feed(&serde_json::json!({"kinds": [KIND_DEFINITION], "authors": [me]}), OWN_MAX as u32, None).unwrap_or_default();
        defs.sort_by_key(|n| std::cmp::Reverse(n.created_at));
        let mut seen = HashSet::new();
        let items = defs
            .iter()
            .filter(|n| seen.insert(d_of(n).to_string()))
            .map(|n| {
                let d = d_of(n);
                let name = one_line(&describe(&n.tags, "name"), NAME_MAX);
                let (thumb, image) = pictures(&n.tags, px);
                let mut to = HashSet::new();
                MadeBadge {
                    id: format!("{KIND_DEFINITION}:{me}:{d}"),
                    name: if name.is_empty() { one_line(d, NAME_MAX) } else { name },
                    description: describe(&n.tags, "description").trim().chars().take(DESCRIPTION_MAX).collect(),
                    thumb,
                    image,
                    given: awards.iter().filter(|a| same_address(&a.tags, &me, d)).flat_map(|a| people_of(&a.tags)).filter(|p| to.insert(p.clone())).collect(),
                }
            })
            .collect();
        MadeBadges { items, loading }
    }

    /// Makes a badge or changes one of ours; returns its id. Waits for a
    /// remote signer: call off the main thread.
    pub fn save_badge(&self, draft: BadgeDraft) -> Result<String, NosnyaError> {
        let signer = self.badge_signer()?;
        self.save_definition(&signer.pubkey().to_hex(), &draft, |b| self.sign_now(b, &signer), matches!(signer, Signer::Remote(_)))
    }

    /// Gives one of our badges to people (hex or npub), leaving out those who
    /// have it. Public, and cannot be taken back. Returns how many got it.
    pub fn give_badge(&self, id: String, people: Vec<String>) -> Result<u32, NosnyaError> {
        let signer = self.badge_signer()?;
        self.give(&signer.pubkey().to_hex(), &id, &people, |b| self.sign_now(b, &signer))
    }
}

#[cfg(test)]
mod tests {
    use super::super::badge_edit::tests::{note_of, world};
    use super::super::badges::tests::*;
    use super::super::profile_refresh::tests::{relay, until};
    use super::*;

    fn picture(n: &str) -> BadgePictureUrls {
        BadgePictureUrls { image: format!("https://m.example/{n}.webp"), image_side: 1024, thumb: format!("https://m.example/{n}-s.webp"), thumb_side: 256 }
    }

    fn new(name: &str) -> BadgeDraft {
        BadgeDraft { id: None, name: Some(name.into()), description: Some("why".into()), picture: Some(picture("a")) }
    }

    #[test]
    fn a_new_badge_and_changes_to_it() {
        let w = world("make");
        let me = hex_of(&w.me);
        assert!(w.e.save_badge(BadgeDraft { picture: None, ..new("x") }).is_err());
        assert!(w.e.save_badge(new("  ")).is_err());
        let id = w.e.save_badge(new("One")).unwrap();
        let other = w.e.save_badge(new("One")).unwrap();
        assert_ne!(id, other);
        let first = w.sent()[0].clone();
        let d = d_of(&first).to_string();
        assert_eq!((first.kind, id.clone()), (30009, format!("30009:{me}:{d}")));
        assert_eq!(
            first.tags,
            [t(&["d", &d]), t(&["name", "One"]), t(&["description", "why"]), t(&["image", "https://m.example/a.webp", "1024x1024"]), t(&["thumb", "https://m.example/a-s.webp", "256x256"])]
        );
        // another client added things this app does not know
        let at = first.created_at + 50;
        let tags = [t(&["d", &d]), t(&["x", "1", "2"]), t(&["name", "Two"]), t(&["image", "https://o.example/i.png"]), t(&["thumb", "https://o.example/1", "64x64"]), t(&["t", "z"]), t(&["thumb", "https://o.example/2", "32x32"])];
        w.list(30009, &tags, "kept", at);
        w.e.save_badge(BadgeDraft { id: Some(id.clone()), name: None, description: Some("new".into()), picture: Some(picture("b")) }).unwrap();
        let changed = w.sent().pop().unwrap();
        assert_eq!(
            changed.tags,
            [t(&["d", &d]), t(&["x", "1", "2"]), t(&["name", "Two"]), t(&["image", "https://m.example/b.webp", "1024x1024"]), t(&["thumb", "https://m.example/b-s.webp", "256x256"]), t(&["t", "z"]), t(&["description", "new"])]
        );
        assert_eq!(changed.content, "kept");
        assert!(changed.created_at > at);
        let made = w.e.made_badges(100).items;
        assert_eq!(made.len(), 2);
        assert_eq!((made[0].id.as_str(), made[0].name.as_str(), made[0].description.as_str()), (id.as_str(), "Two", "new"));
        // someone else's
        let theirs = address(&w.issuer, "b");
        put(&w.e, &[&define(&w.issuer, "b", "b")]);
        assert!(w.e.save_badge(BadgeDraft { id: Some(theirs), ..new("x") }).is_err());
    }

    #[test]
    fn one_award_for_all_and_nobody_twice() {
        let w = world("give");
        let me = hex_of(&w.me);
        let id = w.e.save_badge(new("One")).unwrap();
        let people: Vec<String> = (0..4).map(|_| hex_of(&Keys::generate())).collect();
        assert!(w.e.give_badge(id.clone(), vec![]).is_err());
        assert_eq!(w.e.give_badge(id.clone(), vec![people[0].clone(), people[1].clone(), people[0].clone()]).unwrap(), 2);
        let sent = w.sent().pop().unwrap();
        assert_eq!((sent.kind, sent.content.as_str()), (8, ""));
        assert_eq!(sent.tags, [t(&["a", &id]), t(&["p", &people[0]]), t(&["p", &people[1]])]);
        assert_eq!(w.e.made_badges(100).items[0].given, people[..2]);
        // given from another device, not seen here
        w.relay.lock().unwrap().push(award(&w.me, &id, &people[2]));
        assert_eq!(w.e.give_badge(id.clone(), people.clone()).unwrap(), 1);
        assert_eq!(w.sent().pop().unwrap().tags, [t(&["a", &id]), t(&["p", &people[3]])]);
        let n = w.sent().len();
        assert!(w.e.give_badge(id.clone(), people.clone()).is_err());
        // someone else's badge, one that does not exist, read-only
        put(&w.e, &[&define(&w.issuer, "b", "b")]);
        for other in [address(&w.issuer, "b"), format!("30009:{me}:none")] {
            assert!(w.e.give_badge(other, vec![people[0].clone()]).is_err());
        }
        let stranger = hex_of(&Keys::generate());
        assert!(w.e.give(&me, &id, std::slice::from_ref(&stranger), |_| Err(NosnyaError::Msg("no".into()))).is_err());
        assert!(!w.e.made_badges(100).items[0].given.contains(&stranger));
        *w.e.keys.lock().unwrap() = Some(Signer::ReadOnly(w.me.public_key()));
        assert!(w.e.give_badge(id.clone(), vec![stranger]).is_err());
        assert!(w.e.save_badge(new("x")).is_err());
        assert_eq!(w.sent().len(), n);
    }

    #[test]
    fn nothing_is_given_when_earlier_awards_could_not_be_read() {
        let w = world("giveunread");
        let id = w.e.save_badge(new("One")).unwrap();
        let up = w.e.pool.urls()[0].clone();
        let list = [t(&["r", &up]), t(&["r", "ws://127.0.0.1:1"])];
        put(&w.e, &[&event(&w.me, 10002, &list, Timestamp::now().as_secs())]);
        let err = w.e.give_badge(id, vec![hex_of(&w.issuer)]).unwrap_err();
        assert_eq!(err.to_string(), NOT_READ);
        assert!(w.sent().iter().all(|n| n.kind != 8));
    }

    #[test]
    fn an_award_also_reaches_the_persons_read_relays() {
        let w = world("inbox");
        let (inbox, log) = relay(&w.rt, Default::default());
        put(&w.e, &[&event(&w.issuer, 10002, &[t(&["r", &inbox, "read"])], 100)]);
        let id = w.e.save_badge(new("One")).unwrap();
        w.e.give_badge(id, vec![hex_of(&w.issuer)]).unwrap();
        let got = || log.lock().unwrap().iter().filter(|v| v[0] == "EVENT").map(|v| note_of(&Event::from_json(v[1].to_string()).unwrap()).kind).collect::<Vec<_>>();
        until("delivered", || got().contains(&8));
        assert!(!got().contains(&30009));
    }
}
