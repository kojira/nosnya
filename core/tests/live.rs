//! Live test against real relays. Run: cargo test --test live -- --ignored --nocapture
use std::sync::Arc;
use std::time::Duration;

use nosnya_core::engine::{Engine, Observer};

struct Print;
impl Observer for Print {
    fn changed(&self) {}
}

#[test]
#[ignore]
fn live_cluster_and_chat() {
    let dir = std::env::temp_dir().join(format!("nosnya-live-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.set_observer(Arc::new(Print));
    e.clone().start();
    std::thread::sleep(Duration::from_secs(25));
    let c = e.cluster_info();
    println!("cluster: {} using_cluster={}", c.status, c.using_cluster);
    for r in &c.relays {
        println!("  {} {} {:?}ms load={:?} {} {}", r.url, r.state, r.connect_ms, r.load, r.role, r.note);
    }
    let chans = e.channels(0, 10);
    println!("channels: {} (index {})", chans.len(), e.channel_count());
    for ch in &chans {
        println!("  {} [{}] {} {}: {}", ch.name, ch.recent_count, ch.last_at, ch.last_author, ch.last_content.chars().take(40).collect::<String>());
    }
    assert!(!chans.is_empty(), "no channels received");
    let first = &chans[0];
    e.open_channel(first.id.clone());
    std::thread::sleep(Duration::from_secs(5));
    let msgs = e.messages(first.id.clone(), 10, None);
    for m in &msgs {
        println!("    {} {}: {}", m.created_at, m.author, m.content.chars().take(50).collect::<String>());
    }
    assert!(!msgs.is_empty());

    // older channels: keep asking relays until they run out or we have many
    let before = e.channel_count();
    for _ in 0..5 {
        e.clone().load_older_channels();
        std::thread::sleep(Duration::from_secs(6));
    }
    let after = e.channel_count();
    let oldest = e.channels(after - 1, 1);
    println!("channel index {before} -> {after}, oldest activity {:?}", oldest.first().map(|c| (c.name.clone(), c.last_at)));
    assert!(after > before);

    // older messages of the busiest channel
    let id = first.id.clone();
    let m0 = e.messages(id.clone(), 500, None);
    let oldest_t = m0.first().unwrap().created_at;
    for _ in 0..3 {
        let o = e.messages(id.clone(), 1, None).len();
        let _ = o;
        let t = e.messages(id.clone(), 100_000, None).first().unwrap().created_at;
        e.clone().load_older_messages(id.clone(), t);
        std::thread::sleep(Duration::from_secs(5));
    }
    let m1 = e.messages(id.clone(), 100_000, None);
    println!("messages {} (oldest {}) -> {} (oldest {})", m0.len(), oldest_t, m1.len(), m1.first().unwrap().created_at);
    // page back with `before` covers everything without gaps
    let mut seen = 0;
    let mut cursor = None;
    loop {
        let page = e.messages(id.clone(), 50, cursor);
        if page.is_empty() { break; }
        seen += page.len();
        cursor = Some(page.first().unwrap().created_at);
    }
    println!("paged back {seen} of {}", m1.len());
}

#[test]
#[ignore]
fn live_reactions_and_segments() {
    let dir = std::env::temp_dir().join(format!("nosnya-rx-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.set_observer(Arc::new(Print));
    e.configure_cluster(false);
    e.clone().start();
    std::thread::sleep(Duration::from_secs(10));
    let mut total_rx = 0;
    let mut emoji = 0;
    let mut images = 0;
    for ch in e.channels(0, 8) {
        e.open_channel(ch.id.clone());
        std::thread::sleep(Duration::from_secs(4));
        let msgs = e.messages(ch.id.clone(), 200, None);
        let rx: u32 = msgs.iter().flat_map(|m| m.reactions.iter()).map(|r| r.count).sum();
        total_rx += rx;
        for m in &msgs {
            for s in &m.segments {
                match s {
                    nosnya_core::content::Segment::Emoji { .. } => emoji += 1,
                    nosnya_core::content::Segment::Image { .. } => images += 1,
                    _ => {}
                }
            }
        }
        println!("{} msgs={} reactions={rx}", ch.name, msgs.len());
        e.close_channel(ch.id);
    }
    println!("total reactions {total_rx}, emoji {emoji}, images {images}");
    assert!(total_rx > 0);
}

#[test]
#[ignore]
fn live_notifications_readonly() {
    let dir = std::env::temp_dir().join(format!("nosnya-nt-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.configure_cluster(false);
    e.clone().start();
    e.login_readonly("npub1k0jrarx8um0lyw3nmysn50539ky4k8p7gfgzgrsvn8d7lccx3d0s38dczd".into()).unwrap();
    e.open_feed("notifications".into());
    std::thread::sleep(Duration::from_secs(12));
    let rows = e.feed("notifications".into(), 100, None);
    println!("notifications {} version {}", rows.len(), e.feed_version("notifications".into()));
    for r in rows.iter().rev().take(10) {
        println!("  k{} {} target={:?} {}", r.kind, r.author, r.target.as_deref().map(|t| &t[..8]), r.content.chars().take(20).collect::<String>());
    }
    assert!(!rows.is_empty());
    std::thread::sleep(Duration::from_secs(5));
    let rows = e.feed("notifications".into(), 100, None);
    let with = rows.iter().filter(|r| r.kind == 7 && r.target_content.is_some()).count();
    let total = rows.iter().filter(|r| r.kind == 7).count();
    println!("reactions with target text: {with}/{total} version {}", e.feed_version("notifications".into()));
    for r in rows.iter().filter(|r| r.kind == 7).take(3) {
        println!("  target={:?} text={:?}", r.target.as_deref().map(|t| &t[..8]), r.target_content);
    }
}

#[test]
#[ignore]
fn live_ogp() {
    let dir = std::env::temp_dir().join(format!("nosnya-og-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    for u in ["https://github.com/kojira/nosnya", "https://news.yahoo.co.jp/", "https://www.youtube.com/watch?v=dQw4w9WgXcQ", "https://nostter.app/"] {
        assert!(e.link_preview(u.into()).is_none());
    }
    std::thread::sleep(Duration::from_secs(8));
    for u in ["https://github.com/kojira/nosnya", "https://news.yahoo.co.jp/", "https://www.youtube.com/watch?v=dQw4w9WgXcQ", "https://nostter.app/"] {
        let p = e.link_preview(u.into());
        println!("{u}: {:?}", p.as_ref().map(|p| (&p.title, &p.site, p.image.as_deref().map(|i| &i[..i.len().min(60)]))));
    }
}

#[test]
#[ignore]
fn live_search() {
    let dir = std::env::temp_dir().join(format!("nosnya-sr-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    let t = e.search("ラーメン".into(), "notes".into(), None);
    let p = e.search("kojira".into(), "people".into(), None);
    let kj = "npub1k0jrarx8um0lyw3nmysn50539ky4k8p7gfgzgrsvn8d7lccx3d0s38dczd";
    let a = e.search("nostr".into(), "notes".into(), Some(kj.into()));
    std::thread::sleep(Duration::from_secs(12));
    let n = e.search_notes(t);
    println!("notes: {} done={}", n.items.len(), n.done);
    for r in n.items.iter().take(3) { println!("  {} {}", r.author, r.content.chars().take(40).collect::<String>()); }
    let pe = e.search_people(p);
    println!("people: {} done={}", pe.items.len(), pe.done);
    for r in pe.items.iter().take(5) { println!("  {} {}", r.name, r.nip05); }
    let an = e.search_notes(a);
    println!("kojira's notes with 'nostr': {}", an.items.len());
    assert!(an.items.iter().all(|r| r.pubkey == "b3e43e8cc7e6dff23a33d9213a3e912d895b1c3e4250240e0c99dbefe3068b5f"));
    assert!(!n.items.is_empty() && !pe.items.is_empty());
}

#[test]
#[ignore]
fn live_search_paging() {
    let dir = std::env::temp_dir().join(format!("nosnya-sp-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    let t = e.search("ラーメン".into(), "notes".into(), None);
    let mut last = 0;
    for page in 0..4 {
        for _ in 0..60 {
            if e.search_notes(t).done { break; }
            std::thread::sleep(Duration::from_millis(250));
        }
        let r = e.search_notes(t);
        let oldest = r.items.last().map(|x| x.created_at).unwrap_or(0);
        println!("page {page}: {} results, oldest {oldest}, exhausted={}", r.items.len(), r.exhausted);
        assert!(r.items.len() >= last);
        last = r.items.len();
        if !e.search_more(t) { break; }
    }
    assert!(last > 150, "paging brought more results");
}

#[test]
#[ignore]
fn live_custom_emoji() {
    let dir = std::env::temp_dir().join(format!("nosnya-em-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.configure_cluster(false);
    e.clone().start();
    e.login_readonly("npub1k0jrarx8um0lyw3nmysn50539ky4k8p7gfgzgrsvn8d7lccx3d0s38dczd".into()).unwrap();
    let mut n = 0;
    for _ in 0..30 {
        std::thread::sleep(Duration::from_secs(1));
        n = e.my_emojis().len();
        if n > 50 { break; }
    }
    let em = e.my_emojis();
    let sets: std::collections::BTreeSet<_> = em.iter().map(|x| x.set.clone()).collect();
    println!("emojis {n}, sets {}: {:?}", sets.len(), sets.iter().take(5).collect::<Vec<_>>());
    for x in em.iter().take(3) { println!("  :{}: {}", x.shortcode, x.url); }
    assert!(n > 0);
}

#[test]
#[ignore]
fn live_channel_search() {
    let dir = std::env::temp_dir().join(format!("nosra-chs-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.configure_cluster(false);
    e.clone().start();
    std::thread::sleep(Duration::from_secs(10));
    let before = e.search_channels("麻雀".into(), 50);
    std::thread::sleep(Duration::from_secs(10));
    let after = e.search_channels("麻雀".into(), 50);
    println!("麻雀: {} -> {}", before.len(), after.len());
    for c in after.iter().take(5) { println!("  {} | {}", c.name, c.about.chars().take(30).collect::<String>()); }
    assert!(!after.is_empty());
    assert!(after.iter().all(|c| c.name.contains("麻雀") || c.about.contains("麻雀")));
    // cost of a search over the whole index (called on change ticks)
    for _ in 0..3 { e.clone().load_older_channels(); std::thread::sleep(Duration::from_secs(5)); }
    let t = std::time::Instant::now();
    for _ in 0..10 { e.search_channels("ス".into(), 200); }
    println!("index {} channels, search {:?}/call", e.channel_count(), t.elapsed() / 10);
}

#[test]
#[ignore]
fn live_nip65_give_up() {
    let dir = std::env::temp_dir().join(format!("nosra-gu-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.configure_cluster(false);
    e.clone().start();
    e.login_readonly("npub1k0jrarx8um0lyw3nmysn50539ky4k8p7gfgzgrsvn8d7lccx3d0s38dczd".into()).unwrap();
    std::thread::sleep(Duration::from_secs(40));
    let info = e.cluster_info();
    let mut by: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    for r in &info.relays { by.entry(r.state.clone()).or_default().push(format!("{} {}", r.url, r.note.chars().take(50).collect::<String>())); }
    println!("{}", info.status);
    for (k, v) in &by { println!("{k}: {}", v.len()); if k != "connected" { for x in v { println!("   {x}"); } } }
}

#[test]
#[ignore]
fn live_profile_extra_fields() {
    let dir = std::env::temp_dir().join(format!("nosra-pf-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.configure_cluster(false);
    e.clone().start();
    let kj = "b3e43e8cc7e6dff23a33d9213a3e912d895b1c3e4250240e0c99dbefe3068b5f".to_string();
    e.open_profile(kj.clone());
    std::thread::sleep(Duration::from_secs(6));
    let p = e.profile(kj.clone());
    println!("event {:?}", p.event_id);
    for f in &p.extra { println!("  {} = {}", f.key, f.value.chars().take(60).collect::<String>()); }
    assert!(p.event_id.is_some());
    let j = e.event_json(p.event_id.unwrap()).unwrap();
    assert!(j.contains("\"kind\": 0"));
}

#[test]
#[ignore]
fn live_naddr() {
    let dir = std::env::temp_dir().join(format!("nosra-na-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.configure_cluster(false);
    e.clone().start();
    std::thread::sleep(Duration::from_secs(3));
    let args = (30078u32, "21ac29561b5de90cdc21995fc0707525cd78c8a52d87721ab681d3d609d1e2df".to_string(), "sfx-song/party-chaos-jingle".to_string());
    assert!(e.addressable(args.0, args.1.clone(), args.2.clone(), vec![]).is_none());
    let mut got = None;
    for _ in 0..40 {
        got = e.addressable(args.0, args.1.clone(), args.2.clone(), vec![]);
        if got.is_some() { break; }
        std::thread::sleep(Duration::from_millis(250));
    }
    let a = got.expect("fetched");
    println!("{} / {} / {} / {}", a.kind, a.author, a.title, a.summary);
    assert_eq!(a.title, "わっしょいバカ騒ぎ！");
}

#[test]
#[ignore]
fn live_categories() {
    let dir = std::env::temp_dir().join(format!("nosra-cat-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.configure_cluster(false);
    e.clone().start();
    e.login_readonly("npub1k0jrarx8um0lyw3nmysn50539ky4k8p7gfgzgrsvn8d7lccx3d0s38dczd".into()).unwrap();
    std::thread::sleep(Duration::from_secs(12));
    let cats = e.channel_categories();
    println!("{:?}", cats.iter().map(|c| format!("{}:{}", c.name, c.count)).collect::<Vec<_>>());
    assert!(cats.iter().any(|c| c.name == "技術・開発" && c.count > 10));
    let t = e.channels_in_category("雑談".into(), false);
    std::thread::sleep(Duration::from_secs(5));
    let t = if t.iter().all(|r| r.name.starts_with('#')) { e.channels_in_category("雑談".into(), false) } else { t };
    println!("雑談: {:?}", t.iter().map(|r| r.name.clone()).collect::<Vec<_>>());
    assert!(t.iter().all(|r| !r.nsfw));
    assert!(e.channels_in_category("成人向け".into(), false).is_empty());
    assert!(e.channels_in_category("成人向け".into(), true).len() > 50);
    let joined = e.joined_channels();
    println!("joined {}: {:?}", joined.len(), joined.iter().take(5).map(|r| r.name.clone()).collect::<Vec<_>>());
    assert!(joined.len() >= 10);
    // the global list never contains blocked channels and marks adult ones
    let all = e.channels(0, 2000);
    println!("all {} nsfw {}", all.len(), all.iter().filter(|r| r.nsfw).count());
}

#[test]
#[ignore]
fn live_new_channels() {
    let dir = std::env::temp_dir().join(format!("nosra-new-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.configure_cluster(false);
    e.clone().start();
    std::thread::sleep(Duration::from_secs(4));
    let _ = e.new_channels(30, 50, false);
    std::thread::sleep(Duration::from_secs(8));
    let v = e.new_channels(30, 50, false);
    println!("new in 30 days: {}", v.len());
    for r in v.iter().take(8) { println!("  {} nsfw={} cat={:?}", r.name, r.nsfw, r.category); }
    assert!(v.iter().all(|r| !r.nsfw));
}

#[test]
#[ignore]
fn live_lnurl_zap_invoice() {
    // fetch only: creates an invoice, pays nothing
    let ep = nosnya_core::zap::pay_endpoint("kojira@walletofsatoshi.com").unwrap();
    println!("allowsNostr={} nostrPubkey={:?} min={} max={}", ep.allows_nostr, ep.nostr_pubkey, ep.min_msat, ep.max_msat);
    assert!(ep.allows_nostr);
    use nostr::prelude::*;
    let k = Keys::generate();
    let to = "b3e43e8cc7e6dff23a33d9213a3e912d895b1c3e4250240e0c99dbefe3068b5f";
    let zr = nosnya_core::zap::zap_request(to, None, 21_000, "test", &["wss://yabu.me".into()], &ep.lnurl).unwrap().finalize(&k).unwrap();
    let inv = nosnya_core::zap::fetch_invoice(&ep, 21_000, Some(&zr.as_json()), "").unwrap();
    println!("invoice {}…", &inv[..30]);
    assert_eq!(nosnya_core::zap::bolt11_msat(&inv), Some(21_000));
}

#[test]
#[ignore]
fn live_reply_with_root_only_shows_parent() {
    let dir = std::env::temp_dir().join(format!("nosra-rp-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.configure_cluster(false);
    e.clone().start();
    // the reply (root-only e tag, as nosnya wrote before) and the note it answers
    let feed = "user:b3e43e8cc7e6dff23a33d9213a3e912d895b1c3e4250240e0c99dbefe3068b5f".to_string();
    e.login_readonly("npub1k0jrarx8um0lyw3nmysn50539ky4k8p7gfgzgrsvn8d7lccx3d0s38dczd".into()).unwrap();
    std::thread::sleep(Duration::from_secs(4));
    e.open_feed(feed.clone());
    let _ = e.clone().load_older_feed(feed.clone(), 1796830000);
    std::thread::sleep(Duration::from_secs(10));
    let _ = e.feed(feed.clone(), 300, None);
    std::thread::sleep(Duration::from_secs(4));
    let rows = e.feed(feed, 300, None);
    println!("rows {}", rows.len());
    let r = rows.iter().find(|r| r.content.contains("よく見つけた")).expect("reply in feed");
    println!("target {:?} content {:?}", r.target, r.target_content);
    assert_eq!(r.target.as_deref(), Some("d5a1c10eeeb66cb8689f495e8ded08f0d670748a4b83af39cf4b9ebaadaf8b02"));
    assert!(r.target_content.as_deref().unwrap_or("").contains("えろいの"));
}

#[test]
#[ignore]
fn live_reposts_debug() {
    let dir = std::env::temp_dir().join(format!("nosra-rpd-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.configure_cluster(false);
    e.clone().start();
    e.open_feed("global".into());
    std::thread::sleep(Duration::from_secs(10));
    let rows = e.feed("global".into(), 300, None);
    let reposts: Vec<_> = rows.iter().filter(|r| r.kind == 6).collect();
    println!("rows {} reposts {}", rows.len(), reposts.len());
    for r in reposts.iter().take(5) {
        println!("  {} target {:?} content {:?}", r.author, r.target, r.target_content.as_deref().map(|s| s.chars().take(40).collect::<String>()));
    }
    // live-arrived reposts must still be there when the feed is read again
    let first = rows.iter().map(|r| r.created_at).min().unwrap_or(0);
    let ids: Vec<String> = reposts.iter().map(|r| r.id.clone()).collect();
    std::thread::sleep(Duration::from_secs(20));
    let again = e.feed_after("global".into(), first.saturating_sub(1), 2000);
    let missing: Vec<&String> = ids.iter().filter(|id| !again.iter().any(|r| &r.id == *id)).collect();
    println!("again {} missing reposts {}", again.len(), missing.len());
    let empty: Vec<_> = again.iter().filter(|r| r.kind == 6 && r.target_content.is_none()).map(|r| (r.author.clone(), r.target.clone())).collect();
    println!("reposts without target text {:?}", empty);
}

#[test]
#[ignore]
fn live_home_reposts_debug() {
    let dir = std::env::temp_dir().join(format!("nosra-hrp-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.configure_cluster(false);
    e.clone().start();
    e.login_readonly("npub1k0jrarx8um0lyw3nmysn50539ky4k8p7gfgzgrsvn8d7lccx3d0s38dczd".into()).unwrap();
    std::thread::sleep(Duration::from_secs(6));
    e.open_feed("home".into());
    std::thread::sleep(Duration::from_secs(12));
    let a = e.feed("home".into(), 300, None);
    let first = a.iter().map(|r| r.created_at).min().unwrap_or(0);
    let b = e.feed_after("home".into(), first.saturating_sub(1), 2000);
    let ra: Vec<_> = a.iter().filter(|r| r.kind == 6).map(|r| r.id.clone()).collect();
    let rb: Vec<_> = b.iter().filter(|r| r.kind == 6).map(|r| r.id.clone()).collect();
    println!("feed {} (reposts {}), feed_after {} (reposts {})", a.len(), ra.len(), b.len(), rb.len());
    for r in b.iter().filter(|r| r.kind == 6 && !ra.contains(&r.id)) {
        println!("  only in feed_after: {} {} {}", r.author, r.created_at, r.id);
    }
}
