## PR #40 — 2026-12-15

Chosen: `voco-mid-openai-compat` answers `UserText{kind: Partial, speculative: true}` only when `OpenAiCompatConfig::can_speculate(true)` is set. The default is `false`, and `capabilities().can_speculate` reports the setting. Rejected: always on. That is the reading of the enhancement entry that would have reversed two M5 tests (`capabilities_are_text_in_text_out`, `partial_text_makes_no_request`), and it would let a hosted Mid spend tokens on every stable partial for callers that never asked. The speculator's own `enabled` also defaults to off (api-m8b.md, "Defaults"). The setter is provisional until the owner confirms the switch over always-on.

Chosen: a speculative partial gets the same request as a `Final` on the same text, byte for byte, so a promoted speculation equals the normal answer and shares its prompt prefix. Rejected: a marker in the body. A provider would treat it as a different prompt, and it would break the prefix cache (spec section 3.4 item 7).

Chosen: one request per `Mid::run`, unchanged. A discard ends the speculation's run through its `CancelToken` or `Cancel(..)` on its input. Either way the connection closes and nothing more is emitted, and a failed speculation's `MidOutput::Error` stays on its own stream. Rejected: one run that serves the speculation and then the final, because `Event` carries no `spec_id` (api-m8b.md, "One request per speculation").

Chosen (test fixture): `voco-test-sse` gains `FakeServer::start_each`, `request_nth` and `closed_at_nth`, serving one script per connection in turn, so one Mid can be checked across a discarded speculation and the next request. Rejected (the author's own option): one server and one Mid per request. That would not show that nothing leaks from one request into the next on the same Mid and client pool.

Revisit: if the owner prefers speculation always on for this crate, change the default in `OpenAiCompatConfig::new` (`crates/voco-mid-openai-compat/src/lib.rs`) and record the two M5 tests' new expected values in docs/test-changes.md. This is cheap while voco-rs is unpublished, but a breaking behaviour change once published. When the Mid crates take history and tools, order each request as tools, system, history, then the user text (enhancements.md). `voco-mid-anthropic` gets the same switch in a later PR.

Edit (2026-12-15): after review, a run checks its `CancelToken`, and a `Cancel` already waiting on its input, before emitting each event buffered from the last network frame, so a discard between two events of one frame emits nothing more (a buffered `Done` is dropped too, and the speculator then counts waste from the deltas it saw). Rejected: checking the token only, because a `Cancel` message left the same gap. This was a pre-existing gap for every cancel, not only speculative ones. Any `Cancel` on a run's input ends it whatever its target, unchanged and now documented: a run's input belongs to one turn or one speculation. `voco-mid-anthropic` has the same gap (enhancements.md, "The Anthropic Mid emits buffered output after a cancel").

Sources:
- [spec.md](../spec.md) sections 3.4 (items 2 to 7) and 3.7, and row M8b
- [api-m8b.md](../api-m8b.md)
- [api-m5.md](../api-m5.md) ("Request", "Cancel")
- [enhancements.md](../enhancements.md), "The Mid crates do not answer speculative partials"
- LiveKit's description of preemptive generation, which spec section 3.4 cites; read as reference only: https://docs.livekit.io/agents/build/turns/

Edit (2026-12-16): the owner confirmed opt-in: `can_speculate` stays off by default for both Mid crates (digest question 46). The default is no longer provisional; the setter name is still subject to the owner's approval of PR #63.
