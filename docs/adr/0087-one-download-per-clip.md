## PR #87 — 2026-12-17

Chosen: `Store::ensure` takes a per-path lock, held across the cache check, fetch and rename, so a second concurrent caller of the same clip finds a hit and does not download (the recommended option of the `docs/enhancements.md` entry "Concurrent fills of one clip both download", now removed). The locks are a `Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>` in the store (`store.rs:121`, `fill_lock` and `release_fill_lock`); the table mutex is held only to get or drop an entry, never across a fetch, so different clips do not wait for each other (test `different_clips_are_fetched_in_parallel` has each fetch wait for the other to start). No public API changed. `Store` now needs `F: Sync` only to be shared across threads, which `&Store` already required.

Rejected: a lock file next to the clip (covers several processes, but needs cleanup after a crash and a stale-lock rule; the cost is not worth it while the only users are threads of one test binary). Rejected: keeping both downloads (the current behaviour; wastes bandwidth and, for an archive clip, a second 5 s host turn).

A poisoned lock does not panic: `lock()` recovers the guard with `PoisonError::into_inner`. The guarded values (`()` and a map that is only inserted into or removed from in single calls) cannot be left half-updated, and a fetcher that panicked must not wedge every later `ensure` of that clip (test `a_fetcher_that_panicked_does_not_wedge_later_ensures`). Rejected: mapping to `Error::Io`, which would make one panic fail that clip for the life of the store.

The table does not grow without bound: after a fill the caller removes the entry when only the table and itself hold it (`Arc::strong_count == 2`, checked under the table mutex, where every clone is also made). A waiting thread holds a clone, so the last of the waiters removes it. Rejected: leaving entries in place (one small entry per clip ever asked for; cheap to avoid).

Revisit: if several processes fill one cache, add a lock file in `store.rs` around the same section; the per-path mutex stays for the threads of one process.

Sources: `docs/enhancements.md` entry "Concurrent fills of one clip both download" (removed in this PR; options and the 0.1.0 freeze origin, PR #56); `crates/voco-testdata/src/store.rs` (`ensure`, `fill`, `write_atomically`); std `Mutex` poisoning, https://doc.rust-lang.org/std/sync/struct.Mutex.html#poisoning and `PoisonError::into_inner`, https://doc.rust-lang.org/std/sync/struct.PoisonError.html#method.into_inner.
