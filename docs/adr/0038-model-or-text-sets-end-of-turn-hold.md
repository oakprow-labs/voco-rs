## PR #38 — 2026-12-15

Chosen: the M8a hold logic lives in `voco-vad` as the module `turn_end`, with no new dependency. Rejected: `voco-core` next to `TurnManager`, which stays a pure state machine with no transcripts or audio (api-m2.md, api-m8b.md). Also rejected: a new crate, which two small types do not need.

Model trait: `TurnEndModel` is synchronous and object safe. `predict` takes `&mut self` and the last `window_len` samples at `sample_rate`, and returns the probability that the turn is complete. Rejected: an async trait, because inference is CPU work and the M4 traits are synchronous (spec section 7). Rejected: `&self`, because a backend may keep mutable inference state, as `Vad::process` does. Rejected: fixed 16 kHz / 8 s constants, which would tie the trait to one model. `predict_completion` turns a model error, NaN or an out-of-range value into `None`, so the text heuristic decides and nothing waits on a failed model. Rejected: returning the `Result` and leaving every caller to write the same fallback.

Decision: `p > complete_threshold` (strict) shortens the hold. `p <= incomplete_threshold` lengthens it. Otherwise the text cue decides: terminal punctuation shortens; a comma, ellipsis or whole-word conjunction lengthens. Every hold is capped at the safety timeout, and the turn ends at `silence >= hold`. Rejected: `>=` for complete, because Smart Turn's `inference.py` treats exactly 0.5 as incomplete. Rejected: `silence > hold`. Rejected: letting the model and the text vote together. Rejected (the author's own option): a stateful detector with its own clock. `TurnEndDecision` and its `Wait` variant are both `#[non_exhaustive]`, and callers read the wait through `remaining()`. A plain `Wait { remaining }` was rejected in review, because adding a field to it would break every caller that builds or matches it.

Defaults:
- Base hold 600 ms: spec 3.3, Pipecat's fixed silence.
- Shortened hold 200 ms: Pipecat's recommended VAD `stop_secs` with Smart Turn.
- Extended hold 3 s: Pipecat `SmartTurnParams.stop_secs`.
- Safety timeout 5 s: spec 3.3, Pipecat `user_turn_stop_timeout`.
- Thresholds 0.5 / 0.5: Smart Turn `inference.py`.

None of the defaults is measured on our clips yet. Rejected: a default middle band such as 0.3 to 0.7, because no source gives one. English conjunctions exclude `so`, `then`, `though`, `while` and `yet`, which often end a complete sentence (the author's own choice). Every row and its rejected alternative is in [api-m8a.md](../api-m8a.md).

Not in this PR: the Smart Turn v3.2 ONNX backend. It waits on the `ort` pin (spec question 8) and the training-data licence (spec question 11). See [enhancements.md](../enhancements.md).

Revisit: when the M8a acceptance clips measure false cut-offs and recall, retune the defaults in `HoldConfig::default` (`crates/voco-vad/src/turn_end.rs`). This is cheap: the values are not a format. If a backend needs async inference, add an async adapter beside the sync trait rather than changing it. If other languages' STT output needs it, widen the conjunction list in `text_cue`. Both are cheap while voco-rs is unpublished.

Sources: [spec.md](../spec.md) sections 2, 3.3, 3.7, 6.2, 6.7, 8 (row M8a) and 9 (questions 8 and 11). These were read as reference only, and nothing was copied:
- Pipecat user turn strategies (BSD-2-Clause): https://docs.pipecat.ai/server/utilities/turn-management/user-turn-strategies
- Pipecat Smart Turn overview: https://docs.pipecat.ai/server/utilities/smart-turn/smart-turn-overview
- Smart Turn repository (BSD-2-Clause), `inference.py`: https://github.com/pipecat-ai/smart-turn
