//! Watches how full the event store is and has events deleted that were not on
//! screen for the longest time (`crate::prune`, `crate::shown`).
use super::*;
use std::collections::HashSet;
use std::sync::atomic::Ordering;

/// Accounts used on this device: their events are never deleted.
const ACCOUNTS_FILE: &str = "accounts.json";
const CHECK: Duration = Duration::from_secs(10);
/// How long events are deleted at a time, once per check: short enough not to be
/// noticed. Longer while there is hardly any room for new ones.
const TURN: Duration = Duration::from_millis(1500);
const CROWDED_TURN: Duration = Duration::from_secs(8);
/// Checks without any account before events are deleted all the same: nobody
/// logged in, or the login could not be read yet.
const WAIT_FOR_LOGIN: u32 = 6;
/// Checks between two writes of the record of shown posts: about a minute.
const SAVE_EVERY: u32 = 6;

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

    /// These events are on screen now (not: loaded, or prepared for scrolling).
    /// What a row shows of other events, such as a quote, need not be named. Say
    /// it again every minute for what stays on screen. Never sent anywhere.
    pub fn posts_shown(&self, ids: Vec<String>) {
        self.shown.posts(ids);
    }

    /// The app goes to the background: write down what was shown.
    pub fn save_shown_posts(&self) {
        let (store, shown, answered) = (self.store.clone(), self.shown.clone(), self.answered.clone());
        self.rt.spawn_blocking(move || {
            shown.settle(&store);
            shown.save();
            answered.save(&store);
        });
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
            let mut deleting = false;
            let mut pruner = crate::prune::Pruner::default();
            let mut checks = 0;
            loop {
                tick.tick().await;
                let Some((store, shown)) = weak.upgrade().map(|e| (e.store.clone(), e.shown.clone())) else { return };
                checks += 1;
                let save = checks % SAVE_EVERY == 0;
                let _ = tokio::task::spawn_blocking(move || {
                    shown.settle(&store);
                    if save {
                        shown.save();
                    }
                })
                .await;
                let Some(e) = weak.upgrade() else { return };
                let failed = e.store.write_failures();
                if failed != failures {
                    failures = failed;
                    // what relays sent was not stored: ask again when going back
                    e.forget_answers();
                    let answered = e.answered.clone();
                    let _ = tokio::task::spawn_blocking(move || answered.forget()).await;
                }
                // what was read since the last check
                e.store.release_pages();
                deleting = if deleting { !crate::prune::is_done(&e.store) } else { crate::prune::is_due(&e.store) };
                if !deleting {
                    continue;
                }
                if e.login_unreadable.load(Ordering::Acquire) && e.my_pubkey().is_none() {
                    continue;
                }
                if e.own_accounts().is_empty() && without_account < WAIT_FOR_LOGIN {
                    without_account += 1;
                    continue;
                }
                let (store, shown, answered, own) = (e.store.clone(), e.shown.clone(), e.answered.clone(), weak.clone());
                drop(e);
                let turn = tokio::task::spawn_blocking(move || {
                    if let Some(e) = own.upgrade() {
                        e.keep_bookmarks(&e.own_accounts());
                    }
                    let end = std::time::Instant::now() + if crate::prune::is_crowded(&store) { CROWDED_TURN } else { TURN };
                    // first: ended halfway, nothing may say that the deleted posts are there
                    let ready = answered.start_deleting();
                    let deleted = if ready { pruner.run(&store, &shown, || own.upgrade().map(|e| e.own_accounts()), Some(end)) } else { 0 };
                    answered.deleted();
                    (pruner, deleted, crate::prune::is_done(&store))
                });
                let Ok((back, deleted, done)) = turn.await else { return };
                pruner = back;
                let Some(e) = weak.upgrade().filter(|_| deleted > 0) else { continue };
                // the deleted stretches can be read from relays again; open lists
                // are told once, at the end
                if done {
                    e.forget_answers();
                } else {
                    e.forget_history();
                }
                e.dirty.store(true, Ordering::Release);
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
        let now = Timestamp::now().as_secs();
        e.pool.set_relays(&["ws://127.0.0.1:1/".into()]);
        let (key, relays) = (e.history_key("global"), e.pool.urls());
        e.answered.add(e.answered.generation(), &key, &relays[0], (0, now), now);
        e.answered.save(&e.store);
        assert!(dir.join(super::history::answered::FILE).exists() && e.history_covered("global".into(), old) == 0);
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
        assert!(!dir.join(super::history::answered::FILE).exists() && e.history_covered("global".into(), old) == old, "also after the next start");
        let new = note(&them, "fresh news".into(), old + 80 * 86_400);
        e.store.ingest_own_event(&new.as_json()).unwrap();
        assert!(e.store.has_note(&new.id.to_hex()));
        assert!(e.store.has_note(&mine.id.to_hex()));
        drop(e);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What the screens report is there after the next start, and gone with the database.
    #[test]
    fn shown_posts_are_remembered_until_the_database_is_emptied() {
        let dir = std::env::temp_dir().join(format!("nosnya-shown-engine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let data = dir.to_str().unwrap().to_string();
        let post = EventBuilder::new(Kind::TextNote, "hello").finalize(&Keys::generate()).unwrap();
        let file = dir.join(crate::shown::FILE);
        {
            let e = Engine::open(data.clone(), 8 << 20).unwrap();
            e.store.ingest_own_event(&post.as_json()).unwrap();
            assert!(e.store.has_note(&post.id.to_hex()));
            // reading is not showing
            e.quoted_note(post.id.to_hex(), vec![]);
            e.shown.settle(&e.store);
            assert!(e.shown.is_empty());
            e.posts_shown(vec![post.id.to_hex()]);
            e.save_shown_posts();
            assert!((0..500).any(|_| file.exists() || { std::thread::sleep(Duration::from_millis(10)); false }));
        }
        {
            let e = Engine::open(data.clone(), 8 << 20).unwrap();
            assert!(e.shown.used(e.store.note_key(&post.id.to_hex()).unwrap()).is_some());
            e.reset_database_on_restart().unwrap();
        }
        let e = Engine::open(data, 8 << 20).unwrap();
        assert!(e.shown.is_empty() && !file.exists());
        drop(e);
        let _ = std::fs::remove_dir_all(dir);
    }
}
