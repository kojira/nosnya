//! Engines opened by the tests leave no semaphore names behind (see `common/semaphores.rs`).
//! `scripts/core-test.sh` checks that nothing is left and fails if this test leaves any.
mod common;

#[test]
fn a_started_engine_leaves_no_semaphore_names() {
    let dir = std::env::temp_dir().join(format!("nosnya-semaphores-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // started, it is never closed
    let e = common::open_engine(&dir);
    e.set_fallback_relays(vec!["ws://127.0.0.1:1/".into()]);
    e.configure_cluster(false);
    e.clone().start();
    let _ = std::fs::remove_dir_all(&dir);
}
