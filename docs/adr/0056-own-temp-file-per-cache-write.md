## PR #56 — 2026-12-16

Chosen: each cache write goes to a temp file of its own, `<file>.<pid>.<n>.part` (process id plus a per-process counter), renamed over the clip and removed if the write or rename fails (`crates/voco-testdata/src/store.rs:170`). Two threads filling or repairing one clip both succeed with the correct file; each still downloads it.

Rejected: a per-path lock held across the cache check, fetch and rename (author's own: it also removes the duplicate download, but it is new locking in a freeze fix, and the rename-per-writer is enough for correctness; listed first in `docs/enhancements.md`, "Concurrent fills of one clip both download"). Keeping one fixed `<file>.part`: two writers rename the same file and the second fails with ENOENT, which is the confirmed stress finding.

Chosen: the archive pacer is one async gate per host (`Pacer`, `crates/voco-testdata/src/http.rs:419`). A request holds the host's turn from its wait through the response headers, and the turn is stamped when it is released (`http.rs:186`), on headers or on failure. The next request waits until that stamp plus 5 s. OpenSLR asks for `Crawl-delay: 5` (https://www.openslr.org/robots.txt); stamping at headers means the gap holds at the server whatever the connect and send time, so spacing is 5 s plus the response time.

Rejected: stamping at send time (author's own: hyper's client gives no moment when the request has left, and the old code's stamp before the request is what let requests reach the server a few ms under 5 s apart). Reserving a future slot per waiter, as before: a waiter cancelled by its attempt timeout kept its reservation and delayed everyone behind it (confirmed stress finding).

Kept: the pacing key stays the lowercased URL authority (`http.rs:378`), so `host`, `host:443` and `user@host` are paced apart. The bundled archive URL is fixed, so this is low; recorded in `docs/enhancements.md`.

Revisit: if several archive clips are fetched at once from a host that hangs before its headers (the queue then waits up to the 60 s attempt timeout per request), release the turn after a short header wait and stamp then, in `HttpFetcher`'s attempt loop in `http.rs`; cheap to change, no public API involved. If cache fills from many threads make duplicate downloads costly, add the per-path lock in `Store::ensure`; also cheap.

Edit (2026-12-19): the "Kept" decision on the pacing key is replaced by PR #102: `host_key` now keys on scheme, lowercased host and effective port, with userinfo dropped, so `host`, `host:443` and `user@host` share one gate. The text above is unchanged.
