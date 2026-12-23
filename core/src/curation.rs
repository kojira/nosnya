//! Channel categories and safety (NIP-32 labels, NIP-51 kind 10005).
//!
//! - Categories come from kind 1985 labels `["L","nosnya.category"], ["l",<name>,"nosnya.category"], ["e",<kind 40 id>]`.
//!   Labels from curators always count; labels from anyone else count as "user"
//!   suggestions and are shown separately (a channel shows the curator category
//!   first, else the most-labeled user category).
//! - Adult channels: `["L","content-warning"], ["l","nsfw","content-warning"]` from curators,
//!   `content-warning` / `t nsfw` on the channel itself.
//! - Channels a curator reported as illegal (NIP-56 kind 1984, report type
//!   `illegal`) are never shown, whatever the settings. Nothing is hard-coded:
//!   the list lives on relays as ordinary reports, where relay operators can act on it.

use std::collections::{BTreeMap, HashMap, HashSet};


pub const NS_CATEGORY: &str = "nosnya.category";
pub const NS_CW: &str = "content-warning";
/// Onboarding channels: `["L","nosnya.featured"], ["l",<"default"|"ja"|"en">,"nosnya.featured"], ["e",<kind 40 id>]...`
/// (tag order = display order).
pub const NS_FEATURED: &str = "nosnya.featured";

/// Curators whose labels are trusted (kojira, のすにゃキュレーター).
pub const CURATORS: [&str; 2] = [
    "b3e43e8cc7e6dff23a33d9213a3e912d895b1c3e4250240e0c99dbefe3068b5f",
    "51657c651fe2fca4add4cbf939335eb675ea41bab19de5f3ddd9d40cb8281c4d",
];

/// Category order shown in "見つける".
pub const CATEGORIES: [&str; 14] = [
    "雑談", "Nostr", "技術・開発", "AI・bot", "ゲーム", "アニメ・マンガ", "スポーツ・実況", "趣味", "創作", "地域", "ニュース・情報", "お金・暗号資産", "海外", "その他",
];

/// Channel ids a curator reported as illegal (folded from kind 1984 events).
pub fn illegal_from_reports(events: &[(String, Vec<Vec<String>>)]) -> HashSet<String> {
    let mut out = HashSet::new();
    for (author, tags) in events {
        if !CURATORS.contains(&author.as_str()) {
            continue;
        }
        for t in tags {
            if t.first().map(String::as_str) == Some("e") && t.get(2).map(String::as_str) == Some("illegal") {
                if let Some(id) = t.get(1).filter(|x| x.len() == 64) {
                    out.insert(id.clone());
                }
            }
        }
    }
    out
}

#[derive(Default, Clone, Debug)]
pub struct ChannelLabels {
    /// category -> labelers (curator labels prefixed with "*")
    pub categories: BTreeMap<String, HashSet<String>>,
    pub nsfw_by_curator: bool,
    pub nsfw_votes: usize,
}

impl ChannelLabels {
    /// The category to show: curator's first, else the most-voted user category.
    pub fn category(&self) -> Option<String> {
        let curated = self.categories.iter().find(|(_, who)| who.iter().any(|w| CURATORS.contains(&w.as_str())));
        if let Some((c, _)) = curated {
            return Some(c.clone());
        }
        self.categories.iter().max_by_key(|(_, who)| who.len()).map(|(c, _)| c.clone())
    }

    pub fn is_nsfw(&self) -> bool {
        self.nsfw_by_curator || self.nsfw_votes >= 3
    }
}

