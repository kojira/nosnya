use super::book::Item;
use super::collect::Pace;
use super::count::{count, date, day_number, gaps, unknown_authors, Counts};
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
        let e: Vec<_> = reduce(e, &hex(&self.me), &|_| None).into_iter().collect();
        assert!(self.book.add(&e, None));
    }
    /// An event of ours; returns its id.
    fn mine(&mut self, kind: u16, text: &str, tags: &[&[&str]], at: u64) -> String {
        let e = event(&self.me, kind, text, tags, at);
        self.add(&e);
        e.id.to_hex()
    }
    fn count(&self, period: StatsPeriod) -> Counts {
        count(&self.book, period, NOW, &utc, &|_| false, &[]).unwrap()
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
    assert_eq!(unknown_authors(&s.book, 9), [key(&unknown).unwrap()]);
    assert!(s.book.set_authors(&[(key(&unknown).unwrap(), key(&a))]));
    assert!(unknown_authors(&s.book, 9).is_empty());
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
        until("closed", || e.stats.book.lock().unwrap().is_none());
    };
    close();
    let path = book::dir(Path::new(&e.data_dir)).join(hex(&me));
    // the third version, without the number of characters, looked the same from outside
    let mut third = std::fs::read(&path).unwrap();
    third[..8].copy_from_slice(b"nsstats3");
    // as the second version wrote it: magic, cut, keys, no texts, records, authors or spans
    let mut old = b"nsstats2".to_vec();
    old.extend(0u64.to_le_bytes());
    old.extend(1u32.to_le_bytes());
    old.extend(me.public_key().to_bytes());
    old.extend([0; 16]);
    let sum = Sha256::digest(&old);
    old.extend_from_slice(&sum);
    for old in [old, third] {
        std::fs::write(&path, old).unwrap();
        r.asked();
        let s = collect(&e, StatsPeriod::Month, NOW);
        // "0" to "29"
        assert_eq!((total(&s), s.characters, s.text_posts, s.characters_per_post), (30, 50, 30, Some(2)));
        let reqs = std::mem::take(&mut *r.reqs.lock().unwrap());
        assert!(reqs.iter().any(|f| f.get("authors").is_some() && f["since"].as_u64().unwrap() < NOW - 29 * DAY), "from the start: {reqs:?}");
        close();
        assert_eq!(&std::fs::read(&path).unwrap()[..8], b"nsstats4");
    }
}

