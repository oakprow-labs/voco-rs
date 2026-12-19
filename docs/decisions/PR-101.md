## PR #101 — 2026-12-19

Chosen: `abandon_turn` pushes its error at seq `u64::MAX` when the Mid gate refuses it, using `Session::push` as the overlong-replacement path already does (crates/voco-mcp/src/session.rs, `record` encode-error branch). The refusal is detected from `record` returning false at seq `u64::MAX`; with a live turn the gate is the only possible cause, so no extra field on `Turn` is needed.

Rejected: leaving the gap, since the turn already ended with Done or Error (docs/enhancements.md, "No abandon error after a Mid event at the last seq", PR #83, entry removed here; the entry's own second option). Rejected (author's own): a `Turn` flag for "gate at MAX", which adds state for a case `record`'s result already shows.

Known consequence: the abandon error repeats seq `u64::MAX`, so strict seq order does not hold in that case; the existing `seq_limit` helper asserts strict increase and is not reused. A delta at MAX is already replaced by an Error, so the only events recordable at MAX are terminal, which makes the abandon error redundant after those and "leave it" arguably equally valid.

Revisit: if a consumer needs strictly increasing Mid seqs, switch to leaving it: remove the push in `abandon_turn` and add a test for the single terminal event.

Sources: docs/enhancements.md entry (PR #83); crates/voco-mcp/src/session.rs `abandon_turn`, `record`, `drive_mid`; crates/voco-core/src/turns.rs `TurnGate::would_admit`; crates/voco-mcp/tests/seq_limit.rs.
