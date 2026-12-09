//! relay-discovery support: NIP-66 operator reports and relay clusters.
//!
//! Port of kojira/relay-discovery `src/report.js`, `src/select.js` and
//! `src/cluster.js`. Network I/O (fetching reports and NIP-11) lives elsewhere;
//! everything here is pure so it can be tested against the JS test vectors.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use sha2::{Digest, Sha256};

pub const KIND_DISCOVERY: u16 = 30166;
pub const KIND_ANNOUNCE: u16 = 10166;
pub const MAX_ACCEPTABLE_LOAD: u8 = 80;
pub const MIN_PEERS_FOR_MEMBERSHIP: usize = 2;
pub const DEFAULT_FREQUENCY: u64 = 300;
pub const CLUSTER_TAG: &str = "C";
const USES: [&str; 4] = ["social", "dm", "signaling", "bulk"];
const LIMIT_SCOPES: [&str; 3] = ["pubkey", "source", "ephemeral"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limit {
    pub scope: String,
    pub events: u64,
    pub seconds: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Uses {
    pub accept: Vec<String>,
    pub refuse: Vec<String>,
}

/// A parsed kind 30166 report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub url: Option<String>,
    pub pubkey: String,
    pub created_at: u64,
    pub load: Option<u8>,
    pub limits: Vec<Limit>,
    pub uses: Uses,
    pub accept_countries: Vec<String>,
    pub nips: Vec<u32>,
    /// cluster name -> peer urls (only clusters with a `C` tag)
    pub clusters: BTreeMap<String, BTreeSet<String>>,
}

fn is_cluster_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_country(s: &str) -> bool {
    s.len() == 2 && s.bytes().all(|b| b.is_ascii_uppercase())
}

/// Normalize a relay URL the same way as the JS `normalizeRelayUrl`
/// (WHATWG URL serialization, no query/fragment, default port removed).
pub fn normalize_relay_url(input: &str) -> Option<String> {
    let mut u = url::Url::parse(input.trim()).ok()?;
    if u.scheme() != "wss" && u.scheme() != "ws" {
        return None;
    }
    u.set_fragment(None);
    u.set_query(None);
    // the url crate already drops a default port (wss:443, ws:80) on parse
    Some(u.to_string())
}

/// Parse the tags of a 30166 event. Unknown or malformed tags are ignored.
pub fn parse_report(pubkey: &str, created_at: u64, tags: &[Vec<String>]) -> Report {
    let mut out = Report { pubkey: pubkey.to_string(), created_at, ..Default::default() };
    let mut declared: BTreeSet<String> = BTreeSet::new();
    fn g(t: &[String], i: usize) -> &str {
        t.get(i).map(String::as_str).unwrap_or("")
    }
    for t in tags {
        let (name, a, b, c) = (g(t, 0), g(t, 1), g(t, 2), g(t, 3));
        match name {
            "d" if !a.is_empty() => out.url = normalize_relay_url(a),
            "load" => {
                if let Ok(v) = a.parse::<f64>() {
                    if (0.0..=100.0).contains(&v) {
                        out.load = Some(v as u8);
                    }
                }
            }
            "limit" if LIMIT_SCOPES.contains(&a) => {
                if let (Ok(e), Ok(s)) = (b.parse::<u64>(), c.parse::<u64>()) {
                    if e > 0 && s > 0 {
                        out.limits.push(Limit { scope: a.into(), events: e, seconds: s });
                    }
                }
            }
            "U" if !a.is_empty() => {
                let (refuse, u) = match a.strip_prefix('!') {
                    Some(r) => (true, r),
                    None => (false, a),
                };
                if USES.contains(&u) {
                    if refuse { out.uses.refuse.push(u.into()) } else { out.uses.accept.push(u.into()) }
                }
            }
            "accept-country" if is_country(a) => out.accept_countries.push(a.into()),
            "N" => {
                if let Ok(n) = a.parse::<u32>() {
                    out.nips.push(n);
                }
            }
            "C" if is_cluster_name(a) => {
                declared.insert(a.into());
                out.clusters.entry(a.into()).or_default();
            }
            "peer" if is_cluster_name(a) && !b.is_empty() => {
                if let Some(p) = normalize_relay_url(b) {
                    out.clusters.entry(a.into()).or_default().insert(p);
                }
            }
            _ => {}
        }
    }
    // a peer tag without a matching cluster tag does not count
    out.clusters.retain(|k, _| declared.contains(k));
    out
}

/// Why a relay is not used. Shown in the cluster screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exclusion {
    Stale,
    NoLoad,
    Busy,
    RefusesUse,
    Country,
}

