use super::collect::Pace;
use super::count::{count, date, day_number, Counts};
use super::records::{key, reduce, Key, Stream};
use super::*;
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

/// 2027-01-15 08:00 UTC, a Friday.
const NOW: u64 = 1_800_000_000;
const DAY: u64 = 86_400;

fn utc(at: u64) -> (i64, u8) {
    ((at / DAY) as i64, (at % DAY / 3600) as u8)
}

fn hex(k: &Keys) -> String {
    k.public_key().to_hex()
}

fn event(k: &Keys, kind: u16, text: &str, tags: &[&[&str]], at: u64) -> Event {
    let tags = tags.iter().map(|t| Tag::parse(t.iter().copied()).unwrap());
    EventBuilder::new(Kind::from(kind), text).tags(tags).custom_created_at(Timestamp::from(at)).finalize(k).unwrap()
}

fn temp() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("nosnya-stats-{}", hex(&Keys::generate())))
}

struct Sheet {
    dir: std::path::PathBuf,
    me: Keys,
    book: Book,
}

impl Sheet {
    fn new() -> Self {
        let (dir, me) = (temp(), Keys::generate());
        let book = Book::open(&dir, &hex(&me));
        Self { dir, me, book }
    }
    fn add(&mut self, e: &Event) {
        self.book.add(reduce(e, &hex(&self.me), &|_| None).into_iter().collect());
    }
    /// An event of ours; returns its id.
    fn mine(&mut self, kind: u16, text: &str, tags: &[&[&str]], at: u64) -> String {
        let e = event(&self.me, kind, text, tags, at);
        self.add(&e);
        e.id.to_hex()
    }
    fn count(&self, period: StatsPeriod) -> Counts {
        count(&self.book, period, NOW, &utc, &|_| false)
    }
    fn people(&self) -> Vec<(String, u32, u32)> {
        self.count(StatsPeriod::Month).people.into_iter().map(|p| (hex::encode(p.0), p.1, p.2)).collect()
    }
    fn posts(&self) -> u32 {
        self.count(StatsPeriod::Month).bars.iter().map(|b| b.count).sum()
    }
}

#[test]
fn a_reply_counts_only_for_the_author_answered() {
    let mut s = Sheet::new();
    let (a, b) = (hex(&Keys::generate()), hex(&Keys::generate()));
    let me = hex(&s.me);
    let (root, parent) = ("1".repeat(64), "2".repeat(64));
    // named in the tag, though others are mentioned too
    s.mine(1, "", &[&["e", &root, "", "root", &b], &["e", &parent, "", "reply", &a], &["p", &b], &["p", &a]], NOW - 10);
    // the only one mentioned
    s.mine(1, "", &[&["e", &parent, "", "reply"], &["p", &a]], NOW - 11);
    // several mentioned: not known until looked up
    let unknown = "3".repeat(64);
    s.mine(1, "", &[&["e", &unknown, "", "reply"], &["p", &b], &["p", &a]], NOW - 12);
    assert_eq!(s.people(), [(a.clone(), 2, 0)]);
    assert_eq!(s.book.unknown_authors(), [key(&unknown).unwrap()]);
    s.book.set_author(key(&unknown).unwrap(), key(&a));
    assert!(s.book.unknown_authors().is_empty());
    assert_eq!(s.people(), [(a.clone(), 3, 0)]);
    // to ourselves: nobody
    let own = s.mine(1, "", &[], NOW - 20);
    s.mine(1, "", &[&["e", &own, "", "reply"], &["p", &a]], NOW - 13);
    assert_eq!(s.people(), [(a, 3, 0)]);

    // someone answers a third person and mentions us; then answers us
    let c = Keys::generate();
    s.add(&event(&c, 1, "", &[&["e", &parent, "", "reply", &b], &["p", &b], &["p", &me]], NOW - 9));
    s.add(&event(&c, 1, "", &[&["p", &me]], NOW - 8));
    assert_eq!(s.people().len(), 1);
    s.add(&event(&c, 1, "", &[&["e", &own, "", "reply"], &["p", &b], &["p", &me]], NOW - 7));
    assert_eq!(s.people()[1], (hex(&c), 0, 1));
}

#[test]
fn an_unmarked_event_beside_the_root_is_the_one_answered() {
    let mut s = Sheet::new();
    let (bot, me) = (Keys::generate(), hex(&s.me));
    let root = s.mine(1, "", &[], NOW - 100);
    let later = s.mine(1, "", &[], NOW - 90);
    let p: &[&str] = &["p", &me];
    let replies = |s: &Sheet| {
        let mut all: Vec<_> = s.count(StatsPeriod::Month).popular.iter().map(|p| (hex::encode(p.id), p.response.replies)).collect();
        all.sort();
        all
    };
    s.add(&event(&bot, 1, "", &[&["e", &root, "", "root"], &["e", &later], p], NOW - 80));
    assert_eq!(replies(&s), [(later.clone(), 1)]);
    // the last one; the root given twice is still the root
    s.add(&event(&Keys::generate(), 1, "", &[&["e", &root, "", "root"], &["e", &"7".repeat(64)], &["e", &later, ""], &["e", &root], p], NOW - 79));
    assert_eq!(replies(&s), [(later.clone(), 2)]);
    s.add(&event(&bot, 1, "", &[&["e", &root, "", "root"], &["e", &root], p], NOW - 78));
    let mut want = [(later.clone(), 2), (root.clone(), 1)];
    want.sort();
    assert_eq!(replies(&s), want);
    // a mark for the answer decides
    s.add(&event(&Keys::generate(), 1, "", &[&["e", &root, "", "root"], &["e", &later, "", "reply"], &["e", &"7".repeat(64)], p], NOW - 77));
    // in a channel the root is the channel
    let message = s.mine(42, "", &[&["e", &"c".repeat(64), "", "root"]], NOW - 70);
    s.add(&event(&bot, 42, "", &[&["e", &"c".repeat(64), "", "root"], &["e", &message], p], NOW - 60));
    let mut want = [(later, 3), (root, 1), (message, 1)];
    want.sort();
    assert_eq!(replies(&s), want);
}

