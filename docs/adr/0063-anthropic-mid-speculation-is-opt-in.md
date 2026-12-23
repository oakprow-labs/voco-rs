## PR #63 — 2026-12-16

Chosen: `voco-mid-anthropic` answers `UserText{kind: Partial, speculative: true}` only when `AnthropicConfig::can_speculate(true)` is set; the default is `false` and `capabilities().can_speculate` reports the setting, the same switch PR #40 gave `voco-mid-openai-compat`. Rejected: always on, for PR #40's reasons: it would reverse two M5 tests (`capabilities_are_text_in_text_out`, `partial_text_makes_no_request`) and a hosted Mid would spend tokens on every stable partial for callers that never asked. The name and default are provisional until the owner confirms them, like `OpenAiCompatConfig::can_speculate`.

Chosen: a speculative partial gets the same request as a `Final` on the same text: method, path, headers and body byte for byte (`tests/speculation.rs`). Rejected: a marker in the body, as in PR #40, because it would break the prompt prefix shared with the final request.

Chosen: before emitting each event buffered from the last network frame, a run checks its `CancelToken` and any `Cancel` already waiting on its input, so a cancel between two events of one frame emits nothing more, a buffered `Done` included. This fixes a real bug (enhancements.md, "The Anthropic Mid emits buffered output after a cancel", now removed). Rejected: checking the token only, because a `Cancel(Turn)` or `Cancel(Spec)` message left the same gap (PR #40, Edit 2026-12-15). Rejected (the author's own option): one run loop shared by both Mid crates in a crate or module they both depend on. It would add a crate for two users, and api-m5.md ("Types") already keeps the two crates separate; the run loops are now identical copies instead.

Chosen: the enhancements entry "The Mid crates do not answer speculative partials" keeps only its prefix-cache half, renamed "The Mid crates do not order history and tools for the prefix cache"; that half waits for the Mid crates to take history and tools.

Revisit: if the owner prefers speculation always on, change the default in `AnthropicConfig::new` (`crates/voco-mid-anthropic/src/lib.rs`) together with `OpenAiCompatConfig::new`, and record the two M5 tests' new expected values in docs/test-changes.md; cheap while voco-rs is unpublished, a breaking behaviour change once published. If the two `src/run.rs` files drift apart, or a third HTTP Mid crate arrives, move the run loop into one shared internal crate; cheap, as it adds no public name.

Sources:
- [spec.md](../spec.md) section 3.4 item 6 (`can_speculate`, line 134) and section 3.7 (`Capabilities`, line 196); row M8b in section 8
- [PR-40.md](0040-openai-mid-speculation-is-opt-in.md) (the OpenAI-compatible switch, and its Edit of 2026-12-15 on buffered output)
- [api-m8b.md](../api-m8b.md), "Mid crates" and "Not in M8b"; [api-m5.md](../api-m5.md), "Types", "Config", "Request", "Cancel"
- `crates/voco-mid-anthropic/src/run.rs:122` and `:143` (the check before each buffered emit), `:297` (the speculative `Partial` path); `crates/voco-mid-anthropic/src/lib.rs:26`, `:62`, `:89` (field, setter, capability)
- `crates/voco-mid-openai-compat/src/run.rs:122`, `:143`, `:297` (the PR #40 counterpart)
- Anthropic Messages streaming events, read as reference only: https://platform.claude.com/docs/en/build-with-claude/streaming

Edit (2026-12-16): the owner confirmed opt-in (digest question 46): `can_speculate` stays off by default for both Mid crates, so the always-on Revisit no longer applies unless the owner reverses it.
