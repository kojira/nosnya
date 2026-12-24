//! Correct time without touching the system clock. A device clock that is off
//! by seconds would otherwise silently drop fresh posts and registrations.
use super::*;
use std::{
    net::SocketAddr,
    sync::atomic::{AtomicI64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    net::{lookup_host, UdpSocket},
    task::JoinSet,
    time::{sleep, timeout, Instant},
};

const SERVERS: [&str; 3] = [
    "time.apple.com:123",
    "time.google.com:123",
    "ntp.nict.jp:123",
];
const LIMIT: Duration = Duration::from_secs(5);
const INTERVAL: Duration = Duration::from_secs(600);
/// A network that is not up yet at login must not cost ten minutes of posts.
const RETRY: Duration = Duration::from_secs(60);
/// Two servers must be this close before either is believed.
const AGREE_MS: i64 = 500;
/// A correction this large also changes the `since` of open subscriptions.
const RESUBSCRIBE_MS: u64 = 5_000;
const NTP_EPOCH: u64 = 2_208_988_800;

/// Shared by one service instance; never global, so tests cannot affect each other.
#[derive(Clone, Default)]
pub(super) struct Clock {
    offset: Arc<AtomicI64>,
    /// Pretend that the device clock is wrong by this much.
    #[cfg(test)]
    pub skew: Arc<AtomicI64>,
}
impl Clock {
    fn device(&self) -> i64 {
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        #[cfg(test)]
        let ms = ms + self.skew.load(Ordering::Relaxed);
        ms
    }
    pub fn millis(&self) -> u64 {
        (self.device() + self.offset.load(Ordering::Relaxed)).max(0) as u64
    }
    pub fn now(&self) -> u64 {
        self.millis() / 1000
    }
    /// Returns whether time moved enough to renew the subscriptions.
    pub fn correct(&self, offset: i64) -> bool {
        self.offset.swap(offset, Ordering::Relaxed).abs_diff(offset) >= RESUBSCRIBE_MS
    }
    /// Waits, but returns early when the device clock was set or the machine slept:
    /// the last correction no longer fits.
    async fn wait(&self, total: Duration) {
        let (wall, start) = (self.device(), Instant::now());
        while start.elapsed() < total {
            sleep(Duration::from_secs(10)).await;
            let steady = start.elapsed().as_millis() as i64;
            if (self.device() - wall).abs_diff(steady) > 1000 {
                return;
            }
        }
    }
}

/// Unix milliseconds as a 32.32 NTP timestamp. Wraps with the NTP era (2036).
pub(super) fn ntp(ms: i64) -> u64 {
    let seconds = (ms.div_euclid(1000) as u64).wrapping_add(NTP_EPOCH);
    (seconds << 32) | (((ms.rem_euclid(1000) as u64) << 32) / 1000)
}
/// How far the device is behind (positive) or ahead, in milliseconds.
pub(super) fn parse(reply: &[u8], nonce: [u8; 8], sent: i64, received: i64) -> Option<i64> {
    let field = |at: usize| Some(u64::from_be_bytes(reply.get(at..at + 8)?.try_into().ok()?));
    let (arrived, left) = (field(32)?, field(40)?);
    let (leap, version, mode) = (reply[0] >> 6, (reply[0] >> 3) & 7, reply[0] & 7);
    if mode != 4
        || !matches!(version, 3 | 4)
        || leap == 3
        || !(1..=15).contains(&reply[1])
        || reply[24..32] != nonce
        || arrived == 0
        || left == 0
        || (left.wrapping_sub(arrived) as i64) < 0
    {
        return None;
    }
    // Wrapping differences stay right across the era change.
    let there = arrived.wrapping_sub(ntp(sent)) as i64;
    let back = left.wrapping_sub(ntp(received)) as i64;
    let offset = (i128::from(there) + i128::from(back)) / 2;
    Some(((offset * 1000 + (1 << 31)) >> 32) as i64)
}
async fn query(clock: Clock, server: SocketAddr) -> Option<i64> {
    use ring::rand::SecureRandom;
    let any = if server.is_ipv6() {
        "[::]:0"
    } else {
        "0.0.0.0:0"
    };
    let socket = UdpSocket::bind(any).await.ok()?;
    // A connected socket only receives datagrams from this address and port.
    socket.connect(server).await.ok()?;
    let mut nonce = [0; 8];
    ring::rand::SystemRandom::new().fill(&mut nonce).ok()?;
    let mut request = [0; 48];
    request[0] = 0x23; // version 4, client
    request[40..].copy_from_slice(&nonce);
    let (sent, start) = (clock.device(), Instant::now());
    socket.send(&request).await.ok()?;
    let mut reply = [0; 512];
    loop {
        let n = socket.recv(&mut reply).await.ok()?;
        let received = sent + start.elapsed().as_millis() as i64;
        // Ignore junk; the caller's deadline ends the wait.
        if let Some(offset) = parse(&reply[..n], nonce, sent, received) {
            return Some(offset);
        }
    }
}
/// One answer per name, over whichever of IPv6 and IPv4 works.
async fn ask(clock: Clock, server: String, limit: Duration) -> Option<i64> {
    timeout(limit, async {
        let addresses: Vec<_> = lookup_host(server).await.ok()?.collect();
        let mut tries = JoinSet::new();
        for v6 in [true, false] {
            if let Some(a) = addresses.iter().find(|a| a.is_ipv6() == v6) {
                tries.spawn(query(clock.clone(), *a));
            }
        }
        while let Some(answer) = tries.join_next().await {
            if let Ok(Some(offset)) = answer {
                return Some(offset);
            }
        }
        None
    })
    .await
    .ok()?
}
/// The middle of the two closest answers, if they agree.
pub(super) fn agreed(answers: &mut [i64]) -> Option<i64> {
    answers.sort_unstable();
    let pair = answers.windows(2).min_by_key(|p| p[1] - p[0])?;
    (pair[1] - pair[0] <= AGREE_MS).then(|| pair[0] + (pair[1] - pair[0]) / 2)
}
pub(super) async fn measure(clock: &Clock, servers: &[String], limit: Duration) -> Option<i64> {
    let mut pending = JoinSet::new();
    for server in servers {
        pending.spawn(ask(clock.clone(), server.clone(), limit));
    }
    let mut answers = vec![];
    while let Some(answer) = pending.join_next().await {
        if let Ok(Some(offset)) = answer {
            answers.push(offset);
            if let Some(offset) = agreed(&mut answers) {
                return Some(offset);
            }
        }
    }
    None
}
fn servers() -> Vec<String> {
    SERVERS.map(String::from).to_vec()
}
/// `--check-clock`: measure once without keys, database or relays.
pub(super) async fn check() -> bool {
    let offset = measure(&Clock::default(), &servers(), LIMIT).await;
    match offset {
        Some(ms) => println!("clock offset {:+.3}s", ms as f64 / 1000.0),
        None => println!("clock offset unknown: no two time servers agree"),
    }
    offset.is_some()
}
/// Runs beside the relays, which never wait for a measurement.
pub(super) async fn run(app: App, admin: Option<String>) {
    let servers = servers();
    let mut alarm = alarm::Alarm::new(Instant::now());
    loop {
        let found = measure(&app.clock, &servers, LIMIT).await;
        let line = if let Some(offset) = found {
            if app.clock.correct(offset) {
                app.notify();
            }
            alarm
                .measured(&app, admin.as_deref(), offset, Instant::now())
                .unwrap_or_else(|_| Some("clock alert failed".into()))
        } else {
            alarm.failed(Instant::now())
        };
        if let Some(line) = line {
            eprintln!("{line}");
        }
        app.clock
            .wait(if found.is_some() { INTERVAL } else { RETRY })
            .await;
    }
}