pub struct Query<'a> {
    pub use_: &'a str,
    pub country: Option<&'a str>,
    pub now: u64,
    /// pubkey -> report frequency in seconds (from kind 10166)
    pub frequency: &'a HashMap<String, u64>,
}

/// Keep only the newest report per relay url.
pub fn latest_per_relay(reports: &[Report]) -> Vec<&Report> {
    let mut latest: BTreeMap<&str, &Report> = BTreeMap::new();
    for r in reports {
        let Some(url) = r.url.as_deref() else { continue };
        match latest.get(url) {
            Some(prev) if prev.created_at >= r.created_at => {}
            _ => {
                latest.insert(url, r);
            }
        }
    }
    latest.into_values().collect()
}

pub fn exclusion(r: &Report, q: &Query) -> Option<Exclusion> {
    let freq = q.frequency.get(&r.pubkey).copied().unwrap_or(DEFAULT_FREQUENCY);
    if q.now.saturating_sub(r.created_at) > 2 * freq {
        return Some(Exclusion::Stale);
    }
    match r.load {
        None => return Some(Exclusion::NoLoad),
        Some(l) if l >= MAX_ACCEPTABLE_LOAD => return Some(Exclusion::Busy),
        _ => {}
    }
    if r.uses.refuse.iter().any(|u| u == q.use_) || !r.uses.accept.iter().any(|u| u == q.use_) {
        return Some(Exclusion::RefusesUse);
    }
    if let Some(c) = q.country {
        if !r.accept_countries.is_empty() && !r.accept_countries.iter().any(|x| x == c) {
            return Some(Exclusion::Country);
        }
    }
    None
}

pub fn eligible<'a>(reports: &'a [Report], q: &Query) -> Vec<&'a Report> {
    latest_per_relay(reports).into_iter().filter(|r| exclusion(r, q).is_none()).collect()
}

/// Hex of sha256(context_id || relay_url). Lower comes first.
pub fn rendezvous_score(context_id: &str, relay_url: &str) -> String {
    let mut h = Sha256::new();
    h.update(context_id.as_bytes());
    h.update(relay_url.as_bytes());
    hex::encode(h.finalize())
}

/// NIP-66 "Choosing relays": rendezvous hashing only.
pub fn choose_relays(reports: &[Report], context_id: &str, n: usize, q: &Query) -> Vec<String> {
    let mut v: Vec<(String, String)> = eligible(reports, q)
        .into_iter()
        .filter_map(|r| r.url.clone())
        .map(|u| (rendezvous_score(context_id, &u), u))
        .collect();
    v.sort();
    v.into_iter().take(n).map(|(_, u)| u).collect()
}

/// nosnya: order usable relays by load, ties broken by rendezvous hash.
pub fn rank_by_load(reports: &[Report], context_id: &str, q: &Query) -> Vec<(String, u8)> {
    let mut v: Vec<(u8, String, String)> = eligible(reports, q)
        .into_iter()
        .filter_map(|r| Some((r.load?, rendezvous_score(context_id, r.url.as_deref()?), r.url.clone()?)))
        .collect();
    v.sort();
    v.into_iter().map(|(l, _, u)| (u, l)).collect()
}

/// Load difference needed before swapping a connected relay for a waiting one.
pub const SWAP_LOAD_GAP: u8 = 15;

