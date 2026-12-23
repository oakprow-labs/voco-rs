## PR #84 — 2026-12-17

Chosen: `AguiMapper` remembers at most the 1024 most recently closed turns (a private `CLOSED_TURNS_KEPT`), evicting the oldest first, so its memory stays bounded. A late event for a turn closed before those starts a run again. This narrows the documented behaviour that every ended turn's late events are dropped. Rejected (the option the enhancement entry recommends): keeping only the highest closed id. That needs strictly increasing turn ids, which this public type cannot assume: `TurnId` is `pub struct TurnId(pub u64)` (`crates/voco-core/src/types.rs:22`), and only `TurnManager::start_turn` allocates increasing ids (`crates/voco-core/src/turns.rs:274-277`). Rejected (author's own): leaving the set unbounded, at 8 bytes per turn forever.

Revisit: once the engine guarantees increasing ids for every way of feeding the mapper, switch to "highest closed id" and drop the bound. The bound and its eviction are private to `crates/voco-agui/src/mapper.rs`, so either change is cheap. The number 1024 is stated in the doc comment and in `docs/api-m5a.md`; change both with it.

Sources: `docs/enhancements.md`, "AG-UI mapper remembers every closed turn" (M5a part 2); `docs/api-m5a.md`; the tests in `crates/voco-agui/tests/mapping.rs`.