#[test]
fn popular_posts_count_people_not_events() {
    let mut s = Sheet::new();
    let (bot, wallet, me) = (Keys::generate(), Keys::generate(), hex(&s.me));
    let called = s.mine(1, "", &[], NOW - 1000);
    let liked = s.mine(1, "", &[], NOW - 999);
    for i in 0..224 {
        s.add(&event(&bot, 1, &i.to_string(), &[&["e", &called, "", "root"], &["p", &me]], NOW - 900 + i));
    }
    s.add(&event(&bot, 7, "+", &[&["e", &called], &["p", &me]], NOW - 50));
    s.add(&event(&bot, 7, "🎉", &[&["e", &called], &["p", &me]], NOW - 49));
    // a repost and a quote are shown as one number
    s.add(&event(&bot, 6, "", &[&["e", &called], &["p", &me]], NOW - 48));
    s.add(&event(&bot, 1, "", &[&["q", &called, "", &me], &["p", &me]], NOW - 47));
    for i in 0..4 {
        s.add(&event(&Keys::generate(), 7, "+", &[&["e", &liked], &["p", &me]], NOW - 40 + i));
    }
    let of = |s: &Sheet| s.count(StatsPeriod::Month).popular.into_iter().map(|p| (hex::encode(p.id), p.response)).collect::<Vec<_>>();
    use super::count::Response;
    let want = [
        (liked, Response { reactions: 4, replies: 0, reposts: 0, zaps: 0 }),
        (called.clone(), Response { reactions: 1, replies: 1, reposts: 1, zaps: 0 }),
    ];
    assert_eq!(of(&s), want);
    // contact is still counted by event
    assert_eq!(s.people()[0], (hex(&bot), 0, 228));
    // Zaps of one person are one, anonymous ones each count
    for n in 1..4 {
        s.add(&zap(&bot, &wallet, &me, &called, n, NOW - 30));
    }
    for n in 4..6 {
        let anonymous = event(&Keys::generate(), 9734, "", &[&["p", &me], &["e", &called], &["anon"]], NOW).as_json();
        s.add(&receipt(&wallet, &anonymous, &me, &called, n, NOW - 29));
    }
    assert_eq!(of(&s)[0], (called, Response { reactions: 1, replies: 1, reposts: 1, zaps: 3 }));
}

#[test]
fn records_of_an_older_version_are_collected_again() {
    use sha2::{Digest, Sha256};
    let me = Keys::generate();
    let e = engine(&me);
    let events: Vec<Event> = (0..30).map(|i| event(&me, 1, &i.to_string(), &[], NOW - 5000 - i)).collect();
    let r = Mock::new(&e, events, Rules { cap: 500, ..Default::default() });
    connect(&e, &[&r]);
    assert_eq!(total(&collect(&e, StatsPeriod::Month, NOW)), 30);
    let close = || {
        e.stop_own_stats();
        until("saved", || e.stats.book.lock().unwrap().is_none());
    };
    close();
    // whole, but of the first version
    let path = records::dir(Path::new(&e.data_dir)).join(hex(&me));
    let mut old = std::fs::read(&path).unwrap();
    old.truncate(old.len() - 32);
    old[..8].copy_from_slice(b"nsstats1");
    let sum = Sha256::digest(&old);
    old.extend_from_slice(&sum);
    std::fs::write(&path, old).unwrap();
    r.asked();
    assert_eq!(total(&collect(&e, StatsPeriod::Month, NOW)), 30);
    let reqs = std::mem::take(&mut *r.reqs.lock().unwrap());
    assert!(reqs.iter().any(|f| f.get("authors").is_some() && f["since"].as_u64().unwrap() < NOW - 29 * DAY), "from the start: {reqs:?}");
    close();
    assert_eq!(&std::fs::read(&path).unwrap()[..8], b"nsstats2");
}

#[test]
fn channel_messages_are_not_replies_to_the_channel() {
    let mut s = Sheet::new();
    let (a, channel, other) = (hex(&Keys::generate()), "c".repeat(64), "d".repeat(64));
    s.mine(42, "", &[&["e", &channel, "", "root"], &["p", &a]], NOW - 10);
    assert!(s.people().is_empty());
    s.mine(42, "", &[&["e", &channel, "", "root"], &["e", &"4".repeat(64), "", "reply"], &["p", &a]], NOW - 11);
    s.mine(42, "", &[&["e", &other, "", "root"]], NOW - 12);
    assert_eq!(s.people(), [(a, 1, 0)]);
    assert_eq!(s.count(StatsPeriod::Month).channels, [(key(&channel).unwrap(), 2), (key(&other).unwrap(), 1)]);
}

