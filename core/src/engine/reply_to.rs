//! Whom a reply notifies: the people offered for a post, and the `p` tags of the
//! ones chosen. People mentioned in the text are notified whatever is chosen here.
use super::*;
use crate::store::FeedNote;

const NOT_HERE: &str = "返信先の投稿をまだ読み込めていません。宛先が分からないため送っていません";
/// people whose missing profiles are asked for
const MAX_PROFILES: usize = 100;

#[derive(uniffi::Record, Clone, PartialEq, Debug)]
pub struct ReplyRecipient {
    pub pubkey: String,
    pub name: String,
    pub picture: Option<String>,
    /// notified unless the user says otherwise
    pub initial: bool,
    /// wrote the post that is answered
    pub author: bool,
    pub muted: bool,
}

/// The author of `n` and everyone it notified, each once.
pub(super) fn people(n: &FeedNote) -> Vec<String> {
    let mut ps = vec![n.pubkey.clone()];
    for t in n.tags.iter().filter(|t| t.first().map(String::as_str) == Some("p")) {
        if let Some(p) = t.get(1).filter(|p| p.len() == 64 && !ps.contains(p)) {
            ps.push(p.clone());
        }
    }
    ps
}

impl Engine {
    /// `people` without us and without what is no public key.
    fn candidates(&self, n: &FeedNote) -> Vec<String> {
        let me = self.my_pubkey();
        let mut out: Vec<String> = vec![];
        for p in people(n) {
            let p = p.to_lowercase();
            if p.bytes().all(|b| b.is_ascii_hexdigit()) && Some(&p) != me.as_ref() && !out.contains(&p) {
                out.push(p);
            }
        }
        out
    }

    /// `p` tags for the `chosen` among the candidates of `parent`. Without the post
    /// nobody can tell who they are: an error, not a reply that reaches someone else.
    pub(super) fn chosen_tags(&self, parent: Option<&FeedNote>, chosen: &[String]) -> Result<Vec<Tag>, NosnyaError> {
        let parent = parent.ok_or_else(|| NosnyaError::Msg(NOT_HERE.into()))?;
        let mut tags = vec![];
        for p in self.candidates(parent).iter().filter(|p| chosen.contains(p)) {
            tags.push(Tag::parse(["p", p.as_str()])?);
        }
        Ok(tags)
    }
}

#[uniffi::export]
impl Engine {
    /// The people a reply to this post can notify, in the order of their tags.
    /// None: the post is not stored (yet).
    pub fn reply_recipients(&self, event_id: String) -> Option<Vec<ReplyRecipient>> {
        let n = self.store.feed(&serde_json::json!({"ids": [event_id]}), 1, None).ok()?.into_iter().next()?;
        // answered in its channel, where only the author is notified
        let in_channel = self.channel_of(event_id).is_some();
        let people = self.candidates(&n);
        self.fetch_profiles_up_to(people.iter().map(String::as_str), MAX_PROFILES);
        let mutes = self.mutes();
        Some(
            people
                .into_iter()
                .map(|p| {
                    let author = p == n.pubkey;
                    ReplyRecipient { name: self.name_of(&p), picture: self.picture_of(&p), initial: author || !in_channel, author, muted: mutes.pubkeys.contains(&p), pubkey: p }
                })
                .collect(),
        )
    }

