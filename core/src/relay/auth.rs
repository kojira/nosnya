//! NIP-42, only where a relay insists. A challenge is only remembered; it is
//! answered when the relay refuses, with `auth-required:`, an event of ours or
//! (on the relays we use, not on temporary connections) something we want to read.
//! Never for forwarding, so other relays do not learn who we are.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nostr::prelude::{Event, EventBuilder, FinalizeEvent, FinalizeUnsignedEvent, Kind, Tag};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::engine::Signer;

#[cfg(test)]
mod tests;

/// Longer challenges are ignored (the relay is then one we cannot log in to).
const MAX_CHALLENGE: usize = 1024;
/// For the relay's challenge, and for its answer to our AUTH.
const ANSWER_WAIT: Duration = Duration::from_secs(10);
/// Connections on which one post may ask for a signature, when a relay keeps
/// dropping the connection instead of answering.
const MAX_TRIES: u8 = 3;

/// Only its author may publish it (NIP-70 `["-"]` tag).
pub(super) fn is_protected(event: &Value) -> bool {
    event["tags"].as_array().is_some_and(|tags| tags.iter().any(|t| t[0] == "-"))
}

/// An event of ours the relay wants its author logged in for.
pub(super) struct Held {
    pub id: String,
    /// the EVENT message
    pub msg: String,
    pub author: String,
}

/// What the connection has to do next.
#[derive(Debug, PartialEq)]
pub(super) enum Step {
    Sign { author: String, challenge: String },
    Send(String),
    /// this relay will not take the post with this id
    Refuse(String),
    /// this relay will not answer the request with this id
    Unread(String),
    /// one-shot requests ended unanswered before this login: ask them again
    AskAgain,
}

/// A request open on this connection.
struct Read {
    /// the REQ message
    msg: String,
    refused: bool,
    /// sent again after a login; once is all it gets
    resent: bool,
    /// all stored events came (EOSE)
    answered: bool,
}

/// Ids of `query_eose`, `query_pages`, `raw_page` and `request_once`.
fn one_shot(id: &str) -> bool {
    id.strip_prefix(['h', 'q', 's', 'b']).is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()))
}

impl Read {
    fn missed(&self, id: &str) -> bool {
        self.refused && !self.resent && one_shot(id)
    }
}

enum Stage {
    NoChallenge(Instant),
    Signing,
    Sent(Instant),
    LoggedIn,
    Failed,
}

struct Account {
    stage: Stage,
    auth_id: Option<String>,
    /// (post id, EVENT message) to send again after the login
    held: Vec<(String, String)>,
    resent: BTreeSet<String>,
}

impl Account {
    fn fail(&mut self) -> Vec<Step> {
        self.stage = Stage::Failed;
        self.held.drain(..).map(|(id, _)| Step::Refuse(id)).collect()
    }
}

/// Logins on one relay. Accounts are kept apart: being logged in as one says
/// nothing about another. Each signs at most once per connection.
#[derive(Default)]
pub(super) struct Session {
    challenge: Option<String>,
    accounts: BTreeMap<String, Account>,
    /// post id -> connections it was held on (MAX_TRIES once refused)
    tries: BTreeMap<String, u8>,
    reads: BTreeMap<String, Read>,
    /// whom reading logs in as, and the connections it asked on without success
    /// (MAX_TRIES once refused)
    reader: (String, u8),
    missed: bool,
}

impl Session {
    /// A new connection knows neither the old challenge nor the old logins.
    pub fn reconnected(&mut self) {
        self.challenge = None;
        self.accounts.clear();
        self.missed |= self.reads.iter().any(|(id, r)| r.missed(id));
        self.reads.clear();
    }

    /// Follow the requests we open and close.
    pub fn sending(&mut self, msg: &str) {
        if let Some(id) = super::sub_id_of(msg, "[\"REQ\"") {
            self.reads.insert(id, Read { msg: msg.to_owned(), refused: false, resent: false, answered: false });
        } else if let Some(id) = super::sub_id_of(msg, "[\"CLOSE\"") {
            self.missed |= self.reads.remove(&id).is_some_and(|r| r.missed(&id));
        }
    }