#[test]
fn all_kinds_of_contact_add_up_both_ways() {
    let mut s = Sheet::new();
    let them = Keys::generate();
    let (a, me, x) = (hex(&them), hex(&s.me), "5".repeat(64));
    s.mine(7, "+", &[&["e", &x], &["p", &a]], NOW - 1);
    s.mine(6, "", &[&["e", &x], &["p", &a]], NOW - 2);
    s.mine(1, "", &[&["q", &x, "", &a]], NOW - 3);
    let post = s.mine(1, "", &[], NOW - 100);
    let on: &[&[&str]] = &[&["e", &post], &["p", &me]];
    s.add(&event(&them, 7, "+", on, NOW - 5));
    s.add(&event(&them, 6, "", on, NOW - 6));
    s.add(&event(&them, 1, "", &[&["q", &post, "", &me], &["p", &me]], NOW - 7));
    // our own reaction to our post
    s.mine(7, "+", on, NOW - 8);
    let c = s.count(StatsPeriod::Month);
    assert_eq!(s.people(), [(a.clone(), 3, 3)]);
    assert_eq!(c.popular.len(), 1);
    assert_eq!((c.popular[0].id, c.popular[0].response.clone()), (key(&post).unwrap(), super::count::Response { reactions: 1, replies: 0, reposts: 1, zaps: 0 }));
    // muted: gone from people, reactions and responses
    let muted = count(&s.book, StatsPeriod::Month, NOW, &utc, &|k| hex::encode(k) == a);
    assert!(muted.people.is_empty() && muted.popular.is_empty() && muted.received.is_empty());
    assert_eq!(muted.used.len(), 1);
}

#[test]
fn deleted_and_repeated_events_do_not_count() {
    let mut s = Sheet::new();
    let them = Keys::generate();
    let me = hex(&s.me);
    let (gone, kept) = (s.mine(1, "a", &[], NOW - 100), event(&s.me, 1, "b", &[], NOW - 99));
    s.add(&kept);
    s.add(&kept);
    let r = event(&them, 7, "+", &[&["e", &kept.id.to_hex()], &["p", &me]], NOW - 50);
    s.add(&r);
    assert_eq!(s.posts(), 2);
    // someone else cannot delete ours
    s.add(&event(&them, 5, "", &[&["e", &gone], &["p", &me]], NOW - 40));
    assert_eq!(s.posts(), 2);
    s.mine(5, "", &[&["e", &gone]], NOW - 40);
    assert_eq!(s.posts(), 1);
    assert_eq!(s.people().len(), 1);
    s.add(&event(&them, 5, "", &[&["e", &r.id.to_hex()], &["p", &me]], NOW - 30));
    assert!(s.people().is_empty() && s.count(StatsPeriod::Month).popular.is_empty());
}

