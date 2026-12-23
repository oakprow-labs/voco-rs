## PR #43 — 2026-12-15

Retry-After: a 429 or 503 whose `Retry-After` is delay-seconds (one or more ASCII digits, RFC 9110 section 10.2.3) waits that long instead of the doubling delay, held to `with_max_retry_after` (30 s by default; a value equal to the cap waits the cap). The doubling continues from where it was either way. This takes up the recommended option of the enhancements entry from [PR-26](0026-test-clips-fetched-from-original-hosts.md). Rejected: honouring it on 500, 502 and 504 too (RFC 9110 names 503 and the 3xx statuses, and RFC 6585 section 4 names 429; author's own reading that other 5xx answers carry no such promise). Rejected: a looser parse that accepts `+3`, `3.5` or surrounding junk (not delay-seconds under the grammar). Rejected: no cap (a server could make a test run wait for hours; a value too large for u64 is held to the cap).

Cap: 30 s (author's own). It is ten times the 3 s base delay of `from_env()` and below that schedule's last wait (48 s). It is long enough for a short rate-limit window, and short enough that a misbehaving host cannot stall a test run for minutes per clip. Rejected: reusing the per-attempt timeout (60 s) as the cap, which ties two unrelated limits together.

HTTP-date form: deferred, and it falls back to the doubling delay. It needs either our own IMF-fixdate parser measured against the system clock, or a date crate such as `httpdate` (MIT/Apache-2.0). Either is more than this follow-up's scope, which adds no dependency. Recorded in docs/enhancements.md. The stalled-download idle timeout from the same entry is also left there.

Revisit: if a host we fetch from sends HTTP dates, or if 30 s is too short for a host's rate limit. Both are in `crates/voco-testdata/src/http.rs` (`retry_after_wait`, `DEFAULT_MAX_RETRY_AFTER`). Cheap to reverse: the setter is additive and the default is internal.

Sources: https://www.rfc-editor.org/rfc/rfc9110#section-10.2.3 (Retry-After, delay-seconds and HTTP-date), https://www.rfc-editor.org/rfc/rfc9110#section-15.6.4 (503), https://www.rfc-editor.org/rfc/rfc6585#section-4 (429), https://crates.io/crates/httpdate (licence MIT OR Apache-2.0).

Edit (2026-12-15): PR #48 takes up the stalled-download idle timeout; see [PR-48.md](0048-idle-timeout-for-stalled-downloads.md).