    /// Follow EOSE. True for what says nothing new: a relay ending a one-shot
    /// request that it has answered.
    pub fn over_already(&mut self, text: &str) -> bool {
        if let Some(read) = super::sub_id_of(text, "[\"EOSE\"").and_then(|id| self.reads.get_mut(&id)) {
            read.answered = true;
        }
        super::sub_id_of(text, "[\"CLOSED\"").is_some_and(|id| one_shot(&id) && self.reads.get(&id).is_some_and(|r| r.answered))
    }

    /// The relay answered `auth-required:` to a request. None: it stays refused.
    pub fn read_refused(&mut self, id: &str, me: Option<String>) -> Option<Vec<Step>> {
        let read = self.reads.get_mut(id)?;
        if read.resent { return None; }
        read.refused = true;
        // it is still sent again if we log in later (e.g. for a post)
        let me = me?;
        if self.reader.0 != me { self.reader = (me.clone(), 0); }
        match self.accounts.get(&me).map(|a| &a.stage) {
            Some(Stage::Failed) => None,
            Some(Stage::LoggedIn) => Some(self.read_again()),
            Some(_) => Some(vec![]),
            None if self.reader.1 >= MAX_TRIES => None,
            None => {
                self.reader.1 += 1;
                Some(self.log_in(&me))
            }
        }
    }

    fn read_again(&mut self) -> Vec<Step> {
        self.reads.values_mut().filter(|r| r.refused && !r.resent).map(|r| {
            r.resent = true;
            Step::Send(r.msg.clone())
        }).collect()
    }

    /// The login of `author` failed: `steps`, and nobody waits for what we read as them.
    fn failed(&mut self, author: &str, steps: Vec<Step>) -> Vec<Step> {
        let mut steps = self.over(steps);
        if self.reader.0 == author {
            self.reader.1 = MAX_TRIES;
            steps.extend(self.reads.iter().filter(|(_, r)| r.refused && !r.resent).map(|(id, _)| Step::Unread(id.clone())));
        }
        steps
    }

    fn account(&mut self, author: &str) -> &mut Account {
        self.accounts.entry(author.to_owned()).or_insert_with(|| Account {
            stage: Stage::NoChallenge(Instant::now() + ANSWER_WAIT),
            auth_id: None,
            held: vec![],
            resent: BTreeSet::new(),
        })
    }

    /// Ask for the signature, unless that was done or the challenge is still to come.
    fn log_in(&mut self, author: &str) -> Vec<Step> {
        let challenge = self.challenge.clone();
        let account = self.account(author);
        match (&account.stage, challenge) {
            (Stage::NoChallenge(_), Some(challenge)) => {
                account.stage = Stage::Signing;
                vec![Step::Sign { author: author.to_owned(), challenge }]
            }
            _ => vec![],
        }
    }

    /// Takes `AUTH` and the `OK` to our own AUTH; None for every other message.
    pub fn message(&mut self, text: &str) -> Option<Vec<Step>> {
        if text.starts_with("[\"AUTH\"") {
            self.challenge = Some(text).filter(|t| t.len() <= 8 * MAX_CHALLENGE)
                .and_then(|t| serde_json::from_str::<Value>(t).ok())
                .and_then(|v| v[1].as_str().map(str::to_owned))
                .filter(|c| !c.is_empty() && c.len() <= MAX_CHALLENGE);
            let challenge = self.challenge.as_ref()?;
            let waiting = self.accounts.iter_mut().filter(|(_, a)| matches!(a.stage, Stage::NoChallenge(_)));
            return Some(waiting.map(|(author, a)| {
                a.stage = Stage::Signing;
                Step::Sign { author: author.clone(), challenge: challenge.clone() }
            }).collect());
        }
        if self.accounts.is_empty() || !text.starts_with("[\"OK\"") { return None; }
        let v: Value = serde_json::from_str(text).ok()?;
        let (author, account) = self.accounts.iter_mut().find(|(_, a)| a.auth_id.is_some() && a.auth_id.as_deref() == v[1].as_str())?;
        if !matches!(account.stage, Stage::Sent(_)) { return Some(vec![]); }
        if v[2] != true {
            let (author, steps) = (author.clone(), account.fail());
            return Some(self.failed(&author, steps));
        }
        account.stage = Stage::LoggedIn;
        let held = std::mem::take(&mut account.held);
        let mut steps: Vec<Step> = held.into_iter().map(|(id, msg)| {
            account.resent.insert(id);
            Step::Send(msg)
        }).collect();
        if self.reader.0 == *author { self.reader.1 = 0; }
        steps.extend(self.read_again());
        if std::mem::take(&mut self.missed) { steps.push(Step::AskAgain); }
        Some(steps)
    }

