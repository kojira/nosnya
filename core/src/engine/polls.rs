//! Polls (NIP-88): a kind 1068 poll names its options; kind 1018 responses are
//! counted one per person (their newest response before the poll ends).
use super::*;
use crate::store::FeedNote;

pub(crate) const KIND_POLL: u32 = 1068;
pub(crate) const KIND_POLL_RESPONSE: u32 = 1018;
/// relay tags of a poll asked for its responses (and sent our response)
const POLL_RELAYS: usize = 4;
/// responses read from the database per poll
const POLL_RESPONSES_MAX: u32 = 5000;

/// One option of a poll with its count.
#[derive(uniffi::Record, Clone, PartialEq, Debug)]
pub struct PollOption {
    pub id: String,
    pub label: String,
    pub votes: u32,
    /// our counted response chose it
    pub mine: bool,
}

/// A poll and its results so far.
#[derive(uniffi::Record, Clone, PartialEq, Debug)]
pub struct Poll {
    pub id: String,
    pub options: Vec<PollOption>,
    /// `polltype` multiplechoice (several options per person)
    pub multiple: bool,
    /// unix seconds after which responses are not counted
    pub ends_at: Option<u64>,
    pub ended: bool,
    /// people counted
    pub total: u32,
    /// option ids of our counted response (empty: we have not voted)
    pub mine: Vec<String>,
}

/// The parts of a kind 1068 event a poll needs.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct PollSpec {
    pub options: Vec<(String, String)>,
    pub multiple: bool,
    pub ends_at: Option<u64>,
    pub relays: Vec<String>,
}

fn tag_values<'a>(tags: &'a [Vec<String>], name: &'a str) -> impl Iterator<Item = &'a Vec<String>> + 'a {
    tags.iter().filter(move |t| t.first().map(String::as_str) == Some(name))
}

/// Options (unique, non-empty ids), polltype, endsAt and relay tags. None when
/// not a poll or no option can be read.
pub(crate) fn parse_poll(n: &FeedNote) -> Option<PollSpec> {
    if n.kind != KIND_POLL {
        return None;
    }
    let mut options: Vec<(String, String)> = vec![];
    for t in tag_values(&n.tags, "option") {
        let (Some(id), Some(label)) = (t.get(1).map(|s| s.trim()), t.get(2)) else { continue };
        if !id.is_empty() && !options.iter().any(|(o, _)| o == id) {
            options.push((id.to_string(), label.clone()));
        }
    }
    if options.is_empty() {
        return None;
    }
    let multiple = tag_values(&n.tags, "polltype").next().and_then(|t| t.get(1)).is_some_and(|p| p == "multiplechoice");
    let ends_at = tag_values(&n.tags, "endsAt").next().and_then(|t| t.get(1)?.trim().parse::<u64>().ok());
    let mut relays: Vec<String> = vec![];
    for url in tag_values(&n.tags, "relay").filter_map(|t| cluster::normalize_relay_url(t.get(1)?)) {
        if relays.len() < POLL_RELAYS && !relays.contains(&url) {
            relays.push(url);
        }
    }
    Some(PollSpec { options, multiple, ends_at, relays })
}