#[test]
fn characters_of_posts_in_words_add_up() {
    let mut s = Sheet::new();
    let (them, me, x) = (Keys::generate(), hex(&s.me), "1".repeat(64));
    let of = |s: &Sheet, p| { let c = s.count(p); (c.characters, c.text_posts) };
    assert_eq!(of(&s, StatsPeriod::All), (0, 0));
    // a note, a reply, a quote, a channel message, a poll; a picture is a post of 0
    s.mine(1, "おはよう https://x.example/", &[], NOW - 10);
    s.mine(1, "はい", &[&["e", &x, "", "reply"], &["p", &hex(&them)]], NOW - 11);
    s.mine(1, "これ", &[&["q", &x]], NOW - 12);
    s.mine(42, "やあ", &[&["e", &x, "", "root"]], NOW - 13);
    s.mine(1068, "どれ？", &[], NOW - 14);
    s.mine(1, "https://x.example/a.jpg", &[], NOW - 15);
    assert_eq!(of(&s, StatsPeriod::Month), (13, 6));
    // works, reposts, reactions, and what others write
    s.mine(30023, "long article", &[&["d", "a"]], NOW - 20);
    s.mine(31892, "drawing", &[&["d", "b"]], NOW - 21);
    s.mine(30078, r#"{"tracks":[{"steps":[[440,1]]}]}"#, &[&["d", "sfx-song/x"]], NOW - 22);
    s.mine(6, "{}", &[&["e", &x]], NOW - 23);
    s.mine(7, "+", &[&["e", &x]], NOW - 24);
    s.add(&event(&them, 1, "hello", &[&["p", &me]], NOW - 25));
    assert_eq!(of(&s, StatsPeriod::Month), (13, 6));
    assert_eq!(s.posts(), 9, "the bars have the three works too");
    // deleted; and by period
    let gone = s.mine(1, "まちがい", &[], NOW - 30);
    assert_eq!(of(&s, StatsPeriod::Month), (17, 7));
    s.mine(5, "", &[&["e", &gone]], NOW - 29);
    s.mine(1, "先月", &[], NOW - 40 * DAY);
    s.mine(1, "おととし", &[], NOW - 700 * DAY);
    s.mine(1, "未来", &[], NOW + 5);
    assert_eq!([StatsPeriod::Month, StatsPeriod::Year, StatsPeriod::All].map(|p| of(&s, p)), [(13, 6), (15, 7), (19, 8)]);
    // the same from the file
    let again = count(&Book::open(&s.dir, &me), StatsPeriod::All, NOW, &utc, &|_| false, &[]).unwrap();
    assert_eq!((again.characters, again.text_posts), (19, 8));
    let _ = std::fs::remove_dir_all(&s.dir);
}

#[test]
fn the_average_is_rounded_and_needs_a_post() {
    assert_eq!([(0, 0), (0, 3), (4, 3), (5, 2), (5, 3)].map(|(sum, of)| average(sum, of)), [None, Some(0), Some(1), Some(3), Some(2)]);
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
    let muted = count(&s.book, StatsPeriod::Month, NOW, &utc, &|k| hex::encode(k) == a, &[]).unwrap();
    assert!(muted.people.is_empty() && muted.popular.is_empty() && muted.received.is_empty());
    assert_eq!(muted.used.len(), 1);
}

#[test]
fn people_we_contact_most_come_first() {
    let mut s = Sheet::new();
    let me = hex(&s.me);
    let post = s.mine(1, "", &[], NOW - 9000);
    let mut at = NOW - 8000;
    let mut contact = |s: &mut Sheet, k: &Keys, from_me: u32, from_them: u32| {
        for _ in 0..from_me {
            at += 1;
            s.mine(7, "+", &[&["e", &"1".repeat(64)], &["p", &hex(k)]], at);
        }
        for _ in 0..from_them {
            at += 1;
            s.add(&event(k, 7, "+", &[&["e", &post], &["p", &me]], at));
        }
    };
    let mut k: Vec<Keys> = (0..6).map(|_| Keys::generate()).collect();
    k.sort_by_key(hex);
    for (i, (from_me, from_them)) in [(0, 9), (1, 2), (3, 0), (1, 5), (1, 2), (0, 12)].into_iter().enumerate() {
        contact(&mut s, &k[i], from_me, from_them);
    }
    let want = [(2, 3, 0), (3, 1, 5), (1, 1, 2), (4, 1, 2), (5, 0, 12), (0, 0, 9)];
    assert_eq!(s.people(), want.map(|(i, a, b)| (hex(&k[i]), a, b)));
    // the list is cut in this order: one from us stays before many from others
    for _ in 0..100 {
        contact(&mut s, &Keys::generate(), 0, 2);
    }
    contact(&mut s, &Keys::generate(), 1, 0);
    let people = s.people();
    assert_eq!(people.len(), 100);
    assert_eq!((people[4].1, people[4].2, people[5].2, people[6].2, people[7].2), (1, 0, 12, 9, 2));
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
    want.sort_by_key(|p| std::cmp::Reverse((p.1, p.2)));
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
        let c = count(&s.book, StatsPeriod::Month, change + DAY, local, &|_| false, &[]).unwrap();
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

/// Every item in the file, readable.
fn items(b: &Book) -> Vec<String> {
    let mut all = vec![];
    b.each(|i| all.push(match i {
        Item::Record(r) => format!("{r:?}"),
        Item::Author { event, author } => format!("author {event} {:?}", author.map(|a| a.0)),
        Item::Cover { relay, stream, from, to } => format!("cover {relay} {stream:?} {from} {to}"),
        Item::Cut(at) => format!("cut {at}"),
    })).unwrap();
    all
}

#[test]
fn the_file_comes_back_up_to_what_is_damaged() {
    let mut s = Sheet::new();
    let a = Keys::generate();
    let me = hex(&s.me);
    let post = s.mine(1, "secret words", &[], NOW - 100);
    s.add(&event(&a, 7, "🐈", &[&["e", &post], &["p", &me]], NOW - 50));
    s.mine(1, "", &[&["e", &"7".repeat(64), "", "reply"]], NOW - 40);
    assert!(s.book.set_authors(&[(key(&"7".repeat(64)).unwrap(), None)]));
    let before = s.book.bytes() as usize;
    let last = reduce(&event(&a, 7, "+", &[&["e", &post], &["p", &me]], NOW - 30), &me, &|_| None).unwrap();
    assert!(s.book.add(&[last], Some(("wss://r/", Stream::Own, 5, 10))));
    let path = book::dir(&s.dir).join(&me);
    let good = std::fs::read(&path).unwrap();
    assert!(!good.windows(6).any(|w| w == b"secret"));
    let span = |b: &Book| b.spans.get(&("wss://r/".to_string(), Stream::Own)).map(|s| s.0.clone());
    let again = Book::open(&s.dir, &me);
    assert_eq!((items(&again), again.events(), again.posts), (items(&s.book), 4, 2));
    assert_eq!(span(&again), Some(vec![(5, 10)]));
    // another account has its own
    let other = hex(&a);
    assert_eq!(Book::open(&s.dir, &other).events(), 0);
    std::fs::copy(&path, book::dir(&s.dir).join(&other)).unwrap();
    assert_eq!(Book::open(&s.dir, &other).events(), 0, "somebody else's records");
    // cut short or changed in the last frame: its events and what they cover go
    // together, the rest stays, and it can be added to
    let mut flipped = good.clone();
    flipped[before + 20] ^= 1;
    for bad in [&good[..good.len() - 1], &good[..before + 5], &flipped] {
        std::fs::write(&path, bad).unwrap();
        let mut b = Book::open(&s.dir, &me);
        assert_eq!((b.events(), span(&b), b.bytes() as usize), (3, None, before));
        let e = reduce(&event(&a, 7, "-", &[&["e", &post], &["p", &me]], NOW - 20), &me, &|_| None).unwrap();
        assert!(b.add(&[e], None));
        assert_eq!(Book::open(&s.dir, &me).events(), 4);
    }
    // changed at the start, empty, or not a file of ours
    let mut flipped = good.clone();
    flipped[60] ^= 1;
    for bad in [&flipped[..], &good[..20], b"", &[9; 5000]] {
        std::fs::write(&path, bad).unwrap();
        let mut b = Book::open(&s.dir, &me);
        assert!(b.events() == 0 && b.spans.is_empty());
        assert!(b.add(&[], Some(("wss://r/", Stream::Own, 5, 10))));
        assert_eq!(span(&Book::open(&s.dir, &me)), Some(vec![(5, 10)]));
    }
    let _ = std::fs::remove_dir_all(&s.dir);
}

#[test]
fn the_oldest_records_go_when_there_are_too_many() {
    for (bytes, events) in [(20_000, 1000), (1 << 20, 250)] {
        let mut s = Sheet::new();
        let a = hex(&Keys::generate());
        s.book.limit(bytes, events);
        assert!(s.book.add(&[], Some(("wss://r/", Stream::Own, 5, NOW))));
        let lost = key(&"7".repeat(64)).unwrap();
        assert!(s.book.set_authors(&[(lost, key(&a))]));
        for i in 0..400 {
            s.mine(7, "+", &[&["e", &format!("{:016x}{:048x}", i + 1, 0)], &["p", &a]], NOW - i);
        }
        let cut = s.book.cut;
        s.book.each_record(|r| assert!(u64::from(r.at) >= cut)).unwrap();
        let n = s.book.events();
        assert!(cut > NOW - 400 && n > 100 && s.book.bytes() <= bytes && n <= events, "{n}");
        assert_eq!(s.people(), [(a, n as u32, 0)]);
        // what is older is not taken again
        s.mine(1, "", &[], cut - 1);
        assert_eq!(s.book.events(), n);
        // all of it is in the file
        let again = Book::open(&s.dir, &hex(&s.me));
        assert_eq!((items(&again), again.cut), (items(&s.book), cut));
        assert_eq!(items(&again).iter().filter(|i| i.starts_with("author")).count(), 1);
        assert_eq!(again.spans[&("wss://r/".to_string(), Stream::Own)].0, [(5, NOW)]);
        // the bars before it are marked, the others are not
        let c = count(&s.book, StatsPeriod::Month, NOW, &utc, &|_| false, &gaps(&s.book, &Default::default(), NOW - 31 * DAY, NOW)).unwrap();
        assert!(c.bars.is_empty());
        let _ = std::fs::remove_dir_all(&s.dir);
    }
}

#[test]
fn time_without_an_answer_is_not_shown_as_zero_posts() {
    let mut s = Sheet::new();
    s.mine(1, "", &[], NOW - 5);
    let from = NOW - 31 * DAY;
    let (a, b) = ("wss://a/", "wss://b/");
    let asking = |urls: &[&str]| urls.iter().map(|u| u.to_string()).collect::<std::collections::HashSet<_>>();
    assert_eq!(gaps(&s.book, &asking(&[]), from, NOW), [(from, NOW)]);
    assert!(s.book.add(&[], Some((a, Stream::Own, NOW - 10 * DAY, NOW))));
    // what others say to us does not tell of our posts
    assert!(s.book.add(&[], Some((a, Stream::ToMe, from, NOW))));
    assert_eq!(gaps(&s.book, &asking(&[a]), from, NOW), [(from, NOW - 10 * DAY)]);
    assert!(s.book.add(&[], Some((b, Stream::Own, NOW - 5 * DAY, NOW))));
    // one that is still being asked may have more; one that failed is not waited for
    assert_eq!(gaps(&s.book, &asking(&[a, b]), from, NOW), [(from, NOW - 5 * DAY)]);
    let g = gaps(&s.book, &asking(&[]), from, NOW);
    assert_eq!(g, [(from, NOW - 10 * DAY)]);
    let missing = |g: &[(u64, u64)], p| count(&s.book, p, NOW, &utc, &|_| false, g).unwrap().bars.iter().map(|b| b.missing).collect::<Vec<_>>();
    // the day the gap ends in counts as missing: 19 whole days and that one
    assert_eq!(missing(&g, StatsPeriod::Month), (0..30).map(|i| i < 20).collect::<Vec<_>>());
    assert_eq!(missing(&g, StatsPeriod::Year), (0..52).map(|i| i > 46 && i < 51).collect::<Vec<_>>());
    assert_eq!(missing(&[], StatsPeriod::Year), [false; 52]);
    // before the first bar
    assert_eq!(missing(&[(NOW - 400 * DAY, NOW - 40 * DAY)], StatsPeriod::Month), [false; 30]);
    // this month in part; nothing before the first post is shown
    assert_eq!(missing(&g, StatsPeriod::All), [true]);
    assert_eq!(missing(&[(from, NOW - 20 * DAY)], StatsPeriod::All), [false]);
}

/// (person, from us, from them), own posts, (post, people by kind of response)
type Plain = (Vec<(String, u32, u32)>, u32, Vec<(String, [usize; 4])>);

/// Everything held in memory and looked up by whole ids: slow and plain.
fn plainly(events: &[Event], me: &str, authors: &HashMap<String, String>, from: u64) -> Plain {
    use std::collections::BTreeMap;
    let unique: BTreeMap<String, &Event> = events.iter().map(|e| (e.id.to_hex(), e)).collect();
    let tag = |e: &Event, n: &str| e.tags.iter().rev().find(|t| t.as_slice()[0] == n).map(|t| t.as_slice()[1].clone());
    let gone = |e: &Event| unique.values().any(|d| d.kind.as_u16() == 5 && d.pubkey == e.pubkey && d.tags.iter().any(|t| t.as_slice()[1] == e.id.to_hex()));
    let live: Vec<&Event> = unique.values().copied().filter(|e| e.kind.as_u16() != 5 && !gone(e)).collect();
    let mut people: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    let mut on: BTreeMap<String, [std::collections::BTreeSet<String>; 4]> = BTreeMap::new();
    let mut posts = 0;
    for e in &live {
        if e.created_at.as_secs() < from { continue; }
        let mine = e.pubkey.to_hex() == me;
        posts += u32::from(mine && e.kind.as_u16() == 1);
        let Some(target) = tag(e, "e") else { continue };
        let own = unique.get(&target).filter(|t| t.pubkey.to_hex() == me);
        let owner = if own.is_some() { Some(me.to_string()) } else if e.kind.as_u16() == 1 { authors.get(&target).cloned() } else { tag(e, "p") };
        if mine {
            if let Some(o) = owner.filter(|o| o != me) { people.entry(o).or_default().0 += 1; }
        } else if owner.as_deref() == Some(me) {
            people.entry(e.pubkey.to_hex()).or_default().1 += 1;
            if own.is_some_and(|p| p.kind.as_u16() == 1 && live.iter().any(|l| l.id == p.id) && p.created_at.as_secs() >= from) {
                on.entry(target).or_default()[match e.kind.as_u16() { 7 => 0, 1 => 1, _ => 2 }].insert(e.pubkey.to_hex());
            }
        }
    }
    let mut people: Vec<_> = people.into_iter().map(|(k, v)| (k, v.0, v.1)).collect();
    people.sort_by_key(|p| (std::cmp::Reverse((p.1, p.2)), p.0.clone()));
    let mut popular: Vec<(String, [usize; 4])> = on.into_iter().map(|(k, v)| (k, v.map(|s| s.len()))).collect();
    popular.sort_by_key(|p| std::cmp::Reverse((p.1.iter().sum::<usize>(), unique[&p.0].created_at, p.0.clone())));
    popular.truncate(5);
    (people, posts, popular)
}

#[test]
fn counted_from_the_file_as_from_memory_in_any_order() {
    let mut s = Sheet::new();
    let me = hex(&s.me);
    let others: Vec<Keys> = (0..12).map(|_| Keys::generate()).collect();
    let mut x = 1u64;
    let mut roll = |n: usize| {
        x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (x >> 33) as usize % n
    };
    let (mut events, mut authors): (Vec<Event>, HashMap<String, String>) = Default::default();
    for _ in 0..1500 {
        // up to 60 days: targets are older or newer, inside the period or not
        let at = NOW - 10 - roll(60 * DAY as usize) as u64;
        let mine = roll(2) == 0;
        let by = if mine { s.me.clone() } else { others[roll(others.len())].clone() };
        // some are answered often
        let among = if roll(2) == 0 { events.len().min(30) } else { events.len() };
        let target = (among > 0).then(|| events[roll(among)].clone());
        let foreign = &others[roll(others.len())];
        let (id, owner) = match &target {
            Some(t) if roll(3) > 0 => (t.id.to_hex(), t.pubkey.to_hex()),
            _ => (format!("{:016x}{:048x}", roll(1 << 30) + 1, 7), hex(foreign)),
        };
        authors.insert(id.clone(), owner.clone());
        let on: &[&[&str]] = &[&["p", &me], &["e", &id], &["p", &owner]];
        let e = match roll(10) {
            0..=3 => event(&by, 1, &at.to_string(), &[&["p", &me]], at),
            4 | 5 => event(&by, 1, "", on, at),
            6 | 7 => event(&by, 7, "+", on, at),
            8 => event(&by, 6, "", on, at),
            _ => {
                let own: Vec<&Event> = events.iter().filter(|e| e.pubkey == by.public_key()).collect();
                if own.is_empty() { continue; }
                event(&by, 5, "", &[&["e", &own[roll(own.len())].id.to_hex()], &["p", &me]], at)
            }
        };
        events.push(e);
    }
    let author_of = |id: &str| authors.get(id).cloned();
    // pages of two relays, newest first on one, any order on the other
    let mut pages: Vec<Event> = events.clone();
    pages.sort_by_key(|e| std::cmp::Reverse(e.created_at));
    for i in 0..events.len() { pages.push(events[(i * 7) % events.len()].clone()); }
    for p in pages.chunks(50) {
        let new: Vec<_> = p.iter().filter_map(|e| reduce(e, &me, &author_of)).collect();
        assert!(s.book.add(&new, None));
    }
    for (period, from) in [(StatsPeriod::Month, (NOW / DAY - 29) * DAY), (StatsPeriod::All, 0)] {
        for b in [&s.book, &Book::open(&s.dir, &me)] {
            let c = count(b, period, NOW, &utc, &|_| false, &[]).unwrap();
            let popular = c.popular.iter().map(|p| (hex::encode(p.id), [p.response.reactions, p.response.replies, p.response.reposts, 0].map(|n| n as usize))).collect::<Vec<_>>();
            let people = c.people.iter().map(|p| (hex::encode(p.0), p.1, p.2)).collect::<Vec<_>>();
            let posts = c.bars.iter().map(|b| b.count).sum::<u32>();
            let want = plainly(&events, &me, &authors, from);
            assert_eq!(posts, want.1);
            assert_eq!(people, want.0);
            assert_eq!(popular, want.2);
        }
    }
    let _ = std::fs::remove_dir_all(&s.dir);
}

#[test]
fn an_answer_without_events_still_fills_the_gap() {
    let me = Keys::generate();
    let e = engine(&me);
    let r = Mock::new(&e, vec![event(&me, 1, "x", &[], NOW - 2 * DAY)], Rules { cap: 500, ..Default::default() });
    connect(&e, &[&r]);
    let s = collect(&e, StatsPeriod::Month, NOW);
    assert!(s.counted_from.is_none() && s.bars.iter().all(|b| !b.missing));
    // three days later: counted once before the relay is asked
    let later = NOW + 3 * DAY;
    e.end_stats_run();
    *e.stats.progress.lock().unwrap() = Progress { loading: true, until: later - RECENT, ..Default::default() };
    let s = e.count_stats(StatsPeriod::Month, later).unwrap();
    assert_eq!(s.bars.iter().filter(|b| b.missing).count(), 4, "since the last time");
    assert!(s.counted_from.is_none(), "older posts are known");
    let s = collect(&e, StatsPeriod::Month, later);
    assert!(total(&s) == 1 && s.bars.iter().all(|b| !b.missing));
    // back a little later: nothing turns grey for the last minutes
    e.end_stats_run();
    e.stats.progress.lock().unwrap().until = later + 900 - RECENT;
    assert!(e.count_stats(StatsPeriod::Month, later + 900).unwrap().bars.iter().all(|b| !b.missing));
}

#[test]
fn a_file_is_read_again_only_now_and_then_while_collecting() {
    let me = Keys::generate();
    let e = engine(&me);
    let events: Vec<Event> = (0..100).map(|i| event(&me, 1, &i.to_string(), &[], NOW - 5000 - i)).collect();
    let r = Mock::new(&e, events, Rules { cap: 500, ..Default::default() });
    connect(&e, &[&r]);
    assert_eq!(total(&collect(&e, StatsPeriod::Month, NOW)), 100);
    let count = || total(&e.count_stats(StatsPeriod::Month, NOW).unwrap());
    let add = |from: u64, n: u64| {
        let new: Vec<_> = (from..from + n).map(|i| reduce(&event(&me, 1, &i.to_string(), &[], NOW - 9000 - i), &hex(&me), &|_| None).unwrap()).collect();
        assert!(e.stats.book.lock().unwrap().as_mut().unwrap().add(&new, None));
    };
    let loading = |on| e.stats.progress.lock().unwrap().loading = on;
    loading(true);
    let version = e.own_stats_version();
    add(0, 10);
    assert_eq!(count(), 100, "a few more can wait");
    assert_eq!(e.own_stats_version(), version);
    e.stats.recount_at.lock().unwrap().replace(Instant::now());
    assert_ne!(e.own_stats_version(), version, "the screen looks again when it is time");
    add(10, 15);
    assert_eq!(count(), 125, "a quarter more");
    add(25, 1);
    assert_eq!(count(), 125);
    loading(false);
    assert_eq!(count(), 126, "at the end always");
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

fn connect(e: &Arc<Engine>, relays: &[&Mock]) {
    let urls: Vec<String> = relays.iter().map(|m| m.url.clone()).collect();
    // not straight into the pool: the refresh after the login may still be about to put
    // the relays from before there, and only a newer refresh stops it
    e.set_fallback_relays(urls.clone());
    e.clone().refresh_cluster();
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
    until("closed", || e.stats.book.lock().unwrap().is_none());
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
    until("closed", || e.stats.book.lock().unwrap().is_none());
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
