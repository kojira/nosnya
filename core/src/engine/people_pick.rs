//! Choosing people (who gets a badge): the people we follow, narrowed as we
//! type from what is stored here, then anyone else a search found.
use super::follows::Followee;
use super::*;
use std::collections::{HashMap, HashSet};
use unicode_normalization::UnicodeNormalization;

/// (follow list version, people newest follow first with their folded names)
pub(super) type PickCache = Option<(String, Arc<Vec<(Followee, String)>>)>;

#[derive(uniffi::Record, Clone, PartialEq)]
pub struct PeoplePick {
    /// people we follow who match, newest follow first (as in the follow list)
    pub following: Vec<Followee>,
    /// other people the search found
    pub others: Vec<Profile>,
    /// how many we follow, matching or not
    pub follow_count: u32,
    /// our follow list is known
    pub loaded: bool,
    /// the search (if any) has ended
    pub done: bool,
}

/// Upper/lower case and full/half width look the same.
fn fold(s: &str) -> String {
    s.nfkc().collect::<String>().to_lowercase()
}

fn matches(f: &Followee, names: &str, q: &str, key: Option<&str>) -> bool {
    if let Some(k) = key {
        return f.pubkey == k;
    }
    // a few letters are in someone's npub by chance: only a longer part counts
    names.contains(q) || ((q.len() >= 6 || q.starts_with("npub1")) && f.npub.contains(q))
}

/// Those in `keep` first, in that order; the rest follow in theirs.
fn keep_order<T>(items: &mut [T], keep: &HashMap<&str, usize>, key: impl Fn(&T) -> &str) {
    items.sort_by_key(|i| keep.get(key(i)).copied().unwrap_or(usize::MAX));
}

impl Engine {
    fn pick_list(&self, me: &str) -> Arc<Vec<(Followee, String)>> {
        let version = format!("{me}:{}", self.follow_list_version(me.to_string()));
        if let Some((v, l)) = self.follows.picks.lock().unwrap().as_ref() {
            if *v == version {
                return l.clone();
            }
        }
        let mut items = self.follow_list(me.to_string()).items;
        items.retain(|f| f.pubkey != me);
        items.reverse();
        let list: Vec<_> = items
            .into_iter()
            .map(|f| {
                let names = [f.petname.as_deref().unwrap_or(""), &f.profile_name, &f.username, &f.nip05].map(fold).join("\n");
                (f, names)
            })
            .collect();
        let list = Arc::new(list);
        *self.follows.picks.lock().unwrap() = Some((version, list.clone()));
        list
    }
}

#[uniffi::export]
impl Engine {
    /// People to choose from. Asks no relay about the text: `search` is the token
    /// of a people search already started. `keep` is who is on screen for the
    /// same text; they stay where they are and later matches come after them.
    pub fn pick_people(&self, query: String, search: Option<u64>, keep: Vec<String>) -> PeoplePick {
        let Some(me) = self.my_pubkey() else { return PeoplePick { following: vec![], others: vec![], follow_count: 0, loaded: true, done: true } };
        let list = self.pick_list(&me);
        let loaded = !list.is_empty() || self.follow_list(me.clone()).loaded;
        let folded = fold(&query);
        let q = folded.trim().trim_start_matches('@');
        let key = PublicKey::parse(query.trim()).ok().map(|p| p.to_hex());
        let order: HashMap<&str, usize> = keep.iter().enumerate().map(|(i, p)| (p.as_str(), i)).collect();
        let mut following: Vec<Followee> =
            list.iter().filter(|(f, names)| q.is_empty() || order.contains_key(f.pubkey.as_str()) || matches(f, names, q, key.as_deref())).map(|(f, _)| f.clone()).collect();
        if !q.is_empty() {
            keep_order(&mut following, &order, |f| &f.pubkey);
        }
        let (mut others, done) = match search {
            Some(t) if !q.is_empty() => {
                let r = self.search_people(t);
                (r.items, r.done)
            }
            _ => (vec![], true),
        };
        let followed: HashSet<&str> = list.iter().map(|(f, _)| f.pubkey.as_str()).collect();
        others.retain(|p| !p.is_me && !followed.contains(p.pubkey.as_str()));
        keep_order(&mut others, &order, |p| &p.pubkey);
        PeoplePick { following, others, follow_count: list.len() as u32, loaded, done }
    }
}

#[cfg(test)]
mod tests {
    use super::super::follows::tests::{engine, store_list};
    use super::*;
    use std::sync::atomic::Ordering;