/// NIP-88 counting: each person's newest response at or before `ends_at`;
/// singlechoice uses only its first `response` tag. Unknown option ids are
/// ignored, and a response with none left does not count.
pub(crate) fn tally(id: &str, spec: &PollSpec, responses: &[FeedNote], me: Option<&str>, now: u64) -> Poll {
    let mut newest: HashMap<&str, &FeedNote> = HashMap::new();
    for r in responses.iter().filter(|r| r.kind == KIND_POLL_RESPONSE) {
        if spec.ends_at.is_some_and(|end| r.created_at > end) {
            continue;
        }
        if !tag_values(&r.tags, "e").any(|t| t.get(1).map(String::as_str) == Some(id)) {
            continue;
        }
        let keep = newest.get(r.pubkey.as_str()).is_none_or(|old| (r.created_at, &r.id) > (old.created_at, &old.id));
        if keep {
            newest.insert(&r.pubkey, r);
        }
    }
    let mut votes = vec![0u32; spec.options.len()];
    let mut total = 0;
    let mut mine: Vec<String> = vec![];
    for (who, r) in newest {
        let picked: Vec<usize> = {
            let ids = tag_values(&r.tags, "response").filter_map(|t| t.get(1));
            let ids: Vec<&String> = if spec.multiple { ids.collect() } else { ids.take(1).collect() };
            let mut out: Vec<usize> = vec![];
            for i in ids.into_iter().filter_map(|o| spec.options.iter().position(|(id, _)| id == o)) {
                if !out.contains(&i) {
                    out.push(i);
                }
            }
            out
        };
        if picked.is_empty() {
            continue;
        }
        total += 1;
        for &i in &picked {
            votes[i] += 1;
        }
        if me == Some(who) {
            mine = picked.iter().map(|&i| spec.options[i].0.clone()).collect();
        }
    }
    Poll {
        id: id.to_string(),
        options: spec
            .options
            .iter()
            .zip(votes)
            .map(|((oid, label), votes)| PollOption { mine: mine.contains(oid), id: oid.clone(), label: label.clone(), votes })
            .collect(),
        multiple: spec.multiple,
        ends_at: spec.ends_at,
        ended: spec.ends_at.is_some_and(|end| now > end),
        total,
        mine,
    }
}

#[uniffi::export]
impl Engine {
    /// The poll (kind 1068) `id` with its results from stored responses. The
    /// first call asks the poll's relays (up to 4) and ours for responses.
    pub fn poll(&self, id: String) -> Option<Poll> {
        let n = self.store.feed(&serde_json::json!({"ids": [id]}), 1, None).ok()?.into_iter().next()?;
        let spec = parse_poll(&n)?;
        self.request_poll_responses(&id, &spec);
        let responses = self.store.feed(&serde_json::json!({"kinds": [KIND_POLL_RESPONSE], "#e": [id]}), POLL_RESPONSES_MAX, None).unwrap_or_default();
        Some(tally(&id, &spec, &responses, self.my_pubkey().as_deref(), Timestamp::now().as_secs()))
    }

    /// Vote (kind 1018) for `option_ids` (one for a singlechoice poll). Sent to
    /// the poll's relays and our write relays. Blocks while a remote signer signs.
    pub fn vote_poll(&self, id: String, option_ids: Vec<String>) -> Result<Vec<String>, NosnyaError> {
        let signer = self.keys.lock().unwrap().clone().ok_or_else(|| NosnyaError::Msg("鍵を設定してください".into()))?;
        let n = self.store.feed(&serde_json::json!({"ids": [id]}), 1, None).ok().and_then(|v| v.into_iter().next());
        let spec = n.as_ref().and_then(parse_poll).ok_or_else(|| NosnyaError::Msg("投票が見つかりません".into()))?;
        if spec.ends_at.is_some_and(|end| Timestamp::now().as_secs() > end) {
            return Err(NosnyaError::Msg("この投票は終了しました".into()));
        }
        let mut picked: Vec<&str> = vec![];
        for o in &option_ids {
            if spec.options.iter().any(|(oid, _)| oid == o) && !picked.contains(&o.as_str()) {
                picked.push(o);
            }
        }
        if picked.is_empty() || (!spec.multiple && picked.len() > 1) {
            return Err(NosnyaError::Msg("選択肢を選んでください".into()));
        }
        let mut tags = vec![Tag::parse(["e", id.as_str()])?];
        for o in picked {
            tags.push(Tag::parse(["response", o])?);
        }
        if self.send_client_tag.load(std::sync::atomic::Ordering::Acquire) {
            tags.push(Tag::parse(["client", CLIENT_NAME])?);
        }
        let ev = self.sign_now(EventBuilder::new(Kind::PollResponse, "").tags(tags), &signer)?;
        let json = ev.as_json();
        self.store.ingest_own_event(&json)?;
        self.dirty.store(true, std::sync::atomic::Ordering::Release);
        Ok(self.pool.publish_poll_response(&ev, &json, &spec.relays))
    }
}

