## PR #93 — 2026-12-18

Chosen (provisional where marked; the public names are unpublished and cheap to rename):
- `Speculator` stays a synchronous policy object. The caller owns a second private TTS request per speculation and routes every output of it through `tts_output`. With `speculative_tts` on, `mid_output` for the in-flight speculation returns the `TtsInput` for that request.
- `TtsRoute { Held, Full, Pass, Ignored }` makes the "no speculative audio before promotion" rule structural: `Pass` is only produced after promotion. After promotion, `Pass` keeps one call site for released and live audio, so order is guaranteed.
- A promotion with the buffer intact releases the audio with no new text for TTS. `Promote.tts` is empty, and the private request continues. The audio comes from `take_promoted_tts() -> Option<PromotedTts { audio, continues }>`.
- Bound: `speculative_audio_cap`, 10 s by default, as a Duration summed from each frame's sample count and rate in whole nanoseconds. The check is `<=`, so at the cap fits and one sample over does not. The 10 s default is ours and unmeasured. Provisional.
- Full buffer: the frame is refused and the buffer dropped. `Full` is returned from then on, and the caller cancels the private request. If the speculation is later promoted, its text goes to a fresh TTS request (`continues: false`), and the buffered audio counts as wasted.
- Counters: `wasted_audio_samples` and `wasted_audio` (a Duration, giving ms) cover every frame received by a discarded speculation, including the refused one, and the whole buffer of an overflowed promotion.
- `Conversation::with_speculation` forces the option off until `Conversation` routes the private TTS request.

Rejected:
- A new field on `Promote`: it breaks every existing exact match and test.
- Backpressure on a full buffer: the TTS request would stall, and the speculator would have to hold a frame it cannot place.
- Keeping the buffered start and resuming from the text range it covers: needs a text-range join the TTS backends do not promise. Our own option, not sourced from history.
- A cap in samples (frames of different rates would not add up) or in frames (no memory bound). Our own alternatives.
- Routing inside `Conversation` in this change: too large for a 20 to 30 minute review.

Revisit: if real TTS backends often overflow the cap, resume from the buffered text range instead of regenerating, in `Speculator::end_of_turn`. If `Conversation` needs the feature, route it there; the change is `with_speculation` plus its heard-text bookkeeping, and it is cheap because the names above are unpublished.

Sources: docs/spec.md section 3.4 item 3 (`speculative_tts`, off by default as in LiveKit) and item 8 (counters); crates/voco-core/src/speculation.rs `tts_output`, `end_of_turn` and `Flight`; crates/voco-core/src/fakes.rs:240 `ScriptedTts` (1 ms of audio per text byte, so the counters are exact); docs/api-m8b.md "Chosen in M8b" and "Part 3: speculative TTS". No external source was read.
