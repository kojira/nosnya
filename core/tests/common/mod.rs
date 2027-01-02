//! Shared by the tests in this folder.
use std::path::Path;
use std::sync::Arc;

use nosnya_core::engine::Engine;

mod semaphores;

/// An engine on `dir` that leaves no semaphore names behind, also when the test fails.
pub fn open_engine(dir: &Path) -> Arc<Engine> {
    let dir = dir.to_str().unwrap();
    let engine = Engine::new(dir.to_string()).unwrap();
    semaphores::unname_semaphores(&format!("{dir}/ndb"));
    engine
}