/// Fold kind 1985 label events (author, tags) into per-channel labels.
/// Newer labels from the same author for the same channel replace older ones
/// (pass events oldest first).
pub fn fold(events: &[(String, u64, Vec<Vec<String>>)]) -> HashMap<String, ChannelLabels> {
    // (author, channel) -> (category or None, nsfw)
    let mut latest: HashMap<(String, String), (u64, Option<String>)> = HashMap::new();
    let mut nsfw: HashMap<(String, String), u64> = HashMap::new();
    for (author, at, tags) in events {
        let ns: Vec<&str> = tags.iter().filter(|t| t.first().map(String::as_str) == Some("L")).filter_map(|t| t.get(1).map(String::as_str)).collect();
        let labels: Vec<(&str, &str)> = tags
            .iter()
            .filter(|t| t.first().map(String::as_str) == Some("l"))
            .filter_map(|t| Some((t.get(1)?.as_str(), t.get(2).map(String::as_str).unwrap_or("ugc"))))
            .collect();
        let targets: Vec<&str> = tags.iter().filter(|t| t.first().map(String::as_str) == Some("e")).filter_map(|t| t.get(1).map(String::as_str)).filter(|x| x.len() == 64).collect();
        for (val, mark) in labels {
            if mark == NS_CATEGORY && ns.contains(&NS_CATEGORY) {
                let cat = if CATEGORIES.contains(&val) { Some(val.to_string()) } else { None };
                for t in &targets {
                    let k = (author.clone(), t.to_string());
                    if latest.get(&k).is_none_or(|(a, _)| *at >= *a) {
                        latest.insert(k, (*at, cat.clone()));
                    }
                }
            } else if mark == NS_CW && ns.contains(&NS_CW) && val == "nsfw" {
                for t in &targets {
                    nsfw.insert((author.clone(), t.to_string()), *at);
                }
            }
        }
    }
    let mut out: HashMap<String, ChannelLabels> = HashMap::new();
    for ((author, ch), (_, cat)) in latest {
        if let Some(c) = cat {
            out.entry(ch).or_default().categories.entry(c).or_default().insert(author);
        }
    }
    for ((author, ch), _) in nsfw {
        let e = out.entry(ch).or_default();
        if CURATORS.contains(&author.as_str()) {
            e.nsfw_by_curator = true;
        } else {
            e.nsfw_votes += 1;
        }
    }
    out
}

