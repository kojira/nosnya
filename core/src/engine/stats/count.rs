//! Counts the records of one account. No clock and no time zone of its own:
//! both are handed in.
use std::collections::{HashMap, HashSet};

use super::records::{short, Book, Key, Record, Sort, ME, NONE};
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

#[derive(Debug, PartialEq)]
pub(super) struct PopularPost {
    pub id: Key,
    pub sort: Sort,
    pub at: u64,
    /// `d` of an article, song or drawing
    pub identifier: Option<String>,
    pub response: Response,
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Counts {
    /// (person, from us, from them)
    pub people: Vec<(Key, u32, u32)>,
    pub bars: Vec<StatsBar>,
    /// posts by local weekday (Sunday first) and hour; empty without posts
    pub hours: Vec<u32>,
    pub popular: Vec<PopularPost>,
    /// (content, picture, count)
    pub used: Vec<(String, Option<String>, u32)>,
    pub received: Vec<(String, Option<String>, u32)>,
    pub channels: Vec<(Key, u32)>,
}

/// One own post: a work with all its versions is one.
struct Post {
    /// place of the newest version in the records; NONE: deleted
    newest: u32,
    first: u32,
}

pub(super) fn count(b: &Book, period: StatsPeriod, now: u64, local: LocalTime, muted: &dyn Fn(&Key) -> bool) -> Counts {
    let today = local(now).0;
    let first_day = period.days().map(|d| today - d + 1);
    let counted = |at: u32| {
        let at = u64::from(at);
        at >= NOSTR_START && at <= now && first_day.is_none_or(|d| local(at).0 >= d)
    };

    // This runs every second while collecting: the tables hold the start of an
    // id or a place in a list, not whole ids.
    // what was deleted, by whom, and the latest time (a work can be published again)
    let mut deletions: HashMap<(u64, u32), u32> = HashMap::new();
    for r in b.records.iter().filter(|r| r.sort == Sort::Deletion && r.target != NONE) {
        let at = deletions.entry((short(&b.keys[r.target as usize]), r.actor)).or_default();
        *at = r.at.max(*at);
    }
    let deleted = |r: &Record| r.sort != Sort::Zap && deletions.contains_key(&(r.id, r.actor));

    let id = |r: &Record| b.keys[r.owner as usize];
    // own posts, found by event id and, for works, by address
    let mut posts: Vec<Post> = vec![];
    let mut places: HashMap<u64, u32> = HashMap::new();
    for (i, r) in b.records.iter().enumerate().filter(|(_, r)| r.sort.is_post()) {
        let name = if r.sort.is_work() { short(&b.keys[r.target as usize]) } else { r.id };
        let place = *places.entry(name).or_insert_with(|| {
            posts.push(Post { newest: NONE, first: u32::MAX });
            posts.len() as u32 - 1
        });
        places.insert(r.id, place);
        if deleted(r) || (r.sort.is_work() && deletions.get(&(name, r.actor)).is_some_and(|at| r.at <= *at)) {
            continue;
        }
        let p = &mut posts[place as usize];
        p.first = p.first.min(r.at);
        if p.newest == NONE || (r.at, id(r)) > (b.records[p.newest as usize].at, id(&b.records[p.newest as usize])) {
            p.newest = i as u32;
        }
    }
    let newest = |p: &Post| b.records.get(p.newest as usize).filter(|r| !r.withdrawn);

    let mut days: Vec<(i64, u8)> = vec![];
    let mut channels: HashMap<u32, u32> = HashMap::new();
    for p in posts.iter().filter(|p| counted(p.first)) {
        let Some(r) = newest(p) else { continue };
        days.push(local(u64::from(p.first)));
        if r.sort == Sort::Message && r.target != NONE {
            *channels.entry(r.target).or_default() += 1;
        }
    }

    let mut people: HashMap<u32, (u32, u32)> = HashMap::new();
    let (mut used, mut received): (HashMap<u32, u32>, HashMap<u32, u32>) = Default::default();
    let mut responses: HashMap<u32, Response> = HashMap::new();
    // (post, kind of response) and who: each person counts once
    let mut answers: Vec<(u32, u32)> = vec![];
    let mut invoices: HashSet<u32> = HashSet::new();
    let mut is_muted: HashMap<u32, bool> = HashMap::new();
    for r in &b.records {
        if r.sort.is_post() || r.sort == Sort::Deletion || !counted(r.at) || deleted(r) {
            continue;
        }
        if r.sort == Sort::Zap && !invoices.insert(r.text) {
            continue;
        }
        let own = b.keys.get(r.target as usize).and_then(|t| places.get(&short(t)).copied());
        let owner = if own.is_some() {
            ME
        } else if r.owner != NONE {
            r.owner
        } else {
            b.authors.get(&r.target).copied().unwrap_or(NONE)
        };
        if r.actor == ME {
            if r.sort == Sort::Reaction {
                *used.entry(r.text).or_default() += 1;
            }
            if owner != ME && owner != NONE {
                people.entry(owner).or_default().0 += 1;
            }
            continue;
        }
        if owner != ME || (r.actor != NONE && *is_muted.entry(r.actor).or_insert_with(|| muted(&b.keys[r.actor as usize]))) {
            continue;
        }
        if r.actor != NONE {
            people.entry(r.actor).or_default().1 += 1;
        }
        if r.sort == Sort::Reaction {
            *received.entry(r.text).or_default() += 1;
        }
        if let Some(place) = own {
            let kind = match r.sort {
                Sort::Reaction => 0,
                Sort::Reply => 1,
                Sort::Zap => 2,
                _ => 3,
            };
            answers.push((place * 4 + kind, r.actor));
        }
    }
    answers.sort_unstable();
    // nobody knows whether anonymous ones are the same person
    answers.dedup_by(|a, b| a == b && a.1 != NONE);
    for (what, _) in answers {
        let x = responses.entry(what / 4).or_default();
        *[&mut x.reactions, &mut x.replies, &mut x.zaps, &mut x.reposts][what as usize % 4] += 1;
    }

    let mut people: Vec<(Key, u32, u32)> = people.into_iter().map(|(p, (a, b_))| (b.keys[p as usize], a, b_)).filter(|p| !muted(&p.0)).collect();
    people.sort_by_key(|p| (std::cmp::Reverse(p.1 + p.2), p.0));
    people.truncate(PEOPLE);

    let mut popular: Vec<PopularPost> = responses
        .into_iter()
        .filter_map(|(place, response)| {
            let p = posts.get(place as usize).filter(|p| counted(p.first))?;
            let r = newest(p)?;
            let identifier = r.sort.is_work().then(|| b.texts[r.text as usize].clone());
            Some(PopularPost { id: id(r), sort: r.sort, at: p.first.into(), identifier, response })
        })
        .collect();
    popular.sort_by_key(|p| std::cmp::Reverse((p.response.total(), p.at, p.id)));
    popular.truncate(POSTS);

    let mut channels: Vec<(Key, u32)> = channels.into_iter().map(|(c, n)| (b.keys[c as usize], n)).collect();
    channels.sort_by_key(|c| (std::cmp::Reverse(c.1), c.0));
    channels.truncate(CHANNELS);

    let mut hours = vec![];
    if !days.is_empty() {
        hours = vec![0; 7 * 24];
        for (day, hour) in &days {
            hours[(day + 4).rem_euclid(7) as usize * 24 + usize::from(*hour)] += 1;
        }
    }
    Counts { people, bars: bars(&days, first_day, today), hours, popular, used: reactions(b, used), received: reactions(b, received), channels }
}

/// One bar per day, week (seven days, the last one ends today) or month. Those
/// without posts are there too.
fn bars(days: &[(i64, u8)], first_day: Option<i64>, today: i64) -> Vec<StatsBar> {
    let Some(oldest) = days.iter().map(|d| d.0).min() else { return vec![] };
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
        place = Box::new(move |d| (month(d) - first) as usize);
    }
    for (d, _) in days {
        if let Some(b) = bars.get_mut(place(*d)) {
            b.count += 1;
        }
    }
    bars
}

fn bar((year, month, day): (i32, u32, u32)) -> StatsBar {
    StatsBar { year, month, day, count: 0 }
}

fn reactions(b: &Book, by_text: HashMap<u32, u32>) -> Vec<(String, Option<String>, u32)> {
    let mut all: Vec<(String, Option<String>, u32)> = by_text
        .into_iter()
        .filter_map(|(t, n)| {
            let (content, url) = b.texts.get(t as usize)?.split_once('\0')?;
            Some((content.to_string(), (!url.is_empty()).then(|| url.to_string()), n))
        })
        .collect();
    all.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| (&a.0, &a.1).cmp(&(&b.0, &b.1))));
    all.truncate(REACTIONS);
    all
}