#[test]
fn works_count_once_and_other_app_data_never() {
    let mut s = Sheet::new();
    let me = hex(&s.me);
    let song = r#"{"tracks":[{"steps":[[440,1]]}]}"#;
    s.mine(30023, "v1", &[&["d", "a"]], NOW - 100);
    let newest = s.mine(30023, "v2", &[&["d", "a"]], NOW - 90);
    s.mine(31892, "", &[&["d", "pic"]], NOW - 80);
    s.mine(1068, "?", &[], NOW - 70);
    s.mine(30078, song, &[&["d", "sfx-song/x"]], NOW - 60);
    s.mine(30078, "{}", &[&["d", "settings"]], NOW - 50);
    s.mine(6, "", &[&["e", &"1".repeat(64)]], NOW - 40);
    assert_eq!(s.posts(), 4);
    let c = Keys::generate();
    let a = format!("30023:{me}:a");
    s.add(&event(&c, 7, "+", &[&["a", &a], &["p", &me]], NOW - 30));
    let p = &s.count(StatsPeriod::Month).popular[0];
    assert_eq!((hex::encode(p.id), p.at, p.identifier.as_deref()), (newest, NOW - 100, Some("a")));
    // withdrawn, and deleted by address
    s.mine(30078, r#"{"tracks":[]}"#, &[&["d", "sfx-song/x"]], NOW - 20);
    s.mine(5, "", &[&["a", &a]], NOW - 20);
    assert_eq!(s.posts(), 2);
}

fn zap(from: &Keys, wallet: &Keys, to: &str, post: &str, n: u32, at: u64) -> Event {
    let request = event(from, 9734, "", &[&["p", to], &["e", post]], at).as_json();
    receipt(wallet, &request, to, post, n, at)
}

fn receipt(wallet: &Keys, request: &str, to: &str, post: &str, n: u32, at: u64) -> Event {
    let invoice = format!("lnbc10u1{}", "q".repeat(n as usize + 1));
    event(wallet, 9735, "", &[&["p", to], &["e", post], &["bolt11", &invoice], &["description", request]], at)
}

#[test]
fn only_zaps_that_check_out_count_and_each_invoice_once() {
    let mut s = Sheet::new();
    let (a, wallet, me) = (Keys::generate(), Keys::generate(), hex(&s.me));
    let post = s.mine(1, "", &[], NOW - 100);
    s.add(&zap(&a, &wallet, &me, &post, 1, NOW - 50));
    s.add(&zap(&a, &wallet, &me, &post, 1, NOW - 49)); // the same invoice
    s.add(&zap(&a, &wallet, &me, &post, 2, NOW - 48));
    // signed by nobody
    let mut fake: serde_json::Value = serde_json::from_str(&event(&a, 9734, "", &[&["p", &me], &["e", &post]], NOW).as_json()).unwrap();
    fake["content"] = "changed".into();
    s.add(&receipt(&wallet, &fake.to_string(), &me, &post, 3, NOW - 47));
    // to somebody else, only passing by
    s.add(&zap(&a, &wallet, &hex(&wallet), &post, 4, NOW - 46));
    // anonymous: for the post, for nobody in the list
    let anonymous = event(&Keys::generate(), 9734, "", &[&["p", &me], &["e", &post], &["anon"]], NOW).as_json();
    s.add(&receipt(&wallet, &anonymous, &me, &post, 5, NOW - 45));
    let b = hex(&Keys::generate());
    s.add(&zap(&s.me.clone(), &wallet, &b, &"6".repeat(64), 6, NOW - 44));
    let mut want = vec![(hex(&a), 0, 2), (b, 1, 0)];
    want.sort_by_key(|p| std::cmp::Reverse(p.1 + p.2));
    assert_eq!(s.people(), want);
    assert_eq!(s.count(StatsPeriod::Month).popular[0].response.zaps, 2, "one person and one unknown");
}

#[test]
fn reactions_are_grouped_like_the_chips() {
    let mut s = Sheet::new();
    let a = hex(&Keys::generate());
    let on = |emoji: Option<&str>| {
        let mut t = vec![vec!["e".to_string(), "1".repeat(64)], vec!["p".to_string(), a.clone()]];
        if let Some(u) = emoji { t.push(vec!["emoji".into(), "cat".into(), u.into()]); }
        t
    };
    for (i, (text, emoji)) in [("+", None), ("", None), ("🐈", None), (":cat:", Some("https://x/1.png")), (":cat:", Some("https://x/1.png")), (":cat:", Some("https://x/1.png")), (":cat:", Some("https://x/2.png"))].iter().enumerate() {
        let tags = on(*emoji);
        let tags: Vec<Vec<&str>> = tags.iter().map(|t| t.iter().map(String::as_str).collect()).collect();
        let tags: Vec<&[&str]> = tags.iter().map(Vec::as_slice).collect();
        s.mine(7, text, &tags, NOW - 10 - i as u64);
    }
    let used = s.count(StatsPeriod::Month).used;
    assert_eq!(used[0], (":cat:".into(), Some("https://x/1.png".into()), 3));
    assert_eq!(used[1], ("+".into(), None, 2));
    assert_eq!(used.len(), 4);
}

#[test]
fn periods_have_a_bar_for_every_day_week_and_month() {
    let mut s = Sheet::new();
    let today = NOW / DAY * DAY;
    s.mine(1, "today", &[], NOW);
    s.mine(1, "future", &[], NOW + 1);
    s.mine(1, "first second", &[], today - 29 * DAY);
    s.mine(1, "a second too early", &[], today - 29 * DAY - 1);
    s.mine(1, "first second of the year", &[], today - 363 * DAY);
    s.mine(1, "older", &[], today - 363 * DAY - 1);
    let of = |p| s.count(p).bars;
    let sum = |b: &[StatsBar]| b.iter().map(|b| b.count).sum::<u32>();
    let month = of(StatsPeriod::Month);
    assert_eq!((month.len(), sum(&month), month[0].count, month[29].count), (30, 2, 1, 1));
    assert_eq!((month[29].year, month[29].month, month[29].day), (2027, 1, 15));
    let year = of(StatsPeriod::Year);
    assert_eq!((year.len(), sum(&year), year[0].count), (52, 4, 1));
    let all = of(StatsPeriod::All);
    assert_eq!((all.len(), sum(&all), all[0].count, all[0].month), (13, 5, 2, 1));
    assert!(Sheet::new().count(StatsPeriod::All) == Counts::default());
}

#[test]
fn hours_follow_the_time_zone_through_summer_time() {
    // New York 2027: summer time from March 14 07:00 UTC
    let change = day_number(2027, 3, 14) as u64 * DAY + 7 * 3600;
    let new_york = |at: u64| utc(at - if at < change { 5 } else { 4 } * 3600);
    let mut s = Sheet::new();
    s.mine(1, "a", &[], change - 1);
    s.mine(1, "b", &[], change);
    // the evening before in New York, already Sunday in UTC
    s.mine(1, "c", &[], change - 3 * 3600);
    let at = |local: super::count::LocalTime| {
        let c = count(&s.book, StatsPeriod::Month, change + DAY, local, &|_| false);
        c.hours.iter().enumerate().filter(|h| *h.1 > 0).map(|h| (h.0 / 24, h.0 % 24)).collect::<Vec<_>>()
    };
    assert_eq!(at(&new_york), [(0, 1), (0, 3), (6, 23)]);
    assert_eq!(at(&utc), [(0, 4), (0, 6), (0, 7)]);
    assert_eq!(at(&|t| utc(t + 9 * 3600)), [(0, 13), (0, 15), (0, 16)]);
}

#[test]
fn dates_go_both_ways() {
    for (d, want) in [(0, (1970, 1, 1)), (11_016, (2000, 2, 29)), (20_833, (2027, 1, 15)), (-1, (1969, 12, 31))] {
        assert_eq!(date(d), want);
        assert_eq!(day_number(want.0, want.1, want.2), d);
    }
    assert!((0..40_000).all(|d| { let (y, m, n) = date(d); day_number(y, m, n) == d }));
    // the device's own zone agrees with the clock library
    let (day, hour) = super::count::device_time(NOW);
    assert!((day * 24 + i64::from(hour) - NOW as i64 / 3600).abs() <= 14);
}

#[test]
fn the_file_comes_back_whole_or_not_at_all() {
    let mut s = Sheet::new();
    let a = Keys::generate();
    let me = hex(&s.me);
    let post = s.mine(1, "secret words", &[], NOW - 100);
    s.add(&event(&a, 7, "🐈", &[&["e", &post], &["p", &me]], NOW - 50));
    s.mine(1, "", &[&["e", &"7".repeat(64), "", "reply"]], NOW - 40);
    s.book.set_author(key(&"7".repeat(64)).unwrap(), None);
    s.book.cover("wss://r/", Stream::Own, 5, 10);
    s.book.save();
    let path = records::dir(&s.dir).join(&me);
    let good = std::fs::read(&path).unwrap();
    assert!(!good.windows(6).any(|w| w == b"secret"));
    let again = Book::open(&s.dir, &me);
    assert_eq!((&again.records, &again.keys, &again.texts, &again.authors), (&s.book.records, &s.book.keys, &s.book.texts, &s.book.authors));
    assert_eq!(again.spans[&("wss://r/".to_string(), Stream::Own)].0, [(5, 10)]);
    // another account has its own
    let other = hex(&a);
    assert!(Book::open(&s.dir, &other).records.is_empty());
    std::fs::copy(&path, records::dir(&s.dir).join(&other)).unwrap();
    assert!(Book::open(&s.dir, &other).records.is_empty(), "somebody else's records");
    // cut short, or changed anywhere
    let mut flipped = good.clone();
    flipped[60] ^= 1;
    for bad in [&good[..good.len() - 1], &good[..20], b"", &flipped] {
        std::fs::write(&path, bad).unwrap();
        let b = Book::open(&s.dir, &me);
        assert!(b.records.is_empty() && b.spans.is_empty() && b.keys.len() == 1 && !path.exists());
    }
    let _ = std::fs::remove_dir_all(&s.dir);
}

#[test]
fn the_oldest_records_go_when_there_are_too_many() {
    let mut s = Sheet::new();
    let a = hex(&Keys::generate());
    s.book.limit_bytes(20_000);
    for i in 0..400 {
        s.mine(7, "+", &[&["e", &format!("{:016x}{:048x}", i + 1, 0)], &["p", &a]], NOW - i);
    }
    let cut = s.book.cut;
    assert!(cut > 0 && s.book.records.iter().all(|r| u64::from(r.at) >= cut));
    let n = s.book.records.len() as u32;
    assert!(n > 100 && s.people() == [(a, n, 0)]);
    // what is older is not taken again
    s.mine(1, "", &[], cut - 1);
    assert_eq!(s.book.records.len() as u32, n);
}

// ---- collecting ----

#[derive(Default)]
struct Rules {
    cap: usize,
    /// refuse this many requests first
    refuse: usize,
    /// `since` leaves out its own second, as some relays do
    after_since: bool,
    /// answers before it goes silent
    silent_after: Option<usize>,
    /// answers before it drops the connection, once
    drop_after: Option<usize>,
}

struct Mock {
    url: String,
    reqs: Arc<Mutex<Vec<serde_json::Value>>>,
    events: Arc<Mutex<Vec<Event>>>,
    rules: Arc<Mutex<Rules>>,
}

impl Mock {
    fn new(e: &Engine, events: Vec<Event>, rules: Rules) -> Self {
        let listener = e.rt.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let url = format!("ws://{}/", listener.local_addr().unwrap());
        let m = Mock { url, reqs: Arc::default(), events: Arc::new(Mutex::new(events)), rules: Arc::new(Mutex::new(rules)) };
        let (reqs, events, rules) = (m.reqs.clone(), m.events.clone(), m.rules.clone());
        e.rt.spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let (reqs, events, rules) = (reqs.clone(), events.clone(), rules.clone());
                tokio::spawn(async move {
                    let Ok(mut ws) = tokio_tungstenite::accept_async(tcp).await else { return };
                    while let Some(Ok(m)) = ws.next().await {
                        let Message::Text(t) = m else { continue };
                        let v: serde_json::Value = serde_json::from_str(t.as_str()).unwrap();
                        let id = v[1].as_str().unwrap_or("").to_string();
                        // only what the statistics ask for
                        if v[0] != "REQ" || !id.starts_with('s') || !id[1..].starts_with(|c: char| c.is_ascii_digit()) { continue; }
                        reqs.lock().unwrap().push(v[2].clone());
                        let out: Vec<String> = {
                            let mut r = rules.lock().unwrap();
                            if r.drop_after == Some(0) {
                                r.drop_after = None;
                                return;
                            }
                            if let Some(n) = &mut r.drop_after { *n -= 1; }
                            if r.refuse > 0 {
                                r.refuse -= 1;
                                vec![format!("[\"CLOSED\",\"{id}\",\"rate-limited: slow down\"]")]
                            } else if r.silent_after == Some(0) {
                                vec![]
                            } else {
                                if let Some(n) = &mut r.silent_after { *n -= 1; }
                                let f = Filter::from_json(v[2].to_string()).unwrap();
                                let all = events.lock().unwrap();
                                let mut hits: Vec<&Event> = all.iter().filter(|e| f.match_event(e, MatchEventOptions::new()) && !(r.after_since && f.since == Some(e.created_at))).collect();
                                hits.sort_by_key(|e| std::cmp::Reverse((e.created_at, e.id)));
                                hits.truncate(f.limit.unwrap_or(usize::MAX).min(r.cap));
                                hits.iter().map(|e| format!("[\"EVENT\",\"{id}\",{}]", e.as_json())).chain([format!("[\"EOSE\",\"{id}\"]")]).collect()
                            }
                        };
                        for m in out { let _ = ws.send(Message::text(m)).await; }
                    }
                });
            }
        });
        m
    }
    fn asked(&self) -> usize {
        std::mem::take(&mut *self.reqs.lock().unwrap()).len()
    }
}

