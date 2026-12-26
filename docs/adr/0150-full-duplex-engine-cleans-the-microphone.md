# 150. Clean the capture of echo in a full-duplex engine that shares the session

Status: proposed, 2026-12-24.

## Context

M7 needs an engine that listens while the agent speaks ([spec 3.3 and 3.6](../spec.md)). Until now no engine read the far-end tap, and `voco-engine` had no echo canceller. This is the first part: the capture is cleaned, but the microphone is still ignored during replies. The new public names wait for the project owner.

## Decision

- **`FullDuplexEngine<V, A>`** in `voco-engine`, on the same session, hearing and reply code as `HalfDuplexEngine`. The caller passes any `Aec` at 16 kHz.
- **Order.** One far-end frame, then one captured frame; a surplus of far-end frames goes in first. The capture queue is read before the far end, so that the far end holds everything that can be heard in the capture.
- **When.** From the start of `run` to its end, in silence and during replies too, because the canceller learns the echo while the agent speaks.
- **Gaps.** At the start of a run, after lost audio on either side and after a refused frame, both queues are emptied and the canceller is reset. A new turn does not reset it.
- **Errors.** While the user speaks, a refused frame fails the turn at `EngineStage::Aec`. Otherwise it is an `EngineEvent::AecFailed`, reported once in each run until the canceller works again, and a running reply goes on. Whether it is failing is kept per run, as for the voice detector, so that a new run on a broken canceller says so again.
- **Tests.** The half-duplex tests run again on this engine with `PassthroughAec`.

## Rejected

- A setting on `HalfDuplexEngine`: the name would be wrong, and it could not take the canceller.
- An engine with a session of its own: the turn logic would exist twice.
- A `sonora` feature on `voco-engine`: the choice of canceller belongs to the caller.
- `webrtc-audio-processing`: it needs a C++ build.
- All of the far end, then all of the capture. Measured once on a synthetic echo, `SonoraAec` then took the echo down by 5 dB instead of about 45 after 1 s had piled up; its render buffer overruns and resets. The figures depend on the noise used: over two noises, the chosen order kept the echo 39 to 45 dB down.
- Going on after a refused frame or lost audio: the two sides are then out of step (the author's own).
- Silence in place of a gap: it needs the length of the gap on each side; kept in enhancements.md (the author's own).
- Failing a reply when the canceller fails: the canceller has no part in the reply (the author's own).
- A boxed canceller: a type parameter matches the voice detector, and a box can be allowed later without a break (the author's own).

## Consequences

- Every gap costs the canceller what it has learned, so some echo gets through for the first seconds after it.
- The canceller runs on the engine's task. Its CPU cost was measured only once, in review: about 5 ms per second of audio in a release build.
- Cleaned audio comes in whole canceller frames, which can add up to one frame (10 ms at the usual 160 samples) of delay. For the same reason up to one frame from before the end of `listen_delay` may still be heard.
- Lost far-end audio alone also drops the queued capture and is reported as lost audio.
- A reset that falls between the device's output and input callbacks can leave about one period of capture without its far end. No order of emptying the queues avoids this.
- Revisit: gaps turn out to be common on real devices; fill them with silence in `Microphone::restart` ([microphone.rs](../../crates/voco-engine/src/microphone.rs)). Cheap.
- Revisit: a program must pick the canceller at run time; implement `Aec` for a boxed `Aec` in `voco-aec`. Cheap, it only adds.
- Revisit: a better name is wanted for `FullDuplexEngine` or `AecFailed`; rename it before a release. After a release this breaks callers.

## Sources

- [spec.md](../spec.md) 3.1, 3.3, 3.6 and 7; [api-m7.md](../api-m7.md), "Part 3"; [enhancements.md](../enhancements.md), "Full duplex".
- [microphone.rs](../../crates/voco-engine/src/microphone.rs), [session.rs](../../crates/voco-engine/src/session.rs), [reframe.rs](../../crates/voco-aec/src/reframe.rs), [engine.rs in voco-audio](../../crates/voco-audio/src/engine.rs).
- The source of [sonora-aec3 0.3.0](https://crates.io/crates/sonora-aec3/0.3.0), `render_delay_buffer.rs`.
