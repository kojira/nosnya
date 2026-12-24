//! NIP-05: does the domain in an address (`name@domain`) list this public key?
//! A yes only means that; it does not say who the person is.
//!
//! Addresses in profiles are written by strangers, so those lookups only go to
//! public internet addresses. Results are kept per (public key, address): a
//! changed address starts without a result.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

const TIMEOUT: Duration = Duration::from_secs(8);
const MAX_BYTES: u64 = 512 * 1024;
/// lookups at the same time
const PARALLEL: usize = 4;
/// results kept on the device
const KEEP: usize = 1000;
/// a yes or no is asked again after a day, a failure after 10 minutes
const TTL: u64 = 86400;
const TTL_FAILED: u64 = 600;
/// our own address, while it is not a match: we may be fixing the server right now
const TTL_MINE: u64 = 60;

/// What is known about the address in a profile.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Nip05State {
    /// not checked yet, or being checked for the first time
    Unchecked,
    /// the domain lists this public key under this name
    Match,
    /// the domain answered: no such name, or another public key
    Mismatch,
    /// no usable answer (network, timeout, HTTP error, broken file): says nothing about the person
    Failed,
}

/// The answer of a domain about one name.
#[derive(Debug, PartialEq)]
pub(crate) enum Lookup {
    Found(String),
    NotListed,
    Failed,
}

/// Where a lookup may connect to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Reach {
    /// the user typed the address
    Any,
    /// the address comes from someone else: never this device or the local network
    PublicOnly,
}

/// `name@domain` (or `domain`, meaning `_@domain`) -> the lookup URL and the name.
pub(crate) fn url(addr: &str) -> Option<(String, String)> {
    let addr = addr.trim().trim_start_matches("nostr:");
    let (name, domain) = addr.split_once('@').unwrap_or(("_", addr));
    let ok = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    if !ok(name) || !ok(domain) || !domain.contains('.') || domain.starts_with('.') || domain.ends_with('.') {
        return None;
    }
    let name = name.to_lowercase();
    Some((format!("https://{domain}/.well-known/nostr.json?name={name}"), name))
}

/// Ask the domain of `addr` for its public key (one bounded HTTPS request).
pub(crate) fn lookup(addr: &str, reach: Reach) -> Lookup {
    match url(addr) {
        Some((url, name)) => fetch(&url, &name, reach, TIMEOUT),
        None => Lookup::Failed,
    }
}

fn fetch(url: &str, name: &str, reach: Reach, timeout: Duration) -> Lookup {
    let config = ureq::Agent::config_builder().tls_config(crate::tls::ureq_tls()).timeout_global(Some(timeout)).max_redirects(0);
    let agent: ureq::Agent = match reach {
        Reach::Any => config.build().into(),
        // no proxy: it would look the name up itself, past the address check
        Reach::PublicOnly => ureq::Agent::with_parts(config.proxy(None).build(), DefaultConnector::default(), PublicResolver::default()),
    };
    let Ok(mut resp) = agent.get(url).call() else { return Lookup::Failed };
    // redirects must be ignored, whatever they carry
    if !resp.status().is_success() {
        return Lookup::Failed;
    }
    match resp.body_mut().with_config().limit(MAX_BYTES).read_to_string() {
        Ok(body) => parse(&body, name),
        Err(_) => Lookup::Failed,
    }
}

fn parse(body: &str, name: &str) -> Lookup {
    let v: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let Some(names) = v.get("names").and_then(|n| n.as_object()) else { return Lookup::Failed };
    // some files list the name with capitals
    let listed = names.get(name).or_else(|| names.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, k)| k));
    let Some(key) = listed else { return Lookup::NotListed };
    match key.as_str().and_then(|k| nostr::prelude::PublicKey::from_hex(k).ok()) {
        Some(k) => Lookup::Found(k.to_hex()),
        None => Lookup::Failed,
    }
}

/// Looks names up as usual and keeps only public addresses. The connection
/// goes to the addresses checked here, so a second lookup cannot swap them.
#[derive(Debug, Default)]
struct PublicResolver(DefaultResolver);

impl Resolver for PublicResolver {
    fn resolve(&self, uri: &ureq::http::Uri, config: &ureq::config::Config, timeout: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let mut out = self.empty();
        for a in self.0.resolve(uri, config, timeout)?.iter().filter(|a| reachable(a.ip())) {
            out.push(*a);
        }
        if out.is_empty() { Err(ureq::Error::HostNotFound) } else { Ok(out) }
    }
}

