//! Cache settings: how much the link-card cache and the post / profile
//! database (nostrdb) take, and clearing them one at a time.
//!
//! The database is open while the app runs, so clearing it only leaves a
//! marker; the next start deletes the nostrdb files before opening them and
//! everything is read again from relays. Nothing else in the data directory
//! (local mutes, follow undo, drafts, scores) is touched; keys and settings are
//! not stored here at all.

use std::path::Path;

use super::Engine;

/// Marker file: delete nostrdb on the next start.
const RESET_MARKER: &str = "ndb-reset";
/// nostrdb (LMDB) files inside `{data_dir}/ndb`.
const DATABASE_FILES: [&str; 2] = ["data.mdb", "lock.mdb"];

/// Called before nostrdb is opened: when a reset was asked for, delete the
/// database files (only those), the record of shown posts, which is about them,
/// what relays have answered for, the records behind the own statistics, and the marker.
pub(super) fn apply_database_reset(data_dir: &Path) {
    let marker = data_dir.join(RESET_MARKER);
    if !marker.exists() {
        return;
    }
    let ndb = data_dir.join("ndb");
    for f in DATABASE_FILES {
        let _ = std::fs::remove_file(ndb.join(f));
    }
    crate::shown::delete_file(data_dir);
    super::history::answered::delete_file(data_dir);
    super::stats::delete_files(data_dir);
    let _ = std::fs::remove_file(marker);
}

#[uniffi::export]
impl Engine {
    /// Bytes used by link cards saved on this device.
    pub fn link_card_cache_bytes(&self) -> u64 {
        self.ogp.disk_bytes()
    }

    /// Delete every saved link card (they are fetched again when shown).
    pub fn clear_link_card_cache(&self) -> u64 {
        self.ogp.clear_disk()
    }

    /// Bytes in use in the post / profile database (nostrdb), whose file does not
    /// shrink when old posts are deleted, and by the own statistics.
    pub fn database_bytes(&self) -> u64 {
        self.store.used_bytes() as u64 + super::stats::file_bytes(Path::new(&self.data_dir))
    }

    /// Ask for the database to be emptied at the next start (the app has it
    /// open now). Keys, settings, drafts and device-only mutes are kept.
    pub fn reset_database_on_restart(&self) -> Result<(), super::NosnyaError> {
        std::fs::write(Path::new(&self.data_dir).join(RESET_MARKER), b"")?;
        Ok(())
    }

    /// Withdraw a database reset asked for with `reset_database_on_restart`.
    pub fn cancel_database_reset(&self) {
        let _ = std::fs::remove_file(Path::new(&self.data_dir).join(RESET_MARKER));
    }

    /// Whether the database will be emptied at the next start.
    pub fn database_reset_pending(&self) -> bool {
        Path::new(&self.data_dir).join(RESET_MARKER).exists()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk_cache::tests::{put, temp_dir};

    #[test]
    fn database_reset_deletes_only_nostrdb_files() {
        let d = temp_dir("db-reset");
        let ndb = d.join("ndb");
        std::fs::create_dir_all(&ndb).unwrap();
        put(&ndb, "data.mdb", 100, 0);
        put(&ndb, "lock.mdb", 10, 0);
        put(&d, "local-mutes.json", 5, 0);
        put(&d, "follow-undo.json", 5, 0);
        put(&d, crate::shown::FILE, 24, 0);
        put(&d, crate::engine::history::answered::FILE, 24, 0);
        std::fs::create_dir_all(d.join("ogp")).unwrap();
        put(&d.join("ogp"), "card.json", 7, 0);
        std::fs::create_dir_all(d.join("stats")).unwrap();
        put(&d.join("stats"), "someone", 9, 0);
        // no marker: nothing happens
        apply_database_reset(&d);
        assert!(ndb.join("data.mdb").exists() && d.join(crate::shown::FILE).exists());
        std::fs::write(d.join(RESET_MARKER), b"").unwrap();
        apply_database_reset(&d);
        assert!(!ndb.join("data.mdb").exists() && !ndb.join("lock.mdb").exists());
        assert!(!d.join(RESET_MARKER).exists());
        assert!(!d.join(crate::shown::FILE).exists(), "note keys start again");
        assert!(!d.join(crate::engine::history::answered::FILE).exists(), "the posts are gone");
        assert!(!d.join("stats").exists());
        assert!(d.join("local-mutes.json").exists() && d.join("follow-undo.json").exists());
        assert!(d.join("ogp/card.json").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn clearing_one_kind_keeps_the_others() {
        let d = temp_dir("cache-kinds");
        let e = Engine::new(d.to_string_lossy().into_owned()).unwrap();
        // a valid, fresh card: the startup trim (running in the background) keeps it
        let card = |d: &std::path::Path| {
            let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
            let body = format!("{{\"at\":{at},\"p\":null}}");
            std::fs::create_dir_all(d.join("ogp")).unwrap();
            std::fs::write(d.join("ogp/card.json"), &body).unwrap();
            body.len() as u64
        };
        let n = card(&d);
        assert!(e.database_bytes() > 0);
        assert_eq!(e.link_card_cache_bytes(), n);
        // link cards only
        assert_eq!(e.clear_link_card_cache(), n);
        assert_eq!(e.link_card_cache_bytes(), 0);
        assert!(e.database_bytes() > 0, "database untouched");
        // database: only marked while open, nothing deleted yet
        card(&d);
        e.reset_database_on_restart().unwrap();
        assert!(e.database_reset_pending());
        assert!(e.database_bytes() > 0, "database untouched");
        e.cancel_database_reset();
        assert!(!e.database_reset_pending());
        e.reset_database_on_restart().unwrap();
        drop(e);
        apply_database_reset(&d);
        assert!(!d.join("ndb/data.mdb").exists());
        assert_eq!(crate::disk_cache::dir_bytes(&d.join("ogp")), n);
        let _ = std::fs::remove_dir_all(&d);
    }
}
