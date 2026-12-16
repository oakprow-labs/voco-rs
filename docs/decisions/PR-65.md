## PR #65 — 2026-12-16

`Conversation::played_up_to(TurnId, PlayedUpTo)`: a report counts only in `AgentSpeaking`/`AgentPaused` and when the id equals `current_turn()`; otherwise it is dropped. Rejected: clamping each report to the frames queued in the turn (a report taken before the turn's audio arrives would be lost, as PR-28 found); an additive second method `played_up_to_turn` (author's own: it leaves the unsafe id-less form callable, and the only callers are tests, so there is nothing to keep compatible). A speculative turn needs no special case: `current_turn()` reports the user turn's id during `Speculating`, and the state check refuses it.

Test change: three calls in barge_in.rs report `TurnId(1)` where the turn is the second; with `TurnId(0)` they would be the stale report now dropped.

This takes up the Revisit lines of PR-28 and PR-31 (the turn id on positions).

Revisit: breaking signature on a 0.1.0 method; cheap now (no non-test caller, publish = false), costly after a publish. If hosts find the id awkward, a `PlayedReport { turn, played }` struct would be a further break, made in `duplex.rs` and the call sites.

Sources: docs/enhancements.md:486-501 (removed entry, option 1 recommended, clamping rejected); docs/api-m7.md "Positions"; docs/api-m8.md "Played positions"; docs/decisions/PR-28.md and PR-31.md (Revisit lines); crates/voco-core/src/duplex.rs `played_up_to`, `current_turn`; crates/voco-core/src/turns.rs:132.