/// nosnya: keep `current` relays unless one became unusable or a waiting
/// relay is at least SWAP_LOAD_GAP less loaded. Returns the new set of `n` urls,
/// least loaded first.
pub fn reselect(ranked: &[(String, u8)], current: &[String], n: usize) -> Vec<String> {
    let load_of: HashMap<&str, u8> = ranked.iter().map(|(u, l)| (u.as_str(), *l)).collect();
    // keep current relays that are still usable
    let mut kept: Vec<(String, u8)> = current
        .iter()
        .filter_map(|u| load_of.get(u.as_str()).map(|l| (u.clone(), *l)))
        .collect();
    let mut waiting: Vec<(String, u8)> =
        ranked.iter().filter(|(u, _)| !kept.iter().any(|(k, _)| k == u)).cloned().collect();
    // fill empty slots from the least loaded waiting relays
    while kept.len() < n && !waiting.is_empty() {
        kept.push(waiting.remove(0));
    }
    kept.truncate(n);
    // swap the most loaded kept relay while a waiting one is clearly better
    loop {
        let Some((wi, w)) = waiting.iter().enumerate().min_by_key(|(_, (_, l))| *l).map(|(i, x)| (i, x.clone())) else { break };
        let Some((ki, k)) = kept.iter().enumerate().max_by_key(|(_, (_, l))| *l).map(|(i, x)| (i, x.clone())) else { break };
        if k.1 >= w.1.saturating_add(SWAP_LOAD_GAP) {
            kept[ki] = w;
            waiting[wi] = k;
        } else {
            break;
        }
    }
    kept.sort_by_key(|(_, l)| *l);
    kept.into_iter().map(|(u, _)| u).collect()
}

/// Mutual peers of `self_url` in `cluster`.
pub fn mutual_peers(self_url: &str, cluster: &str, by_url: &HashMap<String, Report>) -> Vec<String> {
    let Some(mine) = by_url.get(self_url).and_then(|r| r.clusters.get(cluster)) else { return vec![] };
    let mut out: Vec<String> = mine
        .iter()
        .filter(|p| p.as_str() != self_url)
        .filter(|p| by_url.get(p.as_str()).and_then(|r| r.clusters.get(cluster)).is_some_and(|t| t.contains(self_url)))
        .cloned()
        .collect();
    out.sort();
    out
}

pub fn cluster_graph(cluster: &str, by_url: &HashMap<String, Report>) -> BTreeMap<String, BTreeSet<String>> {
    let mut g = BTreeMap::new();
    for url in by_url.keys() {
        let peers = mutual_peers(url, cluster, by_url);
        if !peers.is_empty() {
            g.insert(url.clone(), peers.into_iter().collect());
        }
    }
    g
}

/// Members of `cluster` connected to `via`, with at least two mutual peers each.
pub fn cluster_members(cluster: &str, by_url: &HashMap<String, Report>, via: &str) -> Vec<String> {
    let mut g = cluster_graph(cluster, by_url);
    loop {
        let keys: BTreeSet<String> = g.keys().cloned().collect();
        let mut changed = false;
        for peers in g.values_mut() {
            peers.retain(|p| keys.contains(p));
        }
        g.retain(|_, peers| {
            let keep = peers.len() >= MIN_PEERS_FOR_MEMBERSHIP;
            changed |= !keep;
            keep
        });
        if !changed {
            break;
        }
    }
    if !g.contains_key(via) {
        return vec![];
    }
    let mut seen = BTreeSet::from([via.to_string()]);
    let mut stack = vec![via.to_string()];
    while let Some(u) = stack.pop() {
        for p in g.get(&u).into_iter().flatten() {
            if seen.insert(p.clone()) {
                stack.push(p.clone());
            }
        }
    }
    seen.into_iter().collect()
}

/// Cluster names an event asks to be spread in.
pub fn event_clusters(tags: &[Vec<String>]) -> Vec<String> {
    tags.iter().filter(|t| t.first().map(String::as_str) == Some(CLUSTER_TAG)).filter_map(|t| t.get(1).cloned()).collect()
}