    /// The relay answered `auth-required:` to an event of ours.
    pub fn required(&mut self, post: Held) -> Vec<Step> {
        let steps = self.hold(post);
        self.over(steps)
    }

    /// What was refused once never asks for another signature.
    fn over(&mut self, steps: Vec<Step>) -> Vec<Step> {
        for step in &steps {
            if let Step::Refuse(id) = step { self.tries.insert(id.clone(), MAX_TRIES); }
        }
        steps
    }

    fn hold(&mut self, post: Held) -> Vec<Step> {
        let account = self.account(&post.author);
        if account.held.iter().any(|(id, _)| *id == post.id) { return vec![]; }
        // still refused after the login, or the login failed
        if matches!(account.stage, Stage::Failed) || account.resent.contains(&post.id) {
            return vec![Step::Refuse(post.id)];
        }
        let tries = self.tries.entry(post.id.clone()).or_default();
        *tries += 1;
        if *tries > MAX_TRIES { return vec![Step::Refuse(post.id)]; }
        let account = self.account(&post.author);
        if matches!(account.stage, Stage::LoggedIn) {
            // it was on its way when the login went through
            account.resent.insert(post.id);
            return vec![Step::Send(post.msg)];
        }
        account.held.push((post.id, post.msg));
        self.log_in(&post.author)
    }

    /// The signer answered; None when it refused or did not answer.
    pub fn signed(&mut self, author: &str, event: Option<Event>) -> Vec<Step> {
        let Some(account) = self.accounts.get_mut(author) else { return vec![] };
        let Some(event) = event else {
            let steps = account.fail();
            return self.failed(author, steps);
        };
        account.stage = Stage::Sent(Instant::now() + ANSWER_WAIT);
        account.auth_id = Some(event.id.to_hex());
        vec![Step::Send(format!("[\"AUTH\",{}]", event.as_json()))]
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.accounts.values().filter_map(|a| match a.stage {
            Stage::NoChallenge(t) | Stage::Sent(t) => Some(t),
            _ => None,
        }).min()
    }

    /// The relay did not answer in time.
    pub fn expire(&mut self, now: Instant) -> Vec<Step> {
        let late: Vec<(String, Vec<Step>)> = self.accounts.iter_mut()
            .filter(|(_, a)| matches!(a.stage, Stage::NoChallenge(t) | Stage::Sent(t) if t <= now))
            .map(|(author, a)| (author.clone(), a.fail())).collect();
        late.into_iter().flat_map(|(author, steps)| self.failed(&author, steps)).collect()
    }

    pub fn signing(&self) -> bool {
        self.accounts.values().any(|a| matches!(a.stage, Stage::Signing))
    }
}

/// Resolves at `at`, never without one.
pub(super) async fn until(at: Option<Instant>) {
    match at {
        Some(t) => tokio::time::sleep_until(t).await,
        None => std::future::pending().await,
    }
}

/// The answer of the signer for one account (author, AUTH event).
pub(super) type Signed = (String, Option<Event>);

/// The engine's current account, which is the only key AUTH is signed with.
#[derive(Default)]
pub(crate) struct AuthKeys {
    pub keys: Arc<Mutex<Option<Signer>>>,
    /// requests waiting in the signer app (shared with posts)
    pub waiting: Arc<AtomicUsize>,
    /// signer apps are asked for one login at a time (some answer "busy" otherwise)
    turn: tokio::sync::Mutex<()>,
    /// requests the signer app left unanswered: whoever was queued behind one gives up
    unanswered: AtomicU64,
}

struct Waiting(Arc<AtomicUsize>);
impl Drop for Waiting {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl AuthKeys {
    /// Sign in the background; the answer goes to `reply`, whose receiver ends
    /// with the connection the challenge belongs to.
    pub fn sign(self: &Arc<Self>, rt: &tokio::runtime::Handle, url: &str, author: String, challenge: String, reply: &mpsc::UnboundedSender<Signed>, on_change: &Arc<dyn Fn() + Send + Sync>) {
        let (this, url, reply, on_change) = (self.clone(), url.to_owned(), reply.clone(), on_change.clone());
        rt.spawn(async move {
            let event = this.event(&url, &author, &challenge, &reply, &on_change).await;
            let _ = reply.send((author, event));
            on_change();
        });
    }

