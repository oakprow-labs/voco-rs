## PR #48 — 2026-12-15

Idle timeout on the body read: each wait for a body frame is bounded by `with_idle_timeout` (15 s by default), restarting on every received frame; a gap of exactly the limit is a stall (`>=`). A stall is a transient failure, so it goes through the existing retry path. This takes up the recommended option of the "Stalled downloads" entry from [PR-26](0026-test-clips-fetched-from-original-hosts.md), left open by [PR-43](0043-honour-retry-after-with-a-cap.md); the entry is removed from docs/enhancements.md. Rejected: lowering the per-attempt timeout (the enhancements entry's other option), which would also cut slow but moving downloads of large clips. Rejected: covering the wait for response headers with the idle timeout too (author's own; that wait stays under the per-attempt timeout, so the new limit means only "no body data").

Default 15 s (author's own): a quarter of the 60 s per-attempt timeout, so a stall is caught well before the attempt ends, and long enough that a slow link's gaps between frames do not trip it. Rejected: no default (idle timeout off unless set; author's own), which leaves `from_env()` and the `voco-fetch` tool with the old behaviour.

Tests: the exact boundary cases use tokio's paused time (`test-util`, a dev-dependency feature of the tokio already in use; Cargo.lock unchanged); the end-to-end tests against the fake server keep at least 800 ms between each gap and its limit so a loaded runner does not make them flaky.

Revisit: if a host we fetch from pauses longer than 15 s mid-body, or if header waits stall in practice. Both are in `crates/voco-testdata/src/http.rs` (`DEFAULT_IDLE_TIMEOUT`, `read_frames`). Cheap to reverse: the setter is additive and the default is internal.

Sources: [docs/enhancements.md "Stalled downloads" entry as of PR-43](0043-honour-retry-after-with-a-cap.md); https://docs.rs/tokio/1.54.2/tokio/time/fn.timeout.html (per-frame wait); https://docs.rs/tokio/1.54.2/tokio/time/fn.pause.html (paused time, `test-util`); https://docs.rs/http-body/1.1.0/http_body/trait.Body.html (frame-by-frame body); https://crates.io/crates/tokio (licence MIT).