fn reachable(ip: std::net::IpAddr) -> bool {
    if let std::net::IpAddr::V6(v6) = ip {
        // IPv6-only mobile networks reach IPv4 hosts through 64:ff9b::/96 (NAT64)
        if let [0x64, 0xff9b, 0, 0, 0, 0, a, b] = v6.segments() {
            return crate::relay::public_ip(std::net::Ipv4Addr::from((u32::from(a) << 16) | u32::from(b)).into());
        }
    }
    crate::relay::public_ip(ip)
}

#[derive(Default)]
struct Results {
    /// key -> result, when (unix seconds)
    done: HashMap<String, (Nip05State, u64)>,
    running: HashSet<String>,
}

type LookupFn = dyn Fn(&str) -> Lookup + Send + Sync;

/// Results of earlier checks, and the checks going on.
#[derive(Clone)]
pub(crate) struct Checks(Arc<Inner>);

struct Inner {
    path: PathBuf,
    results: Mutex<Results>,
    saving: Mutex<()>,
    slots: tokio::sync::Semaphore,
    /// bumped when a result changes (lists redraw)
    gen: AtomicU64,
    lookup: Box<LookupFn>,
}

/// None when the address cannot be checked. The `@` is needed here: a half
/// typed name with a dot in it is not a domain to ask.
fn key(pubkey: &str, addr: &str) -> Option<String> {
    let addr = addr.trim();
    (addr.contains('@') && url(addr).is_some()).then(|| format!("{pubkey} {}", addr.to_lowercase()))
}

fn fresh(state: Nip05State, at: u64, now: u64, mine: bool) -> bool {
    let ttl = match state {
        Nip05State::Match => TTL,
        _ if mine => TTL_MINE,
        Nip05State::Mismatch => TTL,
        _ => TTL_FAILED,
    };
    now.abs_diff(at) < ttl
}

impl Checks {
    pub(crate) fn open(path: String) -> Self {
        Self::with(path, |addr| lookup(addr, Reach::PublicOnly))
    }

    fn with(path: String, lookup: impl Fn(&str) -> Lookup + Send + Sync + 'static) -> Self {
        let done = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self(Arc::new(Inner {
            path: path.into(),
            results: Mutex::new(Results { done, running: HashSet::new() }),
            saving: Mutex::default(),
            slots: tokio::sync::Semaphore::new(PARALLEL),
            gen: AtomicU64::new(0),
            lookup: Box::new(lookup),
        }))
    }

    /// The last result, also while it is checked again. Never asks the network.
    pub(crate) fn state(&self, pubkey: &str, addr: &str) -> Nip05State {
        key(pubkey, addr).and_then(|k| self.0.results.lock().unwrap().done.get(&k).map(|r| r.0)).unwrap_or(Nip05State::Unchecked)
    }

    pub(crate) fn gen(&self) -> u64 {
        self.0.gen.load(Ordering::Acquire)
    }

    /// Check in the background unless the result is fresh or a check is going on.
    pub(crate) fn check(&self, rt: &tokio::runtime::Handle, pubkey: &str, addr: &str, mine: bool, done: impl Fn() + Send + 'static) {
        let Some(key) = self.begin(pubkey, addr, mine, now()) else { return };
        let (me, pubkey, addr) = (self.clone(), pubkey.to_string(), addr.trim().to_string());
        rt.spawn(async move {
            let Ok(_slot) = me.0.slots.acquire().await else { return };
            let c = me.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let state = match (c.0.lookup)(&addr) {
                    Lookup::Found(k) if k == pubkey => Nip05State::Match,
                    Lookup::Found(_) | Lookup::NotListed => Nip05State::Mismatch,
                    Lookup::Failed => Nip05State::Failed,
                };
                c.finish(key, state, now());
            })
            .await;
            done();
        });
    }

    fn begin(&self, pubkey: &str, addr: &str, mine: bool, now: u64) -> Option<String> {
        let key = key(pubkey, addr)?;
        let mut r = self.0.results.lock().unwrap();
        if r.done.get(&key).is_some_and(|(s, at)| fresh(*s, *at, now, mine)) || !r.running.insert(key.clone()) {
            return None;
        }
        Some(key)
    }

    fn finish(&self, key: String, state: Nip05State, now: u64) {
        {
            let mut r = self.0.results.lock().unwrap();
            r.running.remove(&key);
            r.done.insert(key, (state, now));
            while r.done.len() > KEEP {
                let Some(oldest) = r.done.iter().min_by_key(|(_, (_, at))| *at).map(|(k, _)| k.clone()) else { break };
                r.done.remove(&oldest);
            }
        }
        self.0.gen.fetch_add(1, Ordering::AcqRel);
        // one writer at a time, each with the newest results
        let _saving = self.0.saving.lock().unwrap();
        let json = serde_json::to_vec(&self.0.results.lock().unwrap().done).unwrap_or_default();
        let tmp = self.0.path.with_extension("tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &self.0.path);
        }
    }
}

