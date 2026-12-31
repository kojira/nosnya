//! Counts the records of one account, reading its file through twice. No clock and
//! no time zone of its own: both are handed in.
use std::collections::{BTreeMap, HashMap, HashSet};

use super::super::history::Spans;
use super::book::{Book, Item, Record, Who};
use super::records::{short, Key, Sort, Stream};
use super::{StatsBar, StatsPeriod};

/// People listed at most.
const PEOPLE: usize = 100;
const POSTS: usize = 5;
const REACTIONS: usize = 10;
/// More than are shown: some may turn out to be hidden.
const CHANNELS: usize = 50;

/// Nothing on Nostr is older; earlier dates are made up.
pub(super) const NOSTR_START: u64 = 1_600_000_000;
const DAY: u64 = 86_400;

/// Days since 1970-01-01 of the local date, and the local hour.
pub(super) type LocalTime<'a> = &'a dyn Fn(u64) -> (i64, u8);

impl StatsPeriod {
    /// Whole local days, today included.
    fn days(self) -> Option<i64> {
        match self {
            StatsPeriod::Month => Some(30),
            StatsPeriod::Year => Some(52 * 7),
            StatsPeriod::All => None,
        }
    }

    /// From when to collect: a little more than is counted, for any time zone.
    pub(super) fn since(self, now: u64) -> u64 {
        self.days().map_or(NOSTR_START, |d| now.saturating_sub((d as u64 + 1) * DAY))
    }
}

/// The device's time zone, summer time included.
pub(super) fn device_time(at: u64) -> (i64, u8) {
    let t = at as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    (day_number(tm.tm_year + 1900, tm.tm_mon as u32 + 1, tm.tm_mday as u32), tm.tm_hour as u8)
}

/// Days since 1970-01-01 of a Gregorian date.
pub(super) fn day_number(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let of_era = y.rem_euclid(400);
    let of_year = (153 * ((i64::from(month) + 9) % 12) + 2) / 5 + i64::from(day) - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

pub(super) fn date(day: i64) -> (i32, u32, u32) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let of_era = z.rem_euclid(146_097);
    let y = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * y + y / 4 - y / 100);
    let m = (5 * of_year + 2) / 153;
    let month = if m < 10 { m + 3 } else { m - 9 } as u32;
    ((y + era * 400 + i64::from(month <= 2)) as i32, month, (of_year - (153 * m + 2) / 5 + 1) as u32)
}

/// Numbers of people, for one post.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Response {
    pub reactions: u32,
    pub replies: u32,
    pub reposts: u32,
    pub zaps: u32,
}

