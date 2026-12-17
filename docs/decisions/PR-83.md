## PR #83 — 2026-12-17

Chosen: the option that `docs/enhancements.md` recommended for "An overlong Mid event at the last seq gets no error event". `drive_mid` in `crates/voco-mcp/src/session.rs` no longer adds to the seq unchecked. A Mid event at seq `u64::MAX` that is not `done` or `error` is replaced by one Mid `error` event at that seq, and the turn ends. An overlong event at `u64::MAX` gets its replacement error at the same seq, because there is no next one. No public API or wire format changes. Rejected (from the enhancement entry): resetting or bounding seqs per turn, which would change what a client sees on every turn to cover a case that needs 2^64 - 1 events. Rejected (author's own): panicking at the limit, which library code avoids.

Revisit: if seqs ever become per-turn or bounded, this special case goes away; it is internal to `session.rs`, so cheap to change. A known gap remains: after a recorded seq `u64::MAX`, `abandon_turn` cannot add an error, because the gate refuses a duplicate seq.

This also settles the voco-mcp part of the `Revisit:` line in `docs/decisions/PR-59.md` ("take the checked add in `drive_mid`").

Sources: `docs/enhancements.md` entry "An overlong Mid event at the last seq gets no error event" (removed here; the `abandon_turn` gap now has its own entry); `docs/api-m5a.md`, "Overlong event at seq `u64::MAX`"; `crates/voco-mcp/src/session.rs` (`record`, `drive_mid`); tests in `crates/voco-mcp/tests/seq_limit.rs`.