fn now() -> u64 {
    nostr::prelude::Timestamp::now().as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc;

    const A: &str = "b0635d6a9851d3aed0cd6c495b282167acf761729078d975fc341b22650b07b9";
    const B: &str = "386058f50fb3ab679f9bcae74d731dea693874688d3064a504ef5f0fd5cdecb9";

    /// Answers every request with `response` ("" = never answers). Counts connections.
    fn server(response: String) -> (String, Arc<AtomicUsize>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/.well-known/nostr.json?name=bob", l.local_addr().unwrap());
        let seen = Arc::new(AtomicUsize::new(0));
        let count = seen.clone();
        std::thread::spawn(move || {
            let mut open = vec![];
            for mut s in l.incoming().flatten() {
                count.fetch_add(1, Ordering::SeqCst);
                if !response.is_empty() {
                    let _ = s.read(&mut [0; 4096]);
                    let _ = s.write_all(response.as_bytes());
                }
                open.push(s);
            }
        });
        (url, seen)
    }

    fn http(status: &str, body: &str) -> String {
        format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}", body.len())
    }

    fn ask(response: String) -> Lookup {
        fetch(&server(response).0, "bob", Reach::Any, Duration::from_secs(20))
    }

    fn names(name: &str, key: &str) -> String {
        serde_json::json!({"names": {name: key}}).to_string()
    }

    #[test]
    fn addresses() {
        assert_eq!(url("Bob@example.com").unwrap(), ("https://example.com/.well-known/nostr.json?name=bob".into(), "bob".into()));
        assert_eq!(url("example.com").unwrap().1, "_");
        for bad in ["bob", "a b@example.com", "bob@example.com/x", "bob@example.com:81", "bob@localhost", "a@b@example.com"] {
            assert!(url(bad).is_none(), "{bad}");
        }
        // always https, also for names that look local
        assert!(url("bob@127.0.0.1").unwrap().0.starts_with("https://"));
        assert!(url("bob@localhost.example.com").unwrap().0.starts_with("https://"));
    }

    #[test]
    fn answers() {
        assert_eq!(ask(http("200 OK", &names("bob", A))), Lookup::Found(A.into()));
        assert_eq!(ask(http("200 OK", &names("Bob", A))), Lookup::Found(A.into()));
        assert_eq!(ask(http("200 OK", &serde_json::json!({"names": {"BOB": B, "bob": A}}).to_string())), Lookup::Found(A.into()));
        assert_eq!(ask(http("200 OK", &names("alice", A))), Lookup::NotListed);
        assert_eq!(ask(http("200 OK", r#"{"names":{}}"#)), Lookup::NotListed);
    }

    #[test]
    fn no_usable_answer_is_a_failure_not_a_mismatch() {
        for (status, body) in [
            ("404 Not Found", names("bob", A)),
            ("500 Internal Server Error", names("bob", A)),
            ("200 OK", "{\"names\":".into()),
            ("200 OK", "<html></html>".into()),
            ("200 OK", "{}".into()),
            ("200 OK", names("bob", "npub1xyz")),
            ("200 OK", format!("{}{}", names("bob", A), " ".repeat(MAX_BYTES as usize))),
        ] {
            assert_eq!(ask(http(status, &body)), Lookup::Failed, "{status}");
        }
    }

    #[test]
    fn redirects_are_ignored() {
        let (target, seen) = server(http("200 OK", &names("bob", A)));
        let body = names("bob", A);
        for status in ["301 Moved Permanently", "302 Found", "307 Temporary Redirect"] {
            let r = format!("HTTP/1.1 {status}\r\nLocation: {target}\r\nContent-Length: {}\r\n\r\n{body}", body.len());
            assert_eq!(ask(r), Lookup::Failed);
        }
        assert_eq!(seen.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_silent_server_times_out() {
        assert_eq!(fetch(&server(String::new()).0, "bob", Reach::Any, Duration::from_millis(200)), Lookup::Failed);
    }

    #[test]
    fn strangers_addresses_never_reach_this_device_or_the_local_network() {
        let (url, seen) = server(http("200 OK", &names("bob", A)));
        assert_eq!(fetch(&url, "bob", Reach::PublicOnly, Duration::from_secs(20)), Lookup::Failed);
        assert_eq!(fetch(&url.replace("127.0.0.1", "localhost"), "bob", Reach::PublicOnly, Duration::from_secs(20)), Lookup::Failed);
        assert_eq!(seen.load(Ordering::SeqCst), 0);
        for ip in ["127.0.0.1", "10.0.0.1", "192.168.1.1", "172.16.0.1", "169.254.1.1", "100.64.0.1", "0.0.0.0", "::1", "fe80::1", "fd00::1", "::ffff:192.168.1.1", "64:ff9b::c0a8:101"] {
            assert!(!reachable(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["1.1.1.1", "2606:4700:4700::1111", "64:ff9b::101:101"] {
            assert!(reachable(ip.parse().unwrap()), "{ip}");
        }
    }

    fn file(name: &str) -> String {
        crate::disk_cache::tests::temp_dir(name).join("nip05.json").to_string_lossy().into_owned()
    }

    #[test]
    fn results_expire() {
        let c = Checks::with(file("nip05-ttl"), |_| Lookup::Failed);
        let mut at = 1_000_000;
        for (state, mine, ttl) in [
            (Nip05State::Match, false, TTL),
            (Nip05State::Mismatch, false, TTL),
            (Nip05State::Failed, false, TTL_FAILED),
            (Nip05State::Match, true, TTL),
            (Nip05State::Mismatch, true, TTL_MINE),
            (Nip05State::Failed, true, TTL_MINE),
        ] {
            at += 10 * TTL;
            let k = c.begin(A, "bob@example.com", mine, at).unwrap();
            // one check at a time for the same pair
            assert!(c.begin(A, "Bob@Example.com ", mine, at).is_none());
            c.finish(k, state, at);
            assert!(c.begin(A, "bob@example.com", mine, at + ttl - 1).is_none());
            let k = c.begin(A, "bob@example.com", mine, at + ttl).unwrap();
            // the earlier result stays while it is checked again
            assert_eq!(c.state(A, "bob@example.com"), state);
            c.finish(k, state, at + ttl);
        }
    }

    #[test]
    fn a_result_belongs_to_one_key_and_one_address_and_survives_a_restart() {
        let path = file("nip05-pair");
        let c = Checks::with(path.clone(), |_| Lookup::Failed);
        let k = c.begin(A, "bob@example.com", false, 5).unwrap();
        c.finish(k, Nip05State::Match, 5);
        for c in [c, Checks::with(path, |_| Lookup::Failed)] {
            assert_eq!(c.state(A, "Bob@example.com"), Nip05State::Match);
            assert_eq!(c.state(A, "bob2@example.com"), Nip05State::Unchecked);
            assert_eq!(c.state(B, "bob@example.com"), Nip05State::Unchecked);
            assert!(c.begin(A, "bob2@example.com", false, 5).is_some());
        }
    }

    #[test]
    fn the_oldest_results_go_first() {
        let c = Checks::with(file("nip05-keep"), |_| Lookup::Failed);
        for i in 0..KEEP as u64 + 1 {
            let k = c.begin(A, &format!("n{i}@example.com"), false, i).unwrap();
            c.finish(k, Nip05State::Match, i);
        }
        assert_eq!(c.0.results.lock().unwrap().done.len(), KEEP);
        assert_eq!(c.state(A, "n0@example.com"), Nip05State::Unchecked);
        assert_eq!(c.state(A, "n1@example.com"), Nip05State::Match);
    }

    #[test]
    fn checks_compare_the_key_and_run_a_few_at_a_time() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (started, starts) = mpsc::channel();
        let (go, gate) = mpsc::channel::<()>();
        let (started, gate) = (Mutex::new(started), Mutex::new(gate));
        let c = Checks::with(file("nip05-run"), move |addr| {
            started.lock().unwrap().send(()).unwrap();
            gate.lock().unwrap().recv().unwrap();
            match addr.split('@').next().unwrap() {
                "gone" => Lookup::NotListed,
                "down" => Lookup::Failed,
                _ => Lookup::Found(A.into()),
            }
        });
        let (done, finished) = mpsc::channel();
        let people = [(A, "bob"), (B, "bob"), (A, "gone"), (A, "down"), (A, "e"), (A, "f")];
        for (pk, name) in people.iter().chain(&people) {
            let done = done.clone();
            c.check(rt.handle(), pk, &format!("{name}@example.com"), false, move || done.send(()).unwrap());
        }
        // not an address to ask: nothing starts
        c.check(rt.handle(), A, "bob.smith", false, || panic!("checked"));
        for _ in 0..PARALLEL {
            starts.recv().unwrap();
        }
        assert_eq!(c.0.slots.available_permits(), 0);
        assert!(starts.try_recv().is_err());
        people.iter().for_each(|_| go.send(()).unwrap());
        people.iter().for_each(|_| finished.recv().unwrap());
        assert_eq!(starts.try_iter().count(), people.len() - PARALLEL);
        let states: Vec<_> = people.iter().map(|(pk, n)| c.state(pk, &format!("{n}@example.com"))).collect();
        use Nip05State::*;
        assert_eq!(states, [Match, Mismatch, Mismatch, Failed, Match, Match]);
        assert_eq!(c.gen(), people.len() as u64);
    }
}