impl Engine {
    fn request_poll_responses(&self, id: &str, spec: &PollSpec) {
        if !self.asked_notes.lock().unwrap().insert(format!("poll:{id}")) {
            return;
        }
        let f = serde_json::json!({"kinds": [KIND_POLL_RESPONSE], "#e": [id], "limit": POLL_RESPONSES_MAX}).to_string();
        self.pool.request_once("poll", std::slice::from_ref(&f));
        let ours = self.pool.urls();
        let extra: Vec<String> = spec.relays.iter().filter(|r| !ours.contains(r)).cloned().collect();
        if extra.is_empty() {
            return;
        }
        let store = self.store.clone();
        let dirty = self.dirty.clone();
        self.rt.spawn(async move {
            for url in extra {
                let _ = fetch_once(&url, &f, &store).await;
                dirty.store(true, std::sync::atomic::Ordering::Release);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const POLL: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn note(kind: u32, pubkey: &str, created_at: u64, tags: &[&[&str]]) -> FeedNote {
        FeedNote {
            id: format!("{pubkey}{created_at}"),
            pubkey: pubkey.into(),
            created_at,
            kind,
            content: String::new(),
            tags: tags.iter().map(|t| t.iter().map(|s| s.to_string()).collect()).collect(),
        }
    }

    fn poll(extra: &[&[&str]]) -> PollSpec {
        let mut tags: Vec<&[&str]> = vec![&["option", "a", "きってん"], &["option", "b", "ドッスン"], &["option", "c", "三つ目"]];
        tags.extend_from_slice(extra);
        parse_poll(&note(KIND_POLL, "author", 1, &tags)).unwrap()
    }

    fn vote(who: &str, at: u64, picks: &[&str]) -> FeedNote {
        let mut tags: Vec<Vec<String>> = vec![vec!["e".into(), POLL.into()]];
        tags.extend(picks.iter().map(|p| vec!["response".to_string(), p.to_string()]));
        FeedNote { id: format!("{who}{at}"), pubkey: who.into(), created_at: at, kind: KIND_POLL_RESPONSE, content: String::new(), tags }
    }

    fn counts(p: &Poll) -> Vec<u32> {
        p.options.iter().map(|o| o.votes).collect()
    }

    #[test]
    fn parse_reads_options_type_end_and_relays() {
        let s = poll(&[
            &["polltype", "multiplechoice"],
            &["endsAt", "1797702637"],
            &["relay", "wss://yabu.me"],
            &["relay", "wss://yabu.me/"],
            &["relay", "https://not-a-relay.example"],
            &["relay", "wss://r1.example"],
            &["relay", "wss://r2.example"],
            &["relay", "wss://r3.example"],
            &["relay", "wss://r4.example"],
        ]);
        assert_eq!(s.options[0], ("a".into(), "きってん".into()));
        assert_eq!(s.options.len(), 3);
        assert!(s.multiple);
        assert_eq!(s.ends_at, Some(1797702637));
        assert_eq!(s.relays, vec!["wss://yabu.me/", "wss://r1.example/", "wss://r2.example/", "wss://r3.example/"]);
    }

    #[test]
    fn parse_skips_broken_tags() {
        let n = note(KIND_POLL, "x", 1, &[&["option"], &["option", "", "empty id"], &["option", "a"], &["option", "b", "B"], &["option", "b", "again"], &["endsAt", "soon"], &["polltype"]]);
        let s = parse_poll(&n).unwrap();
        assert_eq!(s.options, vec![("b".to_string(), "B".to_string())]);
        assert_eq!(s.ends_at, None);
        assert!(!s.multiple);
        assert!(parse_poll(&note(KIND_POLL, "x", 1, &[&["option", "a"]])).is_none());
        assert!(parse_poll(&note(1, "x", 1, &[&["option", "a", "A"]])).is_none());
    }

    #[test]
    fn newest_response_per_person_counts() {
        let s = poll(&[]);
        let rs = [vote("alice", 10, &["a"]), vote("alice", 20, &["b"]), vote("bob", 15, &["b"]), vote("carol", 5, &["c"]), vote("carol", 4, &["a"])];
        let p = tally(POLL, &s, &rs, Some("alice"), 100);
        assert_eq!(counts(&p), vec![0, 2, 1]);
        assert_eq!(p.total, 3);
        assert_eq!(p.mine, vec!["b"]);
        assert!(p.options[1].mine && !p.options[0].mine);
    }

    #[test]
    fn singlechoice_uses_only_the_first_response() {
        let s = poll(&[&["polltype", "singlechoice"]]);
        let p = tally(POLL, &s, &[vote("alice", 1, &["c", "a"]), vote("bob", 1, &["zzz", "a"])], None, 2);
        assert_eq!(counts(&p), vec![0, 0, 1]);
        assert_eq!(p.total, 1, "an unknown first choice is not counted");
        let m = poll(&[&["polltype", "multiplechoice"]]);
        let p = tally(POLL, &m, &[vote("alice", 1, &["c", "a", "a", "zzz"])], Some("alice"), 2);
        assert_eq!(counts(&p), vec![1, 0, 1]);
        assert_eq!(p.total, 1);
        assert_eq!(p.mine, vec!["c", "a"]);
    }

    #[test]
    fn responses_after_the_end_are_not_counted() {
        let s = poll(&[&["endsAt", "100"]]);
        // alice changed her mind too late: her earlier vote stands
        let rs = [vote("alice", 90, &["a"]), vote("alice", 101, &["b"]), vote("bob", 100, &["c"]), vote("carol", 200, &["c"])];
        let p = tally(POLL, &s, &rs, None, 150);
        assert_eq!(counts(&p), vec![1, 0, 1]);
        assert_eq!(p.total, 2);
        assert!(p.ended);
        assert!(!tally(POLL, &s, &rs, None, 100).ended);
    }

    #[test]
    fn responses_to_other_polls_or_kinds_are_ignored() {
        let s = poll(&[]);
        let mut other = vote("alice", 1, &["a"]);
        other.tags[0][1] = "b".repeat(64);
        let mut wrong_kind = vote("bob", 1, &["a"]);
        wrong_kind.kind = 7;
        let p = tally(POLL, &s, &[other, wrong_kind], None, 2);
        assert_eq!(p.total, 0);
        assert!(p.mine.is_empty());
    }

    #[test]
    fn vote_is_stored_and_counted_as_mine() {
        let me = Keys::generate();
        let dir = std::env::temp_dir().join(format!("nosnya-poll-{}", me.public_key()));
        let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
        e.set_fallback_relays(vec!["ws://localhost:1/".into()]);
        e.configure_cluster(false);
        *e.keys.lock().unwrap() = Some(Signer::Local(me.clone()));
        let ev = EventBuilder::new(Kind::Poll, "どれ？")
            .tags([Tag::parse(["option", "x", "X"]).unwrap(), Tag::parse(["option", "y", "Y"]).unwrap(), Tag::parse(["polltype", "singlechoice"]).unwrap()])
            .finalize(&Keys::generate())
            .unwrap();
        e.store.ingest_own_event(&ev.as_json()).unwrap();
        let id = ev.id.to_hex();
        assert_eq!(e.poll(id.clone()).unwrap().total, 0);
        assert!(e.vote_poll(id.clone(), vec!["x".into(), "y".into()]).is_err(), "singlechoice takes one");
        assert!(e.vote_poll(id.clone(), vec!["nope".into()]).is_err());
        e.vote_poll(id.clone(), vec!["y".into()]).unwrap();
        let p = e.poll(id).unwrap();
        assert_eq!(p.mine, vec!["y"]);
        assert_eq!(counts(&p), vec![0, 1]);
    }
}