/// Channel ids a curator featured under `value` ("default", "ja", "en"), in tag order.
/// Only the newest label per curator and value counts; with several curators the newer list comes first.
pub fn featured(events: &[(String, u64, Vec<Vec<String>>)], value: &str) -> Vec<String> {
    let mut latest: HashMap<&str, (u64, Vec<String>)> = HashMap::new();
    for (author, at, tags) in events {
        if !CURATORS.contains(&author.as_str()) {
            continue;
        }
        let has_ns = tags.iter().any(|t| t.first().map(String::as_str) == Some("L") && t.get(1).map(String::as_str) == Some(NS_FEATURED));
        let has_value = tags.iter().any(|t| t.first().map(String::as_str) == Some("l") && t.get(1).map(String::as_str) == Some(value) && t.get(2).map(String::as_str) == Some(NS_FEATURED));
        if !has_ns || !has_value {
            continue;
        }
        if latest.get(author.as_str()).is_some_and(|(a, _)| *a >= *at) {
            continue;
        }
        let ids = tags.iter().filter(|t| t.first().map(String::as_str) == Some("e")).filter_map(|t| t.get(1)).filter(|x| x.len() == 64).cloned().collect();
        latest.insert(author.as_str(), (*at, ids));
    }
    let mut lists: Vec<(u64, Vec<String>)> = latest.into_values().collect();
    lists.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let mut out: Vec<String> = vec![];
    for id in lists.into_iter().flat_map(|(_, ids)| ids) {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// Tags of a category label by the user (or curator) for one channel.
/// `category = None` clears the user's category (empty label value is ignored by readers).
pub fn category_label_tags(channel_id: &str, category: Option<&str>) -> Vec<Vec<String>> {
    vec![
        vec!["L".into(), NS_CATEGORY.into()],
        vec!["l".into(), category.unwrap_or("-").into(), NS_CATEGORY.into()],
        vec!["e".into(), channel_id.into()],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(author: &str, at: u64, cat: &str, ids: &[&str]) -> (String, u64, Vec<Vec<String>>) {
        let mut t = vec![vec!["L".to_string(), NS_CATEGORY.to_string()], vec!["l".to_string(), cat.to_string(), NS_CATEGORY.to_string()]];
        t.extend(ids.iter().map(|i| vec!["e".to_string(), i.to_string()]));
        (author.to_string(), at, t)
    }

    #[test]
    fn curator_first_then_votes_and_latest_wins() {
        let (a, b) = ("a".repeat(64), "b".repeat(64));
        let u1 = "1".repeat(64);
        let u2 = "2".repeat(64);
        let cur = CURATORS[1];
        let events = vec![
            ev(&u1, 1, "ゲーム", &[&a, &b]),
            ev(&u2, 1, "ゲーム", &[&b]),
            ev(cur, 2, "雑談", &[&a]),
            ev(&u1, 3, "趣味", &[&b]), // u1 changes its mind for b
            ev(&u2, 4, "not-a-category", &[&a]),
        ];
        let f = fold(&events);
        assert_eq!(f[&a].category().as_deref(), Some("雑談"), "curator wins");
        // b: u1 -> 趣味 (latest), u2 -> ゲーム: tie, either is fine but both are known
        assert!(matches!(f[&b].category().as_deref(), Some("ゲーム") | Some("趣味")));
        assert!(!f[&a].categories.contains_key("not-a-category"));
    }

    #[test]
    fn nsfw_from_curator_or_three_users() {
        let a = "a".repeat(64);
        let cw = |who: &str| (who.to_string(), 1, vec![vec!["L".into(), NS_CW.into()], vec!["l".into(), "nsfw".into(), NS_CW.into()], vec!["e".into(), a.clone()]]);
        assert!(fold(&[cw(CURATORS[0])])[&a].is_nsfw());
        assert!(!fold(&[cw(&"1".repeat(64)), cw(&"2".repeat(64))])[&a].is_nsfw());
        assert!(fold(&[cw(&"1".repeat(64)), cw(&"2".repeat(64)), cw(&"3".repeat(64))])[&a].is_nsfw());
    }

    fn feat(author: &str, at: u64, value: &str, ids: &[&str]) -> (String, u64, Vec<Vec<String>>) {
        let mut t = vec![vec!["L".to_string(), NS_FEATURED.to_string()], vec!["l".to_string(), value.to_string(), NS_FEATURED.to_string()]];
        t.extend(ids.iter().map(|i| vec!["e".to_string(), i.to_string()]));
        (author.to_string(), at, t)
    }

    #[test]
    fn featured_only_from_curators_newest_in_tag_order() {
        let (a, b, c) = ("a".repeat(64), "b".repeat(64), "c".repeat(64));
        let stranger = "1".repeat(64);
        let events = vec![
            feat(CURATORS[0], 1, "ja", &[&a]),
            feat(CURATORS[0], 3, "ja", &[&c, &b]),
            feat(CURATORS[0], 2, "ja", &[&a, &b]),
            feat(CURATORS[0], 5, "en", &[&a]),
            feat(&stranger, 9, "ja", &[&a]),
            feat(CURATORS[1], 4, "default", &[&a]),
        ];
        assert_eq!(featured(&events, "ja"), vec![c.clone(), b.clone()], "newest label, tag order");
        assert_eq!(featured(&events, "en"), vec![a.clone()]);
        assert_eq!(featured(&events, "default"), vec![a.clone()]);
        assert!(featured(&[feat(&stranger, 1, "default", &[&a])], "default").is_empty(), "strangers are ignored");
        // the namespace must be there too
        let no_ns = (CURATORS[0].to_string(), 1, vec![vec!["l".to_string(), "ja".to_string(), NS_FEATURED.to_string()], vec!["e".to_string(), a.clone()]]);
        assert!(featured(&[no_ns], "ja").is_empty());
        // two curators: newer list first, no duplicates
        let two = vec![feat(CURATORS[0], 1, "ja", &[&a, &b]), feat(CURATORS[1], 2, "ja", &[&c, &a])];
        assert_eq!(featured(&two, "ja"), vec![c, a, b]);
    }

    #[test]
    fn illegal_reports_only_from_curators() {
        let a = "a".repeat(64);
        let rep = |who: &str| (who.to_string(), vec![vec!["e".to_string(), a.clone(), "illegal".to_string()], vec!["p".to_string(), "c".repeat(64), "illegal".to_string()]]);
        assert!(illegal_from_reports(&[rep(CURATORS[1])]).contains(&a));
        assert!(illegal_from_reports(&[rep(&"1".repeat(64))]).is_empty(), "user reports alone do not hide");
        let spam = (CURATORS[0].to_string(), vec![vec!["e".to_string(), a.clone(), "spam".to_string()]]);
        assert!(illegal_from_reports(&[spam]).is_empty());
    }
}
