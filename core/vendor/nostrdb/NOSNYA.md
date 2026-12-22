# nostrdb 0.9.0, changed for Nosnya

Copy of the `nostrdb` 0.9.0 crate (https://github.com/damus-io/nostrdb-rs), with:

- `nostrdb/deps/lmdb/mdb.c`: at most 32 spare pages are kept for reuse. LMDB keeps every page a write ever needed until the database is closed, so one large burst of events held on to its memory.
- `nostrdb/src/protected_queue.h`: an emptied queue starts again at the beginning of its buffer, so that only as much of the buffer is touched as there was backlog.
- `src/bindings_posix.rs`: unused bindings of `memcpy`, `strlen` and the like removed (compiler warnings).
- `nostrdb/src/nostrdb.c`: a compiler warning about an unused variable in debug builds.
- `nostrdb/src/base64.h`, `nostrdb/src/bolt11/bech32.c`: byte tables marked as not being C strings (compiler warnings in the iOS build).
- `build.rs`: rebuilt when any of the C sources change, not only `nostrdb.c`.
- Files that are not needed for building (tests, samples, documents, libsodium sources) removed.

`tests/membuf.rs` in `core` measures the effect.