    /// The account to read as; None when it cannot sign.
    pub fn reader(&self) -> Option<String> {
        self.keys.lock().unwrap().as_ref().filter(|s| !matches!(s, Signer::ReadOnly(_))).map(|s| s.pubkey().to_hex())
    }

    /// The current account, only while it is `author`.
    fn signer(&self, author: &str) -> Option<Signer> {
        self.keys.lock().unwrap().clone().filter(|s| s.pubkey().to_hex() == author)
    }

    async fn event(&self, url: &str, author: &str, challenge: &str, reply: &mpsc::UnboundedSender<Signed>, on_change: &Arc<dyn Fn() + Send + Sync>) -> Option<Event> {
        let tags = [Tag::parse(["relay", url]).ok()?, Tag::parse(["challenge", challenge]).ok()?];
        let auth = || EventBuilder::new(Kind::Authentication, "").tags(tags.clone());
        match self.signer(author)? {
            Signer::ReadOnly(_) => None,
            Signer::Local(keys) => auth().finalize(&keys).ok(),
            Signer::Remote(_) => {
                self.waiting.fetch_add(1, Ordering::AcqRel);
                let _waiting = Waiting(self.waiting.clone());
                on_change();
                let unanswered = self.unanswered.load(Ordering::Acquire);
                let _turn = self.turn.lock().await;
                if reply.is_closed() || self.unanswered.load(Ordering::Acquire) != unanswered { return None; }
                // the account may have changed while we were queued
                let Some(Signer::Remote(remote)) = self.signer(author) else { return None };
                let asked = Instant::now();
                let signed = remote.sign(auth().finalize_unsigned(remote.user_pubkey())).await;
                if signed.is_err() && asked.elapsed() >= crate::nip46::REQUEST_TIMEOUT {
                    self.unanswered.fetch_add(1, Ordering::AcqRel);
                }
                // nothing but the login we asked for goes to the relay
                signed.ok().filter(|e| e.kind == Kind::Authentication && e.tags.iter().eq(tags.iter()))
            }
        }
    }
}

struct Delivery {
    since: std::time::Instant,
    /// background deliveries still running
    busy: usize,
    refused: bool,
}

/// Protected posts no relay has taken yet.
#[derive(Default)]
pub(super) struct Deliveries(Mutex<BTreeMap<String, Delivery>>);

/// While it lives, the post is not given up.
pub(super) struct Busy {
    of: Arc<Deliveries>,
    id: String,
    on_change: Arc<dyn Fn() + Send + Sync>,
}
impl Drop for Busy {
    fn drop(&mut self) {
        if let Some(d) = self.of.0.lock().unwrap().get_mut(&self.id) { d.busy -= 1; }
        (self.on_change)();
    }
}

impl Deliveries {
    pub fn begin(self: &Arc<Self>, id: &str, on_change: &Arc<dyn Fn() + Send + Sync>) -> Busy {
        {
            let mut all = self.0.lock().unwrap();
            all.retain(|_, d| d.busy > 0 || d.since.elapsed() < super::OUTBOX_TTL);
            all.entry(id.to_owned()).or_insert_with(|| Delivery { since: std::time::Instant::now(), busy: 0, refused: false }).busy += 1;
        }
        Busy { of: self.clone(), id: id.to_owned(), on_change: on_change.clone() }
    }

    /// `begin` for a post already followed (None once it was accepted or given up).
    pub fn resume(self: &Arc<Self>, id: &str, on_change: &Arc<dyn Fn() + Send + Sync>) -> Option<Busy> {
        self.0.lock().unwrap().get_mut(id)?.busy += 1;
        Some(Busy { of: self.clone(), id: id.to_owned(), on_change: on_change.clone() })
    }

    /// Accepted, or given up: true when it was still followed.
    pub fn remove(&self, id: &str) -> bool {
        self.0.lock().unwrap().remove(id).is_some()
    }

    pub fn refused(&self, id: &str) {
        if let Some(d) = self.0.lock().unwrap().get_mut(id) { d.refused = true; }
    }

    /// (id, a relay refused it) of those without a running delivery.
    pub fn idle(&self) -> Vec<(String, bool)> {
        self.0.lock().unwrap().iter().filter(|(_, d)| d.busy == 0).map(|(id, d)| (id.clone(), d.refused)).collect()
    }
}
