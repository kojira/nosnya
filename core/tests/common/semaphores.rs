/// LMDB names two semaphores per database on Apple systems and removes the names when
/// it is closed. Tests end with databases open (a started engine never closes its own) or
/// are killed, and the names would stay until the Mac restarts (10000 at most). Without a
/// name they work on and go with the process.
/// `dir`: folder of the database, just opened.
pub fn unname_semaphores(dir: &str) {
    if !cfg!(target_vendor = "apple") {
        return;
    }
    let lock = std::fs::read(format!("{dir}/lock.mdb")).unwrap();
    for mark in [b"/MDBr", b"/MDBw"] {
        let at = lock.windows(mark.len()).position(|w| w == mark).unwrap();
        let name = std::ffi::CStr::from_bytes_until_nul(&lock[at..]).unwrap();
        assert_eq!(unsafe { libc::sem_unlink(name.as_ptr()) }, 0);
    }
}
