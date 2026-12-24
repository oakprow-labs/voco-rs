# 139. Run the half-duplex engine as its own crate, voco-engine

Status: proposed, 2026-12-23.

## Context

M6 needs something that runs the stages together on microphone audio.
[Spec section 5](../spec.md) asks for a tokio-based engine, and
[section 7](../spec.md) lists no crate for it. This pull request is the
listening half (microphone, voice activity, end of turn, transcript); the reply
half is stacked on it, because together they pass 1,000 lines. The crate is
provisional until the project owner approves its name.

## Decision

- **A new crate, `voco-engine`,** tokio-based, so that `voco-core` stays free of a
  runtime.
- **When an utterance is final.** One `Stt::run` per utterance: it starts when the
  [`Endpointer`](../../crates/voco-vad/src/endpointer.rs) confirms speech, with
  300 ms of audio from before it, and the engine closes the audio stream when the
  silence reaches the
  [`TurnEndDetector`](../../crates/voco-vad/src/turn_end.rs)'s hold (strategies 1
  to 3 of [spec 3.3](../spec.md)). The transcript is every `Final` of the run,
  joined, and the end of the stream completes it.
- **Never silent.** At `stt_limit` the turn is `TimedOut` even if some `Final`s
  have come: they were reported as a partial transcript and are not answered,
  because half a sentence can mean something else. A stream that ends with a
  partial no `Final` settled is `Failed`, not `NoSpeech`. Lost microphone audio,
  which [`AudioEngine::capture_dropped`](../../crates/voco-audio/src/engine.rs)
  counts, fails the utterance it hits and is a `CaptureLost` event otherwise. Both
  count the audio still queued from before the gap, which is dropped as well. A
  [`Revision`](../../crates/voco-core/src/types.rs) that reaches into a `Final`
  fails the turn too, and a `Partial` holds only the text since the last `Final`;
  the crate documentation states both.
- **After a turn.** Speech past the longest utterance goes on in a new turn. After
  a failure in mid-speech, lost audio included, the rest of the utterance is
  ignored until a pause. The one exception is a microphone that times out: it was
  silent for 2 s or more, so speech after it comes back is a new turn.
- **Loaded models.** A backend keeps its model between runs; the crate
  documentation states it.
- **One task.** Audio, stages, limits and stop are polled from the caller's
  future, so dropping it leaves nothing running. The engine owns one
  `CancelToken` per side of a turn and cancels it when it lets go of the run, as
  [enhancements.md](../enhancements.md) recommends for speculations.
- **Audio in** is a 10 ms poll of `AudioEngine::read_capture`, which has no waker
  (its callback must not lock, [spec 3.1](../spec.md)).
- **Limits.** No audio while the user speaks 2 s, transcript 5 s, utterance 60 s,
  unread audio 5 s. A stage at its limit ends the turn as `TimedOut`; an error
  ends it as `Failed`; the engine listens on. The numbers are the author's own and
  unmeasured.
- **Events** go to a callback.

## Rejected

- Putting the engine in `voco-core` (adds tokio there), in the planned `voco-cli`
  (a library caller could not use it), or in `voco-audio` (it would then depend on
  every other stage).
- Other ways to find the end of the transcript, all the author's own: taking the
  first `Final` after the close, which loses the words of a backend that sends its
  text in segments, with a turn that still says `Completed`; one `Final` after the
  close as the contract, which a backend can break with no sign of it; closing at
  the VAD's stop (a pause inside a sentence would split it); one run for the whole
  conversation (`Stt::run` takes only audio, so nothing tells a batch backend
  where an utterance ends); trusting the backend's own endpoint (only some have
  one).
- At a limit, answering the words so far, or the partial.
- Ignoring a revision, which answers the old and the new text joined.
- Cutting the transcript at `replaces_from`: nothing says how that offset counts
  the space between two finals, and a wrong cut gives a wrong transcript with no
  sign of it ([enhancements.md](../enhancements.md), "A `Final` cannot be
  revised").
- A new turn at once after a failure in mid-speech, which answers the tail of a
  sentence and, with a broken backend, fails about ten times a second.
- Starting afresh after a gap in the audio because the gap may hide a pause: the
  words after it are more often the rest of the sentence.
- A load or warm-up call on the trait: a change to `voco-core`'s public API that a
  constructor already covers.
- A task per stage, which has to be stopped and joined.
- An audio stream as input, which every caller would have to build from the same
  poll.
- Dropping audio for a slow backend, which gives a wrong transcript with no sign
  of it.
- A channel for events, which either grows without bound or drops events.

## Consequences

- Waiting for the end of the backend's stream means a late end delays every
  answer ([enhancements.md](../enhancements.md), "The transcript waits for the end
  of the backend's stream").
- A backend must not block in a poll.
- The poll of the capture queue adds up to 10 ms.
- Out-of-process adapters do not meet the loaded-model rule yet
  ([enhancements.md](../enhancements.md), "Out-of-process adapter: a fresh child
  per run").
- Revisit: a backend that signals its own end of turn (Kyutai STT,
  [spec 6.3](../spec.md)); `Hearing::on_event` in
  [hearing.rs](../../crates/voco-engine/src/hearing.rs) would then close the turn
  on it.
- Revisit: measurements with a real backend; change the defaults in
  `EngineOptions` ([options.rs](../../crates/voco-engine/src/options.rs)). Cheap.

## Sources

[spec.md](../spec.md) 3.1, 3.3, 5, 6.3 and 7;
[enhancements.md](../enhancements.md);
[endpointer.rs](../../crates/voco-vad/src/endpointer.rs),
[turn_end.rs](../../crates/voco-vad/src/turn_end.rs),
[engine.rs in voco-audio](../../crates/voco-audio/src/engine.rs),
[types.rs](../../crates/voco-core/src/types.rs).
