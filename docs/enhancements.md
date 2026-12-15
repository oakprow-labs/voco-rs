# Possible enhancements

Limits we know about and improvements that no milestone covers yet. An item
becomes work only when [plan.md](plan.md) has a milestone for it. Each entry
gives the limit, when it would matter, the options with the recommended one
first, and where it came from. Remove an entry when a milestone takes it up.

## Turn handling

### Timeout resume of an unconfirmed interruption

**Limit.** An interruption that is confirmed but followed by no words within a
timeout should resume playback from the unplayed text (spec section 3.6, step
5). M2 does not do it: it needs the chunker and the playback position.

**When it matters.** Once playback and false-interruption recovery exist.

**Options.** Implement it with M7/M8, which bring playback position and the
overlap classifier (recommended).

**Source.** [api-m2.md](api-m2.md), "Not in M2".

## Voice activity detection

### Silero backend and its licence

**Limit.** Only the pure-Rust `earshot` backend exists. Silero through `ort`
is left out because the Silero licence is unclear (MIT in the repository,
CC BY-NC badge in the README) and `ort` is a pre-release.

**When it matters.** For the M4 acceptance check ("Silero licence question
closed") and for better VAD quality.

**Options.** Close the licence question with the maintainers first; ship
Silero only after that (recommended). Putting it behind a feature flag was
rejected, because a flag does not settle the weights' licence.

**Source.** [api-m4.md](api-m4.md), "Scope of this PR"; spec section 6.2 and
open question 9.

### Endpointer defaults not yet measured

**Limit.** The silence endpointer's threshold (0.5), minimum speech (96 ms) and
minimum silence (320 ms) are starting points.

**When it matters.** When the M4 clip set exists (M4a).

**Options.** Tune them against the clip set (recommended).

**Source.** [api-m4.md](api-m4.md), "Config".

### The input callback may still allocate

**Limit.** The capture path takes no lock, but `Resampler::process_into` extends `Vec`s (the output and the filter's pending input). If a callback delivers more samples than the reserved capacity, the allocator runs inside the real-time callback, and some allocators take a lock.

**When it matters.** On devices whose callback size varies or exceeds `buffer_frames`, and under memory pressure.

**Options.** Preallocate the pending and output buffers for the largest callback the device can report, and refuse or split larger ones (recommended). Alternatively, resample outside the callback, on the reader's side.

**Source.** [PR #11](https://github.com/oakprow-labs/voco-rs/pull/11); `crates/voco-audio/src/engine.rs`, `resample.rs`.

### An underrun right after a flush may go uncounted

**Limit.** If a flush overlaps a render, `starving` can stay set, so the next short render is not counted as a new underrun episode. The played and dropped counts stay exact.

**When it matters.** Only for underrun statistics around a barge-in.

**Options.** Accept it (recommended). Alternatively, have `flush` reset the episode flag with a generation counter the consumer checks.

**Source.** [PR #11](https://github.com/oakprow-labs/voco-rs/pull/11); [api-m3.md](api-m3.md).