fn engine(me: &Keys) -> Arc<Engine> {
    let e = Engine::new(temp().to_string_lossy().into_owned()).unwrap();
    e.set_fallback_relays(vec!["ws://localhost:1/".into()]);
    e.configure_cluster(false);
    *e.keys.lock().unwrap() = Some(Signer::ReadOnly(me.public_key()));
    e
}

fn quick() -> Pace {
    Pace { between: Duration::ZERO, after_failure: vec![Duration::ZERO; 2], connecting: Duration::from_secs(8), look: Duration::from_millis(5), again: Duration::ZERO }
}

fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..2000 {
        if f() { return; }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("{what}");
}

fn connect(e: &Engine, relays: &[&Mock]) {
    let urls: Vec<String> = relays.iter().map(|m| m.url.clone()).collect();
    // a refresh of the relays leads here too
    e.set_fallback_relays(urls.clone());
    e.pool.set_relays(&urls);
    until("connected", || {
        let s = e.pool.statuses();
        s.len() == urls.len() && s.iter().all(|s| s.state == ConnState::Connected)
    });
}

fn collect(e: &Engine, period: StatsPeriod, now: u64) -> OwnStats {
    e.collect_stats(period, now, quick());
    until("collected", || !e.stats.progress.lock().unwrap().loading);
    e.count_stats(period, now).unwrap()
}

