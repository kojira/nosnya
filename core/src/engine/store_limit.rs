//! Watches how full the event store is and has old events deleted (`crate::prune`).
use super::*;
use std::collections::HashSet;
use std::sync::atomic::Ordering;

/// Accounts used on this device: their events are never deleted.
const ACCOUNTS_FILE: &str = "accounts.json";
const CHECK: Duration = Duration::from_secs(10);
/// Checks without any account before events are deleted all the same: nobody
/// logged in, or the login could not be read yet.
const WAIT_FOR_LOGIN: u32 = 6;

fn accounts_path(data_dir: &str) -> std::path::PathBuf {
    std::path::Path::new(data_dir).join(ACCOUNTS_FILE)
}

fn load_accounts(data_dir: &str) -> Vec<String> {
    std::fs::read(accounts_path(data_dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

#[uniffi::export]
impl Engine {
    /// The saved login could not be read (the device is still locked): whose
    /// events are ours is unknown, so none are deleted until somebody logs in.
    pub fn login_unreadable(&self) {
        self.login_unreadable.store(true, Ordering::Release);
    }
}

impl Engine {
    pub(super) fn remember_account(&self, pubkey: &str) {
        let mut all = load_accounts(&self.data_dir);
        if all.iter().any(|p| p == pubkey) {
            return;
        }
        all.push(pubkey.to_string());
        let path = accounts_path(&self.data_dir);
        let tmp = path.with_extension("tmp");
        if serde_json::to_vec(&all).is_ok_and(|b| std::fs::write(&tmp, b).is_ok()) {
            let _ = std::fs::rename(&tmp, path);
        }
    }

    fn own_accounts(&self) -> HashSet<[u8; 32]> {
        let known = load_accounts(&self.data_dir).into_iter().chain(self.my_pubkey()).chain(self.follow_undo_owner());
        known.filter_map(|p| hex::decode(p).ok()?.try_into().ok()).collect()
    }

    /// Checks at once, then regularly.
    pub(super) fn watch_store_limit(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        self.rt.spawn(async move {
            let mut tick = tokio::time::interval(CHECK);
            let mut failures = 0;
            let mut without_account = 0;
            let running = Arc::new(std::sync::atomic::AtomicBool::new(false));
            loop {
                tick.tick().await;
                let Some(e) = weak.upgrade() else { return };
                let failed = e.store.write_failures();
                if failed != failures {
                    failures = failed;
                    // what relays sent was not stored: ask again when going back
                    e.forget_answers();
                }
                if running.load(Ordering::Acquire) || !crate::prune::is_due(&e.store) {
                    continue;
                }
                if e.login_unreadable.load(Ordering::Acquire) && e.my_pubkey().is_none() {
                    continue;
                }
                if e.own_accounts().is_empty() && without_account < WAIT_FOR_LOGIN {
                    without_account += 1;
                    continue;
                }
                running.store(true, Ordering::Release);
                let (store, weak, running) = (e.store.clone(), weak.clone(), running.clone());
                std::thread::spawn(move || {
                    let now = Timestamp::now().as_secs();
                    let deleted = crate::prune::run(&store, now, || weak.upgrade().map(|e| e.own_accounts()));
                    if let Some(e) = weak.upgrade().filter(|_| deleted > 0) {
                        // the deleted stretches can be read from relays again
                        e.forget_answers();
                        e.dirty.store(true, Ordering::Release);
                    }
                    running.store(false, Ordering::Release);
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The way the app does it: updating and opening is enough.
    #[test]
    fn a_full_store_recovers_by_itself() {
        const LIMIT: usize = 8 << 20;
        let dir = std::env::temp_dir().join(format!("nosnya-store-limit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let data = dir.to_str().unwrap().to_string();
        let (me, them) = (Keys::generate(), Keys::generate());
        let note = |k: &Keys, text: String, at: u64| EventBuilder::new(Kind::TextNote, text).custom_created_at(Timestamp::from(at)).finalize(k).unwrap();
        let old = Timestamp::now().as_secs() - 90 * 86_400;
        let mine = note(&me, "mine".into(), old - 1000);
        {
            let s = Store::open(&format!("{data}/ndb"), LIMIT).unwrap();
            s.ingest_own_event(&mine.as_json()).unwrap();
            let mut i = 0;
            while s.write_failures() == 0 {
                for _ in 0..200 {
                    i += 1;
                    let e = note(&them, format!("{i} {}", "filler ".repeat(80)), old + i);
                    s.ingest_from(&format!("[\"EVENT\",\"x\",{}]", e.as_json()), "wss://relay.example/").unwrap();
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let e = Engine::open(data.clone(), LIMIT).unwrap();
        assert!(crate::prune::is_due(&e.store));
        e.history.lock().unwrap().entry("home".into()).or_default();
        e.login_unreadable();
        e.watch_store_limit();
        std::thread::sleep(Duration::from_secs(1));
        assert!(crate::prune::is_due(&e.store), "nothing is deleted before we know who we are");
        *e.keys.lock().unwrap() = Some(Signer::Local(me));
        for _ in 0..600 {
            if !crate::prune::is_due(&e.store) && e.history.lock().unwrap().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(!crate::prune::is_due(&e.store));
        assert!(e.history.lock().unwrap().is_empty(), "deleted stretches are asked for again");
        let new = note(&them, "fresh news".into(), old + 80 * 86_400);
        e.store.ingest_own_event(&new.as_json()).unwrap();
        assert!(e.store.has_note(&new.id.to_hex()));
        assert!(e.store.has_note(&mine.id.to_hex()));
        drop(e);
        let _ = std::fs::remove_dir_all(dir);
    }
}
