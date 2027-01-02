# nostrdb 0.9.0, changed for Nosnya

Copy of the `nostrdb` 0.9.0 crate (https://github.com/damus-io/nostrdb-rs), with:

- `nostrdb/deps/lmdb/mdb.c`: at most 32 spare pages are kept for reuse. LMDB keeps every page a write ever needed until the database is closed, so one large burst of events held on to its memory.
- `nostrdb/src/protected_queue.h`: an emptied queue starts again at the beginning of its buffer, so that only as much of the buffer is touched as there was backlog.
- `src/bindings_posix.rs`: unused bindings of `memcpy`, `strlen` and the like removed (compiler warnings).
- `nostrdb/src/nostrdb.c`: a compiler warning about an unused variable in debug builds.
- `nostrdb/src/base64.h`, `nostrdb/src/bolt11/bech32.c`: byte tables marked as not being C strings (compiler warnings in the iOS build).
- `nostrdb/src/base64.c`: the "not a base64 character" mark is compared as -1, which also holds where `char` is unsigned (Android).
- Deleting notes (nostrdb has no way to): `ndb_delete_notes` in `nostrdb/src/nostrdb.c` has the writer thread delete notes with all their index entries, counts, blocks, relays and profile records, in small transactions. The newest note and profile record stay, since the next key is the last one plus one. Whoever adds an index must delete from it there too; `ndb_stray_entries` finds what was forgotten.
- `nostrdb/deps/lmdb/mdb.c`, `lmdb.h`: `mdb_env_set_softlimit` and `mdb_txn_dirty_pages`. The map is a sixteenth (at least 4 MiB) larger than the configured size, but only deleting may use that part: a full database needs free pages to delete anything.
- `nostrdb/deps/lmdb/mdb.c`, `lmdb.h`: `mdb_env_release_pages` (`ndb_release_pages`) takes the mapped pages of the file out of the memory of the process on Linux and Android, where they count. Deleting does so every few notes.
- `nostrdb/src/nostrdb.c`: lost write transactions are counted (`ndb_write_failures`); a transaction that cannot begin no longer leaks its notes. `ndb_used_bytes` tells the size without free pages, `ndb_next_note` walks the notes. `nostrdb/src/thread.h`: `pthread_cond_broadcast` for Windows.
- `nostrdb/src/nostrdb.c`: the threads that take events in look at the database anew for each event. One read transaction for a whole backlog kept the writer from reusing the pages it freed meanwhile: the file grew to its limit and events were lost, although little was stored.
- `src/ndb.rs` and both `src/bindings_*.rs`: the above for Rust.
- `build.rs`: rebuilt when any of the C sources change, not only `nostrdb.c`.
- Files that are not needed for building (tests, samples, documents, libsodium sources) removed.

`tests/membuf.rs` in `core` measures the effect.

## License

MIT, see `LICENSE` and `nostrdb/LICENSE`. The author, William Casarin, changed the license file from GPL to MIT on 2024-05-28 (nostrdb-rs commit 31ea02a, "switch to MIT license"), and the published 0.9.0 crate contains the MIT text. `license = "GPL-3.0-or-later"` in its `Cargo.toml` appears to be a leftover (upstream pull request 62 corrects it, not merged yet); that field is kept as published. The bundled libraries keep their own license files and copyright notices.