fn total(s: &OwnStats) -> u32 {
    s.bars.iter().map(|b| b.count).sum()
}

#[test]
fn pages_go_past_the_relays_cap_and_full_seconds() {
    let me = Keys::generate();
    let mut events: Vec<Event> = (0..95).map(|i| event(&me, 1, &i.to_string(), &[], NOW - 5000 - i * 7)).collect();
    // 60 in one second, of three kinds, on a relay that sends at most 25
    for i in 0..20 {
        events.push(event(&me, 1, &format!("n{i}"), &[], NOW - 5100));
        events.push(event(&me, 1068, &format!("p{i}"), &[], NOW - 5100));
        events.push(event(&me, 42, &format!("c{i}"), &[&["e", &"c".repeat(64), "", "root"]], NOW - 5100));
    }
    for after_since in [false, true] {
        let e = engine(&me);
        let r = Mock::new(&e, events.clone(), Rules { cap: 25, after_since, ..Default::default() });
        connect(&e, &[&r]);
        let s = collect(&e, StatsPeriod::Month, NOW);
        assert_eq!(total(&s), 95 + 60);
        assert_eq!((s.failed_relays, s.no_relay, s.loading), (0, false, false));
        assert!(r.asked() < 40, "no endless asking");
    }
}

#[test]
fn nothing_goes_into_the_database_and_two_relays_count_once() {
    let me = Keys::generate();
    let e = engine(&me);
    let events: Vec<Event> = (0..30).map(|i| event(&me, 1, &i.to_string(), &[], NOW - 5000 - i)).collect();
    let ids: Vec<String> = events.iter().map(|e| e.id.to_hex()).collect();
    let mut bad = events[0].as_json();
    bad = bad.replace("\"content\":\"0\"", "\"content\":\"forged\"");
    let (a, b) = (Mock::new(&e, events.clone(), Rules { cap: 500, ..Default::default() }), Mock::new(&e, events, Rules { cap: 500, ..Default::default() }));
    b.events.lock().unwrap().push(Event::from_json(bad).unwrap());
    connect(&e, &[&a, &b]);
    assert_eq!(total(&collect(&e, StatsPeriod::Month, NOW)), 30);
    std::thread::sleep(Duration::from_millis(200));
    assert!(ids.iter().all(|i| !e.store.has_note(i)));
}