    fn profile(e: &Engine, k: &Keys, json: &str) {
        e.store.ingest_own_event(&EventBuilder::new(Kind::Metadata, json).finalize(k).unwrap().as_json()).unwrap();
        e.meta_gen.fetch_add(1, Ordering::AcqRel);
    }
    fn hex(k: &Keys) -> String {
        k.public_key().to_hex()
    }
    fn now() -> u64 {
        Timestamp::now().as_secs() - 100
    }
    fn found(e: &Engine, q: &str) -> Vec<String> {
        e.pick_people(q.into(), None, vec![]).following.into_iter().map(|f| f.pubkey).collect()
    }
    /// a people search whose results the test supplies
    fn search(e: &Engine, q: &str) -> u64 {
        e.searches.lock().unwrap().insert(9000, SearchState { ids: vec![], done: false, kind: "people".into(), query: q.into(), author: None, exhausted: false, pages: 0, nip05: vec![] });
        9000
    }
    fn arrives(e: &Engine, k: &Keys) {
        e.searches.lock().unwrap().get_mut(&9000).unwrap().nip05.push(hex(k));
    }

    #[test]
    fn follows_are_listed_and_narrowed_by_any_of_their_names() {
        let me = Keys::generate();
        let e = engine("pick", &me);
        assert!(!e.pick_people("".into(), None, vec![]).loaded);
        let (a, b, c) = (Keys::generate(), Keys::generate(), Keys::generate());
        profile(&e, &a, r#"{"name":"taro_y","display_name":"ﾀﾛｳ ＡＢＣ","nip05":"yama@Example.com"}"#);
        profile(&e, &b, r#"{"name":"hanako","display_name":"ガーデン"}"#);
        store_list(&e, &me, &[vec!["p", &hex(&a)], vec!["p", &hex(&b), "", "はなちゃん"], vec!["p", &hex(&me)], vec!["p", &hex(&c)]], "", now());
        // nothing typed: everyone but ourselves, newest follow first, also without a profile
        let all = e.pick_people("".into(), None, vec![]);
        assert!(all.loaded);
        assert_eq!(all.follow_count, 3);
        assert_eq!(found(&e, " "), [hex(&c), hex(&b), hex(&a)]);
        for q in ["タロウ", "ﾀﾛｳ", "abc", "ＡＢＣ", "TARO_", "yama@example", "＠taro"] {
            assert_eq!(found(&e, q), [hex(&a)], "{q}");
        }
        for q in ["はな", "HANAKO", "ｶﾞｰﾃﾞﾝ"] {
            assert_eq!(found(&e, q), [hex(&b)], "{q}");
        }
        let npub = c.public_key().to_bech32().unwrap();
        for q in [&npub[..], &npub[..14], &npub[20..32], &hex(&c)] {
            assert_eq!(found(&e, q), [hex(&c)], "{q}");
        }
        assert!(found(&e, "npu").is_empty());
        assert!(found(&e, "だれでもない").is_empty());
    }

    #[test]
    fn follows_come_first_once_and_late_results_do_not_move_them() {
        let me = Keys::generate();
        let e = engine("pick-late", &me);
        let (a, b, late, x, y) = (Keys::generate(), Keys::generate(), Keys::generate(), Keys::generate(), Keys::generate());
        profile(&e, &a, r#"{"name":"neko a"}"#);
        profile(&e, &b, r#"{"name":"neko b"}"#);
        store_list(&e, &me, &[vec!["p", &hex(&a)], vec!["p", &hex(&b)], vec!["p", &hex(&late)]], "", now());
        let t = search(&e, "neko");
        let ids = |p: &PeoplePick| (p.following.iter().map(|f| f.pubkey.clone()).collect::<Vec<_>>(), p.others.iter().map(|f| f.pubkey.clone()).collect::<Vec<_>>());
        let first = ids(&e.pick_people("neko".into(), Some(t), vec![]));
        assert_eq!(first, (vec![hex(&b), hex(&a)], vec![]));
        // the search finds a stranger, people we follow, and ourselves
        for k in [&x, &a, &me, &late] {
            arrives(&e, k);
        }
        let second = ids(&e.pick_people("neko".into(), Some(t), first.0.clone()));
        assert_eq!(second, (vec![hex(&b), hex(&a)], vec![hex(&x)]));
        // the profile of the newest follow arrives with the results: it goes below
        profile(&e, &late, r#"{"name":"neko late"}"#);
        arrives(&e, &y);
        let keep = [second.0, second.1].concat();
        let third = e.pick_people("neko".into(), Some(t), keep);
        assert_eq!(ids(&third), (vec![hex(&b), hex(&a), hex(&late)], vec![hex(&x), hex(&y)]));
        assert!(!third.done);
        // typed anew it takes its usual place
        assert_eq!(found(&e, "neko"), [hex(&late), hex(&b), hex(&a)]);
        // without a search only follows are shown
        assert!(e.pick_people("neko".into(), None, vec![]).others.is_empty());
    }

    #[test]
    fn a_known_empty_list_is_not_loading() {
        let me = Keys::generate();
        let e = engine("pick-none", &me);
        e.contacts_checked.store(true, Ordering::Release);
        let p = e.pick_people("".into(), None, vec![]);
        assert!(p.loaded && p.following.is_empty());
    }
}