impl Response {
    fn total(&self) -> u32 {
        self.reactions + self.replies + self.reposts + self.zaps
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct PopularPost {
    pub id: Key,
    pub sort: Sort,
    pub at: u64,
    /// `d` of an article, song or drawing
    pub identifier: Option<String>,
    pub response: Response,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Counts {
    /// (person, from us, from them): most from us first, then most from them
    pub people: Vec<(Key, u32, u32)>,
    pub bars: Vec<StatsBar>,
    /// posts by local weekday (Sunday first) and hour; empty without posts
    pub hours: Vec<u32>,
    /// in own posts in words, and how many posts those are
    pub characters: u64,
    pub text_posts: u32,
    pub popular: Vec<PopularPost>,
    /// (content, picture, count)
    pub used: Vec<(String, Option<String>, u32)>,
    pub received: Vec<(String, Option<String>, u32)>,
    pub channels: Vec<(Key, u32)>,
}

/// Stretches [from, to) in which own posts may be missing, newest first: no relay
/// has answered for them, one in `asking` has not yet, or they were dropped.
pub(super) fn gaps(b: &Book, asking: &HashSet<String>, from: u64, to: u64) -> Vec<(u64, u64)> {
    let mut known = Spans::default();
    let own = || b.spans.iter().filter(|((_, stream), _)| *stream == Stream::Own);
    for (_, spans) in own() {
        spans.0.iter().for_each(|s| known.add(s.0, s.1));
    }
    let mut missing = Spans::default();
    missing.add(from, b.cut.min(to));
    let mut look = |known: &Spans| {
        let mut to = to;
        while let Some(gap) = known.newest_gap(from, to) {
            missing.add(gap.0, gap.1);
            to = gap.0;
        }
    };
    look(&known);
    for url in asking {
        look(own().find(|((u, _), _)| u == url).map_or(&Spans::default(), |s| s.1));
    }
    missing.0
}

/// An own post other than a work; found by its id, in a sorted list.
struct Post {
    id: u64,
    at: u32,
    place: u32,
}

/// A work with all its versions is one post.
struct Work {
    first: u32,
    /// time and id of the newest version
    newest: (u32, u64),
    place: u32,
    /// deleted or withdrawn
    gone: bool,
}

/// What was deleted, by whom, and when. Sorted.
struct Deletions(Vec<(u64, u64, u32)>);

impl Deletions {
    /// The latest time: a work can be published again.
    fn at(&self, target: u64, by: u64) -> Option<u32> {
        let end = self.0.partition_point(|d| *d <= (target, by, u32::MAX));
        self.0[..end].last().filter(|d| (d.0, d.1) == (target, by)).map(|d| d.2)
    }
}

struct Person {
    /// where in the file their key is
    at: u32,
    muted: bool,
    from_me: u32,
    from_them: u32,
}

/// Everybody named, by the start of their key.
struct People<'a> {
    book: &'a Book,
    muted: &'a dyn Fn(&Key) -> bool,
    places: HashMap<u64, u32>,
    all: Vec<Person>,
}

impl People<'_> {
    fn place(&mut self, name: u64, at: u32) -> u32 {
        let (all, book, muted) = (&mut self.all, self.book, self.muted);
        *self.places.entry(name).or_insert_with(|| {
            all.push(Person { at, muted: book.key(at).is_none_or(|k| muted(&k)), from_me: 0, from_them: 0 });
            all.len() as u32 - 1
        })
    }
}

/// Nobody known, in a list of people.
const NOBODY: u32 = u32::MAX;

/// None: the file could not be read. `gaps` as `gaps` gives them.
pub(super) fn count(b: &Book, period: StatsPeriod, now: u64, local: LocalTime, muted: &dyn Fn(&Key) -> bool, gaps: &[(u64, u64)]) -> Option<Counts> {
    let today = local(now).0;
    let first_day = period.days().map(|d| today - d + 1);
    let start = first_day.map_or(NOSTR_START, |d| day_start(d, local));
    let counted = |at: u32| (start..=now).contains(&u64::from(at));
    let me = short(&b.me);
    let name = |w: Who| match w {
        Who::Nobody => None,
        Who::Me => Some(me),
        Who::Other { key, .. } => Some(short(key)),
    };

    // first what can change the meaning of records before it: posts, deletions, authors
    let mut posts: Vec<Post> = Vec::with_capacity(b.posts);
    let mut versions: Vec<(u64, u64, u32, u32, bool)> = vec![];
    let mut deletions = Deletions(vec![]);
    let mut authors: HashMap<u64, Option<(u64, u32)>> = HashMap::new();
    b.each(|item| match item {
        Item::Record(Record { sort: Sort::Deletion, target: Some(target), actor, at, .. }) => deletions.0.extend(name(actor).map(|by| (target, by, at))),
        Item::Record(r) if r.sort.is_work() => versions.push((r.target.unwrap_or_default(), r.id, r.at, r.place, r.withdrawn)),
        Item::Record(r) if r.sort.is_post() => posts.push(Post { id: r.id, at: r.at, place: r.place }),
        Item::Author { event, author } => {
            authors.insert(event, author);
        }
        _ => {}
    })?;
    deletions.0.sort_unstable();
    posts.sort_unstable_by_key(|p| p.id);

    // by address and by the id of each version
    let mut works: Vec<Work> = vec![];
    let mut work_places: HashMap<u64, u32> = HashMap::new();
    for (address, id, at, place, withdrawn) in versions {
        let i = *work_places.entry(address).or_insert_with(|| {
            works.push(Work { first: u32::MAX, newest: (0, 0), place: 0, gone: true });
            works.len() as u32 - 1
        });
        work_places.insert(id, i);
        if deletions.at(id, me).is_some() || deletions.at(address, me).is_some_and(|d| at <= d) {
            continue;
        }
        let w = &mut works[i as usize];
        w.first = w.first.min(at);
        if (at, id) >= w.newest {
            (w.newest, w.place, w.gone) = ((at, id), place, withdrawn);
        }
    }

    let mut days: BTreeMap<i64, u32> = BTreeMap::new();
    let mut hours = vec![0; 7 * 24];
    let alive = posts.iter().filter(|p| counted(p.at) && deletions.at(p.id, me).is_none()).map(|p| p.at);
    for at in alive.chain(works.iter().filter(|w| !w.gone && counted(w.first)).map(|w| w.first)) {
        let (day, hour) = local(at.into());
        *days.entry(day).or_default() += 1;
        hours[(day + 4).rem_euclid(7) as usize * 24 + usize::from(hour)] += 1;
    }
    if days.is_empty() {
        hours.clear();
    }

    let mut people = People { book: b, muted, places: HashMap::new(), all: vec![] };
    let (mut used, mut received): (HashMap<String, u32>, HashMap<String, u32>) = Default::default();
    let mut channels: HashMap<Key, u32> = HashMap::new();
    let (mut characters, mut text_posts) = (0, 0);
    // (post, kind of response) and who: each person counts once. Works come after the posts.
    let mut answers: Vec<(u32, u32)> = vec![];
    let mut invoices: HashSet<u64> = HashSet::new();
    b.each_record(|r| {
        if r.sort == Sort::Deletion || !counted(r.at) {
            return;
        }
        if r.sort != Sort::Zap && name(r.actor).is_some_and(|by| deletions.at(r.id, by).is_some()) {
            return;
        }
        if r.sort.is_post() {
            if r.sort.is_text() {
                characters += u64::from(r.characters);
                text_posts += 1;
            }
            if let (Sort::Message, Some(channel)) = (r.sort, r.target_key) {
                *channels.entry(*channel).or_default() += 1;
            }
            return;
        }
        if r.sort == Sort::Zap && !invoices.insert(r.text.get(..16).and_then(|t| u64::from_str_radix(t, 16).ok()).unwrap_or_default()) {
            return;
        }
        let own = r.target.and_then(|t| {
            let post = posts.binary_search_by_key(&t, |p| p.id).ok().map(|i| i as u32);
            post.or_else(|| Some(posts.len() as u32 + work_places.get(&t)?))
        });
        // None: ours
        let owner = match (own, r.owner) {
            (Some(_), _) | (_, Who::Me) => None,
            (_, Who::Other { key, at }) => Some((short(key), at)),
            (_, Who::Nobody) => match r.target.and_then(|t| authors.get(&t).copied().flatten()) {
                Some((name, _)) if name == me => None,
                Some(a) => Some(a),
                None => Some((0, NOBODY)),
            },
        };
        let tally = |all: &mut HashMap<String, u32>| match all.get_mut(r.text) {
            Some(n) => *n += 1,
            None => {
                all.insert(r.text.to_string(), 1);
            }
        };
        if r.actor == Who::Me {
            if r.sort == Sort::Reaction {
                tally(&mut used);
            }
            if let Some((name, at)) = owner.filter(|o| o.1 != NOBODY) {
                let p = people.place(name, at);
                people.all[p as usize].from_me += 1;
            }
            return;
        }
        if owner.is_some() {
            return;
        }
        let mut who = NOBODY;
        if let Who::Other { key, at } = r.actor {
            who = people.place(short(key), at);
            let p = &mut people.all[who as usize];
            if p.muted {
                return;
            }
            p.from_them += 1;
        }
        if r.sort == Sort::Reaction {
            tally(&mut received);
        }
        if let Some(post) = own {
            let kind = match r.sort {
                Sort::Reaction => 0,
                Sort::Reply => 1,
                Sort::Zap => 2,
                _ => 3,
            };
            // an eighth at a time: doubling would hold twice the memory
            if answers.len() == answers.capacity() {
                answers.reserve_exact(answers.len() / 8 + 512);
            }
            answers.push((post * 4 + kind, who));
        }
    })?;
    answers.sort_unstable();
    // nobody knows whether anonymous ones are the same person
    answers.dedup_by(|a, b| a == b && a.1 != NOBODY);

    let mut popular: Vec<((u32, u32, u64), u32, Response)> = vec![];
    for all in answers.chunk_by(|a, b| a.0 / 4 == b.0 / 4) {
        let post = all[0].0 as usize / 4;
        let (at, id, place) = match posts.get(post) {
            Some(p) if deletions.at(p.id, me).is_none() => (p.at, p.id, p.place),
            Some(_) => continue,
            None => match &works[post - posts.len()] {
                w if w.gone => continue,
                w => (w.first, w.newest.1, w.place),
            },
        };
        if !counted(at) {
            continue;
        }
        let mut x = Response::default();
        for (what, _) in all {
            *[&mut x.reactions, &mut x.replies, &mut x.zaps, &mut x.reposts][*what as usize % 4] += 1;
        }
        let rank = (x.total(), at, id);
        let i = popular.partition_point(|p| p.0 > rank);
        if i < POSTS {
            popular.insert(i, (rank, place, x));
            popular.truncate(POSTS);
        }
    }
    let popular = popular
        .into_iter()
        .filter_map(|((_, at, _), place, response)| {
            b.record(place, |r| {
                let identifier = r.sort.is_work().then(|| r.text.to_string());
                Some(PopularPost { id: *r.post?, sort: r.sort, at: at.into(), identifier, response })
            })?
        })
        .collect();

    let mut most: Vec<(u32, u32, u64, u32)> = people.places.iter().map(|(name, i)| (*i, *name)).filter_map(|(i, name)| {
        let p = &people.all[i as usize];
        (!p.muted && p.from_me + p.from_them > 0).then_some((p.from_me, p.from_them, name, i))
    }).collect();
    most.sort_unstable_by_key(|p| (std::cmp::Reverse((p.0, p.1)), p.2));
    most.truncate(PEOPLE);
    let people = most.into_iter().filter_map(|(_, _, _, i)| {
        let p = &people.all[i as usize];
        Some((b.key(p.at)?, p.from_me, p.from_them))
    }).collect();

    let mut channels: Vec<(Key, u32)> = channels.into_iter().collect();
    channels.sort_by_key(|c| (std::cmp::Reverse(c.1), c.0));
    channels.truncate(CHANNELS);

    let missing: Vec<(i64, i64)> = gaps.iter().map(|(from, to)| (local(*from).0, local(to - 1).0)).collect();
    Some(Counts { people, bars: bars(&days, first_day, today, &missing), hours, characters, text_posts, popular, used: reactions(used), received: reactions(received), channels })
}

/// Whether a moment lies on a day that is counted.
pub(super) fn in_period(period: StatsPeriod, at: u64, now: u64, local: LocalTime) -> bool {
    period.days().is_none_or(|d| local(at).0 > local(now).0 - d)
}

/// The first second of a local day.
fn day_start(day: i64, local: LocalTime) -> u64 {
    // no time zone is further away than this
    let (mut before, mut from) = ((day - 2) as u64 * DAY, (day + 2) as u64 * DAY);
    while from - before > 1 {
        let middle = (before + from) / 2;
        if local(middle).0 >= day { from = middle } else { before = middle }
    }
    from.max(NOSTR_START)
}

/// One bar per day, week (seven days, the last one ends today) or month. Those
/// without posts are there too. `missing`: first and last days, see `gaps`.
fn bars(days: &BTreeMap<i64, u32>, first_day: Option<i64>, today: i64, missing: &[(i64, i64)]) -> Vec<StatsBar> {
    let Some(oldest) = days.keys().next().copied() else { return vec![] };
    let mut bars: Vec<StatsBar>;
    let place: Box<dyn Fn(i64) -> usize>;
    if let Some(first) = first_day {
        let width = if today - first < 31 { 1 } else { 7 };
        bars = (first..=today).step_by(width as usize).map(|d| bar(date(d))).collect();
        place = Box::new(move |d| ((d - first) / width) as usize);
    } else {
        let month = |d: i64| {
            let (y, m, _) = date(d);
            i64::from(y) * 12 + i64::from(m) - 1
        };
        let first = month(oldest);
        bars = (first..=month(today)).map(|m| bar((m.div_euclid(12) as i32, m.rem_euclid(12) as u32 + 1, 1))).collect();
        place = Box::new(move |d| (month(d) - first).max(0) as usize);
    }
    for (d, n) in days {
        if let Some(b) = bars.get_mut(place(*d)) {
            b.count += n;
        }
    }
    // the month of the oldest post counts from its first day
    let first = first_day.unwrap_or_else(|| {
        let (y, m, _) = date(oldest);
        day_number(y, m, 1)
    });
    for (from, to) in missing.iter().filter(|m| m.1 >= first) {
        for b in bars.iter_mut().take(place(*to) + 1).skip(place(first.max(*from))) {
            b.missing = true;
        }
    }
    bars
}

fn bar((year, month, day): (i32, u32, u32)) -> StatsBar {
    StatsBar { year, month, day, count: 0, missing: false }
}

fn reactions(by_text: HashMap<String, u32>) -> Vec<(String, Option<String>, u32)> {
    let mut all: Vec<(String, Option<String>, u32)> = by_text
        .into_iter()
        .filter_map(|(t, n)| {
            let (content, url) = t.split_once('\0')?;
            Some((content.to_string(), (!url.is_empty()).then(|| url.to_string()), n))
        })
        .collect();
    all.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| (&a.0, &a.1).cmp(&(&b.0, &b.1))));
    all.truncate(REACTIONS);
    all
}

/// Events we answered, quoted, reposted or reacted to without saying whose they
/// are: `most` at a time.
pub(super) fn unknown_authors(b: &Book, most: usize) -> Vec<Key> {
    let mut known: Vec<u64> = Vec::with_capacity(b.posts);
    let all = b.each(|item| match item {
        Item::Record(r) if r.sort.is_work() => known.extend([Some(r.id), r.target].into_iter().flatten()),
        Item::Record(r) if r.sort.is_post() => known.push(r.id),
        Item::Author { event, .. } => known.push(event),
        _ => {}
    });
    known.sort_unstable();
    let (mut found, mut taken): (Vec<Key>, HashSet<u64>) = Default::default();
    let read = b.each_record(|r| {
        if let (Who::Me, Who::Nobody, Some(k), false) = (r.actor, r.owner, r.target_key, r.sort.is_post()) {
            if found.len() < most && known.binary_search(&short(k)).is_err() && taken.insert(short(k)) {
                found.push(*k);
            }
        }
    });
    if all.and(read).is_some() { found } else { vec![] }
}