#[test]
fn a_second_time_asks_only_for_what_is_missing() {
    let me = Keys::generate();
    let e = engine(&me);
    let events: Vec<Event> = (0..100).map(|i| event(&me, 1, &i.to_string(), &[], NOW - 5000 - i * DAY / 2)).collect();
    let r = Mock::new(&e, events, Rules { cap: 20, ..Default::default() });
    connect(&e, &[&r]);
    let first = total(&collect(&e, StatsPeriod::Month, NOW));
    assert!((58..=60).contains(&first));
    assert!(r.asked() > 3);
    // later, from the file, with one more post
    e.stop_own_stats();
    until("saved", || e.stats.book.lock().unwrap().is_none());
    assert!(e.count_stats(StatsPeriod::Month, NOW).is_none());
    r.events.lock().unwrap().push(event(&me, 1, "new", &[], NOW + 50));
    assert_eq!(total(&collect(&e, StatsPeriod::Month, NOW + 100)), first + 1);
    let reqs = std::mem::take(&mut *r.reqs.lock().unwrap());
    assert!(reqs.len() <= 6 && reqs.iter().all(|f| f["since"].as_u64().unwrap() >= NOW - 601), "{reqs:?}");
    // a longer period: only the older part and the last minutes
    assert_eq!(total(&collect(&e, StatsPeriod::Year, NOW + 100)), 101);
    let reqs = std::mem::take(&mut *r.reqs.lock().unwrap());
    assert!(reqs.iter().all(|f| f["since"].as_u64().unwrap() >= NOW - 601 || f["until"].as_u64().unwrap() <= NOW - 30 * DAY), "{reqs:?}");
}

#[test]
fn stopped_halfway_it_goes_on_from_there() {
    let me = Keys::generate();
    let e = engine(&me);
    let events: Vec<Event> = (0..100).map(|i| event(&me, 1, &i.to_string(), &[], NOW - 5000 - i * 10)).collect();
    let r = Mock::new(&e, events, Rules { cap: 20, silent_after: Some(3), ..Default::default() });
    connect(&e, &[&r]);
    e.collect_stats(StatsPeriod::Month, NOW, quick());
    until("three pages and a fourth asked", || r.reqs.lock().unwrap().len() == 4 && e.stats.progress.lock().unwrap().read >= 58);
    let s = e.count_stats(StatsPeriod::Month, NOW).unwrap();
    assert!(s.loading && total(&s) >= 58, "shown while collecting");
    e.stop_own_stats();
    until("saved", || e.stats.book.lock().unwrap().is_none());
    r.asked();
    r.rules.lock().unwrap().silent_after = None;
    assert_eq!(total(&collect(&e, StatsPeriod::Month, NOW)), 100);
    let reqs = std::mem::take(&mut *r.reqs.lock().unwrap());
    // the newest pages are not asked for again, except the last minutes
    let own: Vec<_> = reqs.iter().filter(|f| f.get("authors").is_some()).collect();
    assert!(own.iter().all(|f| f["since"].as_u64().unwrap() >= NOW - 601 || f["until"].as_u64().unwrap() < NOW - 5500), "{own:?}");
}

#[test]
fn refusals_are_waited_out_and_failures_told() {
    let me = Keys::generate();
    let e = engine(&me);
    let post = event(&me, 1, "x", &[], NOW - 5000);
    let r = Mock::new(&e, vec![post], Rules { cap: 500, refuse: 2, ..Default::default() });
    connect(&e, &[&r]);
    let s = collect(&e, StatsPeriod::Month, NOW);
    assert_eq!((total(&s), s.failed_relays), (1, 0));
    // refuses for good
    r.rules.lock().unwrap().refuse = 100;
    let s = collect(&e, StatsPeriod::Year, NOW);
    assert_eq!((total(&s), s.failed_relays), (1, 1));
    // no relay at all
    let e = engine(&me);
    e.pool.set_relays(&[]);
    let s = collect(&e, StatsPeriod::Month, NOW);
    assert!(s.no_relay && s.bars.is_empty() && s.hours.is_empty());
}

#[test]
fn accounts_are_kept_apart() {
    let (a, b) = (Keys::generate(), Keys::generate());
    let e = engine(&a);
    let events = vec![event(&a, 1, "x", &[], NOW - 5000), event(&b, 1, "y", &[], NOW - 5000), event(&b, 1, "z", &[], NOW - 5001)];
    let r = Mock::new(&e, events, Rules { cap: 500, ..Default::default() });
    connect(&e, &[&r]);
    assert_eq!(total(&collect(&e, StatsPeriod::Month, NOW)), 1);
    *e.keys.lock().unwrap() = Some(Signer::ReadOnly(b.public_key()));
    assert!(e.count_stats(StatsPeriod::Month, NOW).is_none(), "never the other account's");
    assert_eq!(total(&collect(&e, StatsPeriod::Month, NOW)), 2);
    *e.keys.lock().unwrap() = Some(Signer::ReadOnly(a.public_key()));
    assert_eq!(total(&collect(&e, StatsPeriod::Month, NOW)), 1);
    *e.keys.lock().unwrap() = None;
    assert!(e.count_stats(StatsPeriod::Month, NOW).is_none());
}

