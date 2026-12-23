## PR #57 — 2026-12-16

Chosen: one line limit for the wire format, `voco_wire::MAX_LINE_BYTES` (1 MiB, 1 048 576 bytes, newline not counted). The adapter reader already used this number (`MAX_LINE` in `crates/voco-adapter/src/wire.rs` at 7ab6bfd, documented in docs/api-m9a.md). `Encoder::encode` refuses a longer line with `WireError::LineTooLong { bytes }`. The writer and the reader now share one constant, so every line the encoder writes is one the adapter accepts. This was finding 1 of the 0.1.0 freeze stress test, batch 2. In voco-mcp, a refused Mid event becomes a Mid `error` event at the next seq and ends the turn, as a Mid error already does (docs/api-m5a.md, "Mid error"). The session's next Mid seq now advances as soon as `TurnGate::admit` takes a seq, not only after a successful encode. Today the replacement error at the next seq already moves it on, so this only keeps the invariant local to `record`, and no test separates the two. A Tts line carries its audio separately (docs/api-m3b-wire.md) and stays far under the limit, so the Tts path has no replacement event. `WireLog` keeps mapping a `WireError` to `Error::Unsupported`, as it did for `UnknownVariant`. `voco_core::Error` has no kind closer to "over a limit", and a new core variant is not a freeze fix. The message names the length and the limit.

Provisional: `MAX_LINE_BYTES` and `WireError::LineTooLong` are new public names in the provisional wire format (spec questions 12 and 17; docs/api-m3b-wire.md, "Status: provisional"). They wait on GP before 0.1.0. Both are additive, and `WireError` is `#[non_exhaustive]`.

Rejected:
- **The encoder splits a long text delta into several deltas, so every valid event stays deliverable.** A split needs seqs between the event's seq and the producer's next one. `TurnGate` admits only a rising seq (`crates/voco-core/src/turns.rs`, `would_admit`), and the producer has already numbered its later events. `encode` would also have to return several lines, which changes its public signature. A tool call, an error or a transcript cannot be split at all.
- **A continuation field in wire v2.** It would let one event span several lines, but it changes the format version and is beyond a freeze fix.
- **A higher limit, or none.** A higher limit only moves the boundary. No limit leaves a reader with no bound on memory for one line.

The task brief preferred the split, keeping every valid event deliverable; this PR deviates from that for the reasons above. The reasoning against each option is the author's own; no outside source gives it.

Revisit: if a backend needs events over 1 MiB, for example long tool-call arguments. The fix would be a continuation field in a wire v2 (`crates/voco-wire/src/encode.rs` and the adapter reader), or a producer-side split with seqs reserved by the producer. Raising the constant is cheap. Removing it, or adding a continuation, changes the format for every binding and golden log.

Chosen (adapter): three behaviours, all in `crates/voco-adapter/src/run.rs`.
- A cancel observed during launch and handshake ends the run with `None` and kills the child at once, with no `cancel` line. The child has not finished its handshake, so it could not read one.
- A failed write to the child starts `reply_timeout`, so a child that closed its stdin ends the run.
- A `reply_timeout` too long to add to the clock (`Instant::checked_add` is `None`) means no deadline, instead of a panic.

Rejected (adapter): watching the stdin pipe for closure. tokio's child pipes give no portable way to do it, so a closed stdin is noticed at the next write (docs/enhancements.md). Clamping an overlong timeout to some maximum was also rejected: any clamp value would be arbitrary, and "too long to represent" already reads as "never" (author's own). Both are cheap to reverse.

Sources: the freeze stress verdicts for shards `wire` and `adapter` (harnesses under /data/rcad/scratch/voco-stress-010b/ and /data/rcad/scratch/stress-010b/verify-wire). Also docs/api-m3b-wire.md, docs/api-m9a.md, docs/api-m5a.md, `crates/voco-core/src/turns.rs`, and `std::time::Instant::checked_add` (https://doc.rust-lang.org/std/time/struct.Instant.html#method.checked_add).

Edit (2026-12-16): after the review panel, the `WireError::LineTooLong` variant is `#[non_exhaustive]` too, so a field (for example the limit) can be added later without breaking callers; callers outside `voco-wire` match it as `LineTooLong { bytes, .. }` and cannot build it. Rejected: adding a `limit` field now, as `MAX_LINE_BYTES` is public and the field would only repeat it. Cheap to reverse while the wire format is provisional.
