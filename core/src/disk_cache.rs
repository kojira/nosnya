//! On-device caches kept in plain directories (pictures, link cards): their
//! size, trimming the oldest files over a limit, and clearing them.
//! Exported so both apps (iOS, Android) share the same rules.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Picture cache: over 300 MB, trim to 250 MB.
pub const IMAGE_CACHE_MAX: u64 = 300 * 1024 * 1024;
pub const IMAGE_CACHE_TARGET: u64 = 250 * 1024 * 1024;

/// Plain files directly in `dir` with their size and modification time.
fn files(dir: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    rd.filter_map(|e| {
        let e = e.ok()?;
        let m = e.metadata().ok()?;
        m.is_file().then(|| (e.path(), m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH)))
    })
    .collect()
}

/// Total bytes of the files in `dir` (0 when it does not exist).
pub fn dir_bytes(dir: &Path) -> u64 {
    files(dir).iter().map(|(_, n, _)| n).sum()
}

/// When the files in `dir` add up to more than `max_bytes`, delete the least
/// recently modified ones until at most `target_bytes` remain.
/// Returns the number of bytes removed.
pub fn trim_oldest(dir: &Path, max_bytes: u64, target_bytes: u64) -> u64 {
    let mut all = files(dir);
    let mut total: u64 = all.iter().map(|(_, n, _)| n).sum();
    if total <= max_bytes {
        return 0;
    }
    all.sort_by_key(|(_, _, t)| *t);
    let mut removed = 0;
    for (path, n, _) in all {
        if total <= target_bytes {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= n;
            removed += n;
        }
    }
    removed
}

/// Delete every file in `dir` (the directory itself stays). Returns bytes removed.
pub fn clear(dir: &Path) -> u64 {
    files(dir).into_iter().filter(|(p, _, _)| std::fs::remove_file(p).is_ok()).map(|(_, n, _)| n).sum()
}

/// Bytes used by the cache directory at `path`.
#[uniffi::export]
pub fn cache_dir_bytes(path: String) -> u64 {
    dir_bytes(Path::new(&path))
}

/// Trim the cache directory at `path` (oldest files first) when it is over
/// `max_bytes`, down to `target_bytes`. Returns the bytes removed.
#[uniffi::export]
pub fn trim_cache_dir(path: String, max_bytes: u64, target_bytes: u64) -> u64 {
    trim_oldest(Path::new(&path), max_bytes, target_bytes)
}

/// Trim the picture cache at `path` to the shared limit (300 MB -> 250 MB).
#[uniffi::export]
pub fn trim_image_cache(path: String) -> u64 {
    trim_oldest(Path::new(&path), IMAGE_CACHE_MAX, IMAGE_CACHE_TARGET)
}

/// Delete every file in the cache directory at `path`. Returns the bytes removed.
#[uniffi::export]
pub fn clear_cache_dir(path: String) -> u64 {
    clear(Path::new(&path))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::time::Duration;

    pub(crate) fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nosnya-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A file of `bytes` modified `age_secs` ago.
    pub(crate) fn put(dir: &Path, name: &str, bytes: usize, age_secs: u64) {
        let p = dir.join(name);
        std::fs::write(&p, vec![0u8; bytes]).unwrap();
        let f = std::fs::File::options().write(true).open(&p).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(age_secs)).unwrap();
    }

    #[test]
    fn trim_oldest_removes_oldest_files_until_target() {
        let d = temp_dir("trim");
        put(&d, "a", 100, 400);
        put(&d, "b", 100, 300);
        put(&d, "c", 100, 200);
        put(&d, "d", 100, 100);
        assert_eq!(dir_bytes(&d), 400);
        // under the limit: nothing happens
        assert_eq!(trim_oldest(&d, 400, 200), 0);
        // over the limit: the two oldest go
        assert_eq!(trim_oldest(&d, 350, 200), 200);
        assert!(!d.join("a").exists() && !d.join("b").exists());
        assert!(d.join("c").exists() && d.join("d").exists());
        assert_eq!(dir_bytes(&d), 200);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn clear_removes_every_file_of_that_dir_only() {
        let d = temp_dir("clear-a");
        let other = temp_dir("clear-b");
        put(&d, "a", 10, 0);
        put(&d, "b", 20, 0);
        put(&other, "c", 30, 0);
        assert_eq!(clear(&d), 30);
        assert_eq!(dir_bytes(&d), 0);
        assert!(d.exists());
        assert_eq!(dir_bytes(&other), 30);
        assert_eq!(dir_bytes(&d.join("missing")), 0);
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&other);
    }
}
