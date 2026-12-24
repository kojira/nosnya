//! NIP-05 checks of the profiles that are opened, and of the address typed in
//! the profile editor. Lists only show results already on the device.
use super::*;
use crate::nip05::Nip05State;

impl Engine {
    pub(super) fn nip05_state(&self, pubkey: &str, addr: &str) -> Nip05State {
        self.nip05.state(pubkey, addr)
    }

    fn check_nip05(&self, pubkey: &str, addr: &str) {
        let mine = self.my_pubkey().as_deref() == Some(pubkey);
        let dirty = self.dirty.clone();
        self.nip05.check(self.rt.handle(), pubkey, addr, mine, move || dirty.store(true, std::sync::atomic::Ordering::Release));
    }

    /// The profile screen of `pubkey` opened: its address is checked once it is known.
    pub(super) fn nip05_profile_opened(&self, pubkey: &str) {
        if let Ok(p) = PublicKey::parse(pubkey) {
            let mut open = self.nip05_open.lock().unwrap();
            let screen = open.entry(p.to_hex()).or_default();
            *screen = (screen.0 + 1, String::new());
        }
    }

    pub(super) fn nip05_profile_closed(&self, pubkey: &str) {
        if let Ok(p) = PublicKey::parse(pubkey) {
            // the same person can be open twice, and the new screen opens before the old one closes
            let mut open = self.nip05_open.lock().unwrap();
            let key = p.to_hex();
            if let Some(screen) = open.get_mut(&key) {
                screen.0 -= 1;
                if screen.0 == 0 {
                    open.remove(&key);
                }
            }
        }
    }

    /// `profile` was read: when its screen is open, check its address once per
    /// opening, and again when the address changes.
    pub(super) fn nip05_profile_read(&self, p: &Profile) {
        {
            let mut open = self.nip05_open.lock().unwrap();
            let Some((_, asked)) = open.get_mut(&p.pubkey) else { return };
            if *asked == p.nip05 {
                return;
            }
            asked.clone_from(&p.nip05);
        }
        self.check_nip05(&p.pubkey, &p.nip05);
    }
}

#[uniffi::export]
impl Engine {
    /// The profile editor: what is known about `address` for our key. Never asks the network.
    pub fn my_nip05_state(&self, address: String) -> Nip05State {
        self.my_pubkey().map_or(Nip05State::Unchecked, |me| self.nip05_state(&me, &address))
    }

    /// The profile editor: check `address` for our key in the background. Call it when
    /// typing has stopped; the observer fires when `my_nip05_state` has the result.
    pub fn check_my_nip05(&self, address: String) {
        if let Some(me) = self.my_pubkey() {
            self.check_nip05(&me, &address);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_open_profile_is_checked_and_again_when_its_address_changes() {
        let who = Keys::generate();
        let pk = who.public_key().to_hex();
        let dir = std::env::temp_dir().join(format!("nosnya-nip05-{pk}"));
        let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
        let publish = |addr: &str, at: u64| {
            let ev = EventBuilder::new(Kind::Metadata, serde_json::json!({"name": "n", "nip05": addr}).to_string()).custom_created_at(Timestamp::from(at)).finalize(&who).unwrap();
            e.store.ingest_own_event(&ev.as_json()).unwrap();
            profile_refresh::tests::until("profile", || e.store.profile(&pk).is_some_and(|p| p.nip05 == addr));
        };
        // addresses refused before any network use, so the test stays offline
        let asked = || e.nip05_open.lock().unwrap().get(&pk).map(|o| o.1.clone());
        publish("a@one.invalid:1", 100);
        // read by a list or a settings screen
        e.profile(pk.clone());
        assert_eq!(asked(), None);
        // opened before the profile is known, by npub too
        e.nip05_profile_opened(&who.public_key().to_bech32().unwrap());
        assert_eq!(asked().as_deref(), Some(""));
        assert_eq!(e.profile(pk.clone()).nip05_state, Nip05State::Unchecked);
        assert_eq!(asked().as_deref(), Some("a@one.invalid:1"));
        publish("a@two.invalid:1", 200);
        e.profile(pk.clone());
        assert_eq!(asked().as_deref(), Some("a@two.invalid:1"));
        // the same person opened again on top, then both closed
        e.nip05_profile_opened(&pk);
        e.close_profile(pk.clone());
        assert_eq!(asked().as_deref(), Some(""));
        e.close_profile(pk.clone());
        e.close_profile(pk.clone());
        assert_eq!(asked(), None);
        // without an account there is nothing to compare with
        assert_eq!(e.my_nip05_state("a@one.invalid".into()), Nip05State::Unchecked);
        let _ = std::fs::remove_dir_all(dir);
    }
}