/// Add `["C", cluster]` to an unsigned event's tags if missing.
pub fn tag_for_cluster(tags: &mut Vec<Vec<String>>, cluster: &str) {
    if !event_clusters(tags).iter().any(|c| c == cluster) {
        tags.push(vec![CLUSTER_TAG.into(), cluster.into()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_000_000;

    fn rep(url: &str) -> Report {
        Report {
            url: Some(url.into()),
            pubkey: format!("pk-{url}"),
            created_at: NOW - 10,
            load: Some(20),
            uses: Uses { accept: vec!["social".into(), "signaling".into()], refuse: vec![] },
            ..Default::default()
        }
    }

    fn q<'a>(use_: &'a str, country: Option<&'a str>, f: &'a HashMap<String, u64>) -> Query<'a> {
        Query { use_, country, now: NOW, frequency: f }
    }

    fn t(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn eligible_filters_by_use_load_age_and_country() {
        let f = HashMap::new();
        let rs = vec![
            rep("wss://ok/"),
            Report { load: Some(80), ..rep("wss://busy/") },
            Report { created_at: NOW - 601, ..rep("wss://old/") },
            Report { uses: Uses { accept: vec!["social".into()], refuse: vec!["signaling".into()] }, ..rep("wss://refuse/") },
            Report { accept_countries: vec!["JP".into()], ..rep("wss://jp/") },
            Report { load: None, ..rep("wss://noload/") },
        ];
        let urls = |c| {
            let mut v: Vec<String> = eligible(&rs, &q("signaling", Some(c), &f)).iter().map(|r| r.url.clone().unwrap()).collect();
            v.sort();
            v
        };
        assert_eq!(urls("US"), vec!["wss://ok/"]);
        assert_eq!(urls("JP"), vec!["wss://jp/", "wss://ok/"]);
    }

    #[test]
    fn eligible_keeps_only_newest_report_per_relay() {
        let f = HashMap::new();
        let rs = vec![
            Report { load: Some(90), created_at: NOW - 5, ..rep("wss://a/") },
            Report { load: Some(10), created_at: NOW - 50, ..rep("wss://a/") },
        ];
        assert!(eligible(&rs, &q("social", None, &f)).is_empty());
    }

    #[test]
    fn choose_relays_rendezvous() {
        let f = HashMap::new();
        let urls: Vec<String> = (0..12).map(|i| format!("wss://r{i}.example/")).collect();
        let rs: Vec<Report> = urls.iter().map(|u| rep(u)).collect();
        let pick = |ctx: &str, list: &[Report]| choose_relays(list, ctx, 3, &q("signaling", None, &f));
        assert_eq!(pick("room-1", &rs), pick("room-1", &rs));
        let mut used = BTreeSet::new();
        for i in 0..50 {
            used.extend(pick(&format!("room-{i}"), &rs));
        }
        assert!(used.len() >= 10);
        let gone = &urls[3];
        let rest: Vec<Report> = rs.iter().filter(|r| r.url.as_ref() != Some(gone)).cloned().collect();
        for i in 0..50 {
            let ctx = format!("room-{i}");
            let (before, after) = (pick(&ctx, &rs), pick(&ctx, &rest));
            let kept = before.iter().filter(|u| after.contains(u)).count();
            assert_eq!(kept, if before.contains(gone) { 2 } else { 3 });
        }
        assert_eq!(rendezvous_score("a", "wss://b/").len(), 64);
    }

    #[test]
    fn rendezvous_matches_js() {
        // node: createHash('sha256').update('room-1'+'wss://r.kojira.io/').digest('hex')
        assert_eq!(rendezvous_score("room-1", "wss://r.kojira.io/"), "9eda96390b9f253b7a6e666fcb16ced2e6547c0aa9ae3cd4543cf1deea083f7b");
    }

    fn with_peers(url: &str, peers: &[&str]) -> (String, Report) {
        let mut r = rep(url);
        r.clusters.insert("jp".into(), peers.iter().map(|s| s.to_string()).collect());
        (url.into(), r)
    }

    #[test]
    fn mutual_peers_needs_both_sides() {
        let m: HashMap<_, _> = [
            with_peers("wss://a/", &["wss://b/", "wss://c/", "wss://f/"]),
            with_peers("wss://b/", &["wss://a/"]),
            with_peers("wss://c/", &["wss://a/"]),
            with_peers("wss://f/", &[]),
        ]
        .into();
        assert_eq!(mutual_peers("wss://a/", "jp", &m), vec!["wss://b/", "wss://c/"]);
        assert!(mutual_peers("wss://f/", "jp", &m).is_empty());
        assert!(mutual_peers("wss://a/", "other", &m).is_empty());
    }

    #[test]
    fn cluster_members_two_peers_connected_to_via() {
        let m: HashMap<_, _> = [
            with_peers("wss://a/", &["wss://b/", "wss://c/", "wss://d/"]),
            with_peers("wss://b/", &["wss://a/", "wss://c/", "wss://e/"]),
            with_peers("wss://c/", &["wss://a/", "wss://b/", "wss://e/"]),
            with_peers("wss://d/", &["wss://a/"]),
            with_peers("wss://e/", &["wss://b/", "wss://c/"]),
            with_peers("wss://x/", &["wss://y/", "wss://z/"]),
            with_peers("wss://y/", &["wss://x/", "wss://z/"]),
            with_peers("wss://z/", &["wss://x/", "wss://y/"]),
        ]
        .into();
        assert_eq!(cluster_members("jp", &m, "wss://a/"), vec!["wss://a/", "wss://b/", "wss://c/", "wss://e/"]);
        assert_eq!(cluster_members("jp", &m, "wss://x/"), vec!["wss://x/", "wss://y/", "wss://z/"]);
        assert!(cluster_members("jp", &m, "wss://d/").is_empty());
    }

    #[test]
    fn cluster_tag_helpers() {
        let mut tags = vec![t(&["p", "x"])];
        tag_for_cluster(&mut tags, "jp");
        assert_eq!(event_clusters(&tags), vec!["jp"]);
        tag_for_cluster(&mut tags, "jp");
        assert_eq!(tags.len(), 2);
    }

    #[test]
    fn parse_report_tags() {
        let tags = vec![
            t(&["d", "wss://relay.example.com:443/?x=1#f"]),
            t(&["N", "1"]),
            t(&["load", "25"]),
            t(&["limit", "pubkey", "300", "180"]),
            t(&["limit", "bogus", "1", "1"]),
            t(&["U", "social"]),
            t(&["U", "!bulk"]),
            t(&["U", "nope"]),
            t(&["accept-country", "JP"]),
            t(&["accept-country", "jp"]),
            t(&["C", "jp-cluster"]),
            t(&["peer", "jp-cluster", "wss://x.kojira.io"]),
            t(&["peer", "other", "wss://y/"]),
        ];
        let r = parse_report("pk", 5, &tags);
        assert_eq!(r.url.as_deref(), Some("wss://relay.example.com/"));
        assert_eq!(r.load, Some(25));
        assert_eq!(r.limits, vec![Limit { scope: "pubkey".into(), events: 300, seconds: 180 }]);
        assert_eq!(r.uses, Uses { accept: vec!["social".into()], refuse: vec!["bulk".into()] });
        assert_eq!(r.accept_countries, vec!["JP"]);
        assert_eq!(r.nips, vec![1]);
        assert_eq!(r.clusters.len(), 1, "peer without C tag is dropped");
        assert!(r.clusters["jp-cluster"].contains("wss://x.kojira.io/"));
        assert_eq!(normalize_relay_url("https://x/"), None);
        assert_eq!(normalize_relay_url("wss://R.Kojira.IO:8443/a/../b").as_deref(), Some("wss://r.kojira.io:8443/b"));
    }

    fn ranked(v: &[(&str, u8)]) -> Vec<(String, u8)> {
        v.iter().map(|(u, l)| (u.to_string(), *l)).collect()
    }

    #[test]
    fn rank_by_load_orders_least_loaded_first() {
        let f = HashMap::new();
        let rs = vec![
            Report { load: Some(40), ..rep("wss://n/") },
            Report { load: Some(15), ..rep("wss://r/") },
            Report { load: Some(85), ..rep("wss://busy/") },
            Report { load: Some(25), ..rep("wss://x/") },
        ];
        let got: Vec<String> = rank_by_load(&rs, "ctx", &q("social", None, &f)).into_iter().map(|(u, _)| u).collect();
        assert_eq!(got, vec!["wss://r/", "wss://x/", "wss://n/"]);
    }

    #[test]
    fn reselect_hysteresis() {
        let first = reselect(&ranked(&[("a", 10), ("b", 20), ("c", 30), ("d", 40)]), &[], 3);
        assert_eq!(first, vec!["a", "b", "c"]);
        // d becomes slightly better than c: keep c (gap < 15)
        let r = ranked(&[("a", 10), ("b", 20), ("d", 25), ("c", 35)]);
        assert_eq!(reselect(&r, &first, 3), vec!["a", "b", "c"]);
        // gap reaches 15: swap
        let r = ranked(&[("a", 10), ("d", 20), ("b", 20), ("c", 35)]);
        assert_eq!(reselect(&r, &first, 3), vec!["a", "b", "d"]);
        // c becomes unusable (busy, so not ranked): promote d
        let r = ranked(&[("a", 10), ("b", 20), ("d", 60)]);
        assert_eq!(reselect(&r, &first, 3), vec!["a", "b", "d"]);
        // fewer relays than n
        assert_eq!(reselect(&ranked(&[("a", 10)]), &first, 3), vec!["a"]);
    }
}
