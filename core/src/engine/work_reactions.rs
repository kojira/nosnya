//! Reactions to replaceable works (songs, drawings). A reaction names the version
//! (`e`) and the work's address (`a`, NIP-25); a work's count joins both, so
//! reactions from clients that send only `a` are counted too, each person once.
use super::*;
use crate::store::FeedNote;

/// `kind:pubkey:d` of an addressable event (kinds 30000...39999), else None.
pub(crate) fn work_address(n: &FeedNote) -> Option<String> {
    if !(30000..40000).contains(&n.kind) {
        return None;
    }
    let d = n.tags.iter().find(|t| t.first().map(String::as_str) == Some("d"))?.get(1)?;
    Some(format!("{}:{}:{d}", n.kind, n.pubkey))
}

#[uniffi::export]
impl Engine {
    /// Reaction chips of works by version id: reactions naming the version (`#e`)
    /// plus reactions naming the work's address (`#a`), one person once per chip.
    /// Asks the relays once per work.
    pub fn work_reactions(&self, ids: Vec<String>) -> HashMap<String, Vec<ReactionCount>> {
        let mut by_address: HashMap<String, String> = HashMap::new();
        for chunk in ids.chunks(200) {
            for n in self.store.feed(&serde_json::json!({"ids": chunk}), chunk.len() as u32, None).unwrap_or_default() {
                if let Some(a) = work_address(&n) {
                    by_address.insert(a, n.id);
                }
            }
        }
        let addresses: Vec<String> = by_address.keys().cloned().collect();
        self.request_work_reactions(&ids, &addresses);
        let by_e = ids.chunks(200).flat_map(|c| self.store.reactions(c, 5000));
        let by_a = addresses.chunks(200).flat_map(|c| self.store.reactions_tagged("a", c, 5000)).filter_map(|(a, who, content, url)| Some((by_address.get(&a)?.clone(), who, content, url)));
        self.tally_reactions(by_e.chain(by_a))
    }

    /// Changes when reactions or deletions arrive (for lists of works).
    pub fn reactions_version(&self) -> u64 {
        let r = self.rx_gen.load(std::sync::atomic::Ordering::Acquire);
        let d = self.del_gen.load(std::sync::atomic::Ordering::Acquire);
        let m = self.mute_gen.load(std::sync::atomic::Ordering::Acquire);
        r.wrapping_mul(1_000_003).wrapping_add(d.wrapping_mul(7919)).wrapping_add(m)
    }
}

impl Engine {
    fn request_work_reactions(&self, ids: &[String], addresses: &[String]) {
        let (want_e, want_a): (Vec<String>, Vec<String>) = {
            let mut asked = self.asked_notes.lock().unwrap();
            (
                ids.iter().filter(|i| asked.insert(format!("rx:{i}"))).cloned().collect(),
                addresses.iter().filter(|a| asked.insert(format!("rxa:{a}"))).cloned().collect(),
            )
        };
        for chunk in want_e.chunks(150) {
            self.pool.request_once("rx", &[serde_json::json!({"kinds": [7], "#e": chunk}).to_string()]);
        }
        for chunk in want_a.chunks(150) {
            self.pool.request_once("rx", &[serde_json::json!({"kinds": [7], "#a": chunk}).to_string()]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_reactions_join_e_and_a_tags_and_unreact_takes_back_both() {
        let me = Keys::generate();
        let other = Keys::generate();
        let dir = std::env::temp_dir().join(format!("nosnya-work-rx-{}", me.public_key()));
        let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
        e.set_fallback_relays(vec!["ws://localhost:1/".into()]);
        e.configure_cluster(false);
        *e.keys.lock().unwrap() = Some(Signer::Local(me.clone()));
        let store = |b: EventBuilder, author: &Keys| {
            let ev = b.finalize(author).unwrap();
            e.store.ingest_own_event(&ev.as_json()).unwrap();
            ev
        };
        let song = store(EventBuilder::new(Kind::Custom(30078), "{}").tag(Tag::parse(["d", "sfx-song/x"]).unwrap()), &other);
        let id = song.id.to_hex();
        let address = format!("30078:{}:sfx-song/x", other.public_key().to_hex());
        let note = store(EventBuilder::new(Kind::TextNote, "note"), &other);

        // my reaction names the version, the address, the author and the kind
        e.react_with(id.clone(), other.public_key().to_hex(), "+".into(), None).unwrap();
        let mine = e.store.feed(&serde_json::json!({"kinds": [7], "authors": [me.public_key().to_hex()]}), 5, None).unwrap();
        let tag = |name: &str| mine[0].tags.iter().find(|t| t[0] == name).map(|t| t[1].clone());
        assert_eq!(tag("e"), Some(id.clone()));
        assert_eq!(tag("a"), Some(address.clone()));
        assert_eq!(tag("p"), Some(other.public_key().to_hex()));
        assert_eq!(tag("k").as_deref(), Some("30078"));
        // a kind 1 note gets no a tag
        e.react_with(note.id.to_hex(), other.public_key().to_hex(), "+".into(), None).unwrap();
        let on_note = e.store.feed(&serde_json::json!({"kinds": [7], "#e": [note.id.to_hex()]}), 5, None).unwrap();
        assert!(!on_note[0].tags.iter().any(|t| t[0] == "a"));

        // another client reacts with a only; a third with e and a, twice (counted once)
        let a_only = Keys::generate();
        store(EventBuilder::new(Kind::Reaction, "+").tag(Tag::parse(["a", &address]).unwrap()), &a_only);
        let both = Keys::generate();
        for _ in 0..2 {
            store(EventBuilder::new(Kind::Reaction, "🎵").tag(Tag::parse(["e", &id]).unwrap()).tag(Tag::parse(["a", &address]).unwrap()), &both);
        }
        let chips = e.work_reactions(vec![id.clone()]).remove(&id).unwrap();
        let count = |c: &str| chips.iter().find(|r| r.content == c).map(|r| (r.count, r.mine));
        assert_eq!(count("+"), Some((2, true)));
        assert_eq!(count("🎵"), Some((1, false)));

        // taking it back removes mine, including a reaction that named only the address
        store(EventBuilder::new(Kind::Reaction, "+").tag(Tag::parse(["a", &address]).unwrap()), &me);
        assert_eq!(e.unreact(id.clone(), "+".into(), None).unwrap(), 2);
        let chips = e.work_reactions(vec![id.clone()]).remove(&id).unwrap();
        assert_eq!(chips.iter().find(|r| r.content == "+").map(|r| (r.count, r.mine)), Some((1, false)));
    }
}