#[test]
fn authors_of_answered_posts_are_looked_up_once() {
    let me = Keys::generate();
    let e = engine(&me);
    let (a, b) = (Keys::generate(), hex(&Keys::generate()));
    let parent = event(&a, 1, "parent", &[], NOW - 9000);
    let lost = "9".repeat(64);
    let reply = |p: &str, at| event(&me, 1, "", &[&["e", p, "", "reply"], &["p", &b], &["p", &hex(&a)]], at);
    let r = Mock::new(&e, vec![reply(&parent.id.to_hex(), NOW - 5000), reply(&lost, NOW - 5001), parent], Rules { cap: 500, ..Default::default() });
    connect(&e, &[&r]);
    let s = collect(&e, StatsPeriod::Month, NOW);
    assert_eq!(s.people.iter().map(|p| (p.pubkey.clone(), p.from_me)).collect::<Vec<_>>(), [(hex(&a), 1)]);
    assert!(r.reqs.lock().unwrap().iter().any(|f| f.get("ids").is_some()));
    r.asked();
    collect(&e, StatsPeriod::Month, NOW);
    assert!(!r.reqs.lock().unwrap().iter().any(|f| f.get("ids").is_some()));
}

#[test]
fn illegal_channels_are_left_out() {
    let me = Keys::generate();
    let e = engine(&me);
    let k = |c: &str| -> Key { key(&c.repeat(64)).unwrap() };
    *e.illegal_cache.lock().unwrap() = Some((e.cat_gen.load(Ordering::Acquire), ["a".repeat(64)].into()));
    let shown = e.stats_channels(vec![(k("a"), 9), (k("b"), 8), (k("c"), 7), (k("d"), 6), (k("e"), 5), (k("f"), 4), (k("0"), 3)]);
    assert_eq!(shown.iter().map(|c| c.count).collect::<Vec<_>>(), [8, 7, 6, 5, 4]);
}

#[test]
fn a_relay_that_connects_later_is_asked_then() {
    let me = Keys::generate();
    let e = engine(&me);
    let post = |i: u64| event(&me, 1, &i.to_string(), &[], NOW - 5000 - i);
    let rules = || Rules { cap: 500, ..Default::default() };
    let (a, b) = (Mock::new(&e, (0..10).map(post).collect(), rules()), Mock::new(&e, (5..30).map(post).collect(), rules()));
    e.pool.set_relays(&[]);
    let s = collect(&e, StatsPeriod::Month, NOW);
    assert!(s.no_relay && total(&s) == 0);
    let count = || e.count_stats(StatsPeriod::Month, NOW).unwrap();
    connect(&e, &[&a]);
    until("the first relay", || { let s = count(); total(&s) == 10 && !s.loading && !s.no_relay });
    let asked = a.asked();
    connect(&e, &[&a, &b]);
    until("the second relay", || { let s = count(); total(&s) == 30 && !s.loading });
    assert!(asked > 0 && a.asked() == 0, "what the first gave is not asked for again");
}

#[test]
fn a_lost_connection_is_taken_up_again() {
    let me = Keys::generate();
    let e = engine(&me);
    let events: Vec<Event> = (0..100).map(|i| event(&me, 1, &i.to_string(), &[], NOW - 5000 - i * 10)).collect();
    let r = Mock::new(&e, events, Rules { cap: 20, drop_after: Some(3), ..Default::default() });
    connect(&e, &[&r]);
    // one try only: what follows comes from the new connection
    e.collect_stats(StatsPeriod::Month, NOW, Pace { after_failure: vec![], ..quick() });
    until("all of it", || {
        let s = e.count_stats(StatsPeriod::Month, NOW);
        s.is_some_and(|s| total(&s) == 100 && s.failed_relays == 0 && !s.loading)
    });
    assert!(e.pool.statuses()[0].connection >= 2);
    let reqs = std::mem::take(&mut *r.reqs.lock().unwrap());
    let newest = |f: &&serde_json::Value| f.get("authors").is_some() && f["until"].as_u64() == Some(NOW);
    assert!(reqs.iter().filter(newest).count() <= 2, "it goes on from where it was: {reqs:?}");
}

#[test]
fn a_relay_is_not_asked_again_without_a_new_connection_and_a_pause() {
    let at = tokio::time::Instant::now();
    let s = Duration::from_secs;
    let mut t = collect::Tried { connection: Some(1), at, wait: collect::Tried::next_wait(None, s(15)) };
    assert!(!t.due(1, at + s(9000)), "refused on this connection");
    assert!(!t.due(2, at + s(14)) && t.due(2, at + s(15)));
    // the same number after the relay was taken off the list and put back
    t.connection = None;
    assert!(t.due(1, at + s(15)));
    let mut waits = vec![];
    for _ in 0..7 {
        t.wait = collect::Tried::next_wait(Some(&t), s(15));
        waits.push(t.wait.as_secs());
    }
    assert_eq!(waits, [30, 60, 120, 240, 480, 600, 600]);
}