    /// The people a post with this text notifies because it mentions them.
    pub fn mentioned_in(&self, content: String) -> Vec<String> {
        mentioned_people(&content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Talk {
        e: Arc<Engine>,
        me: String,
        author: String,
        others: Vec<String>,
        root: String,
        /// kind 1 in the thread of `root`, by `author`, notifying `others`, us and what is no key
        note: String,
        /// kind 42 in the channel `root`, the same way
        message: String,
    }

    fn hex(k: &Keys) -> String {
        k.public_key().to_hex()
    }

    fn talk() -> Talk {
        let (me, author, a, b) = (Keys::generate(), Keys::generate(), Keys::generate(), Keys::generate());
        let dir = std::env::temp_dir().join(format!("nosnya-reply-to-{}", hex(&me)));
        let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
        e.set_fallback_relays(vec!["ws://localhost:1/".into()]);
        e.configure_cluster(false);
        *e.keys.lock().unwrap() = Some(Signer::Local(me.clone()));
        let root = "ab".repeat(32);
        let store = |kind: Kind, second: &str| {
            let tags = [
                vec!["e", &root, "", "root"],
                vec!["e", second, "", "reply"],
                vec!["p", &hex(&a)],
                vec!["p", &hex(&me)],
                vec!["p", &hex(&b), "wss://relay.example"],
                vec!["p", &hex(&a)],
                vec!["p", "short"],
                vec!["p", &"z".repeat(64)],
                vec!["p", &hex(&author)],
            ]
            .map(|t| Tag::parse(t).unwrap());
            let ev = EventBuilder::new(kind, "what we answer").tags(tags).finalize(&author).unwrap();
            e.store.ingest_own_event(&ev.as_json()).unwrap();
            ev.id.to_hex()
        };
        let note = store(Kind::TextNote, &"cd".repeat(32));
        let message = store(Kind::ChannelMessage, &"cd".repeat(32));
        Talk { me: hex(&me), author: hex(&author), others: vec![hex(&a), hex(&b)], root, note, message, e }
    }

    impl Talk {
        fn sent(&self, text: &str) -> Vec<Vec<String>> {
            let mine = self.e.store.feed(&serde_json::json!({"kinds": [1, 42], "authors": [self.me]}), 100, None).unwrap();
            mine.into_iter().find(|n| n.content == text).unwrap().tags
        }

        fn reply(&self, to: &str, text: &str, recipients: Option<Vec<String>>) -> Vec<Vec<String>> {
            self.e.reply_to_event(to.into(), text.into(), None, false, recipients).unwrap();
            self.sent(text)
        }
    }

    fn named(tags: &[Vec<String>], name: &str) -> Vec<Vec<String>> {
        tags.iter().filter(|t| t[0] == name).cloned().collect()
    }

    fn ps(tags: &[Vec<String>]) -> Vec<String> {
        named(tags, "p").into_iter().map(|t| t[1].clone()).collect()
    }

    #[test]
    fn candidates_are_the_author_and_the_people_of_the_post() {
        let t = talk();
        t.e.set_muted_local(t.others[1].clone(), true).unwrap();
        let of = |id: &str| t.e.reply_recipients(id.into()).unwrap();
        let seen = |id: &str| of(id).into_iter().map(|r| (r.pubkey, r.initial, r.author, r.muted)).collect::<Vec<_>>();
        let (author, a, b) = (t.author.clone(), t.others[0].clone(), t.others[1].clone());
        assert_eq!(seen(&t.note), [(author.clone(), true, true, false), (a.clone(), true, false, false), (b.clone(), true, false, true)]);
        // in a channel the others are offered, but off
        assert_eq!(seen(&t.message), [(author, true, true, false), (a, false, false, false), (b, false, false, true)]);
        assert!(of(&t.note)[0].name.starts_with("npub1"), "{}", of(&t.note)[0].name);
        assert_eq!(t.e.reply_recipients("ef".repeat(32)), None);
    }

    #[test]
    fn without_recipients_the_tags_are_the_usual_ones() {
        let t = talk();
        let usual = t.reply(&t.note, "usual", None);
        // (what is no key has always been passed on)
        assert_eq!(ps(&usual), [t.author.clone(), t.others[0].clone(), t.others[1].clone(), "z".repeat(64)]);
        assert_eq!(ps(&t.reply(&t.message, "usual chat", None)), std::slice::from_ref(&t.author));
        // what is on at first is the same
        for (id, text) in [(&t.note, "same"), (&t.message, "same chat")] {
            let on: Vec<String> = t.e.reply_recipients(id.clone()).unwrap().into_iter().filter(|r| r.initial).map(|r| r.pubkey).collect();
            let want: Vec<String> = ps(&t.reply(id, text, None)).into_iter().filter(|p| !p.starts_with('z')).collect();
            assert_eq!(ps(&t.reply(id, &format!("{text} chosen"), Some(on))), want);
        }
    }

    #[test]
    fn only_the_chosen_are_notified_and_nothing_else_changes() {
        let t = talk();
        for id in [&t.note, &t.message] {
            let usual = t.reply(id, &format!("#tag usual {id}"), None);
            let rest = |tags: &[Vec<String>]| tags.iter().filter(|x| x[0] != "p").cloned().collect::<Vec<_>>();
            assert_eq!(named(&usual, "e").iter().map(|x| (x[1].as_str(), x[3].as_str())).collect::<Vec<_>>(), [(t.root.as_str(), "root"), (id.as_str(), "reply")]);
            let stranger = hex(&Keys::generate());
            let cases = [
                (vec![t.others[1].clone(), t.author.clone()], vec![t.author.clone(), t.others[1].clone()]),
                (vec![t.others[0].clone()], vec![t.others[0].clone()]),
                (vec![], vec![]),
                // not offered, or us
                (vec![stranger, t.me.clone(), "z".repeat(64), t.others[0].clone(), t.others[0].clone()], vec![t.others[0].clone()]),
            ];
            for (i, (chosen, want)) in cases.into_iter().enumerate() {
                let tags = t.reply(id, &format!("#tag {i} {id}"), Some(chosen));
                assert_eq!(ps(&tags), want, "{i}");
                assert_eq!(rest(&tags), rest(&usual), "{i}");
            }
        }
    }

    #[test]
    fn people_mentioned_in_the_text_are_notified_once_whatever_is_chosen() {
        let t = talk();
        let stranger = Keys::generate();
        let npub = |p: &str| PublicKey::from_hex(p).unwrap().to_bech32().unwrap();
        let text = format!("nostr:{} nostr:{} nostr:{}", npub(&t.others[0]), npub(&hex(&stranger)), npub(&t.others[0]));
        assert_eq!(t.e.mentioned_in(text.clone()), [t.others[0].clone(), hex(&stranger)]);
        for id in [&t.note, &t.message] {
            let nobody = format!("{text} {id}");
            assert_eq!(ps(&t.reply(id, &nobody, Some(vec![]))), [t.others[0].clone(), hex(&stranger)]);
            let chosen = format!("{text} chosen {id}");
            assert_eq!(ps(&t.reply(id, &chosen, Some(vec![t.author.clone(), t.others[0].clone()]))), [t.author.clone(), t.others[0].clone(), hex(&stranger)]);
        }
    }

    #[test]
    fn a_choice_for_a_post_that_is_not_here_is_not_sent() {
        let t = talk();
        let gone = "ef".repeat(32);
        assert!(t.e.post_note("lost".into(), Some(gone.clone()), None, false, Some(vec![])).is_err());
        assert!(t.e.post_message(t.root.clone(), "lost".into(), Some(gone), None, false, Some(vec![])).is_err());
        assert!(t.e.store.feed(&serde_json::json!({"kinds": [1, 42], "authors": [t.me]}), 10, None).unwrap().is_empty());
        // a new post answers nobody
        t.e.post_note("new".into(), None, None, false, Some(vec![t.author.clone()])).unwrap();
        assert!(ps(&t.sent("new")).is_empty());
    }
}
