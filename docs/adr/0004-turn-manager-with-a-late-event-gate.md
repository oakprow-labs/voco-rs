## PR #4 — 2026-12-15

Chosen: a pure synchronous `TurnManager` state machine, an `EventBus` that stamps `seq` per turn from 0, and a `TurnGate` that drops events of a cancelled turn and any `seq` not above the highest admitted (so duplicates and reordered late events fail). One gate per stream, because each stage numbers its own output. The manager allocates ids itself and hands a fresh `CancelToken` to each turn. Rejected: a tokio-broadcast bus (spec section 5 keeps the traits tokio-free), checking only the stage's token (a late event already in flight would pass, spec 3.8), a manager that drives the stages (needs the async engine), caller-supplied ids (a reused id could un-cancel a turn). New dev-dependency: `proptest` 1.12.0 (MIT OR Apache-2.0) for the two property tests. Left to later milestones: the timeout resume (M7/M8), filtering by `spec_id` and promote-or-restart on `EndOfTurn` while speculating (M8b).

Every item's rejected alternative is in the [M2 "Chosen in M2" table](../api-m2.md#chosen-in-m2).

Sources: [PR #4](https://github.com/oakprow-labs/voco-rs/pull/4); [api-m2.md](../api-m2.md); [spec.md](../spec.md) sections 3.5, 3.6, 3.8 and 8 (M2).

Revisit: the signal and action names are cheap to rename before a release; the open gaps are listed in [enhancements.md](../enhancements.md).
