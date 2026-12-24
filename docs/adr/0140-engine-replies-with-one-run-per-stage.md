# 140. Answer each turn with one middle run and one text-to-speech run

Status: proposed, 2026-12-23.

## Context

The listening half of `voco-engine` turns speech into transcripts.
`HalfDuplexEngine` now answers: the transcript goes to the middle, its text through the
[chunker](../../crates/voco-core/src/chunk.rs) to the text-to-speech stage, and
the audio, resampled to the device's rate, to playback. `new` takes the middle
and the text-to-speech stage as well; the listening half was never released.
This is provisional, like the crate it extends, until the project owner accepts
the crate's name, the new public names and the difference from the spec.

## Decision

- **Turn state** is the existing
  [`Conversation`](../../crates/voco-core/src/duplex.rs), so barge-in can be added
  on the same state machine ([spec 3.5](../spec.md)). A reply cut short is closed
  as an interruption, so the history keeps only the text that was heard
  ([spec 3.6](../spec.md)); that opens and closes an empty turn, so it uses up two
  turn ids.
- **Runs.** One middle run and one text-to-speech run per turn; the second starts
  with the first phrase, so an empty reply starts none. `Done` must come before a
  stage's stream ends; a stream that ends without it is an error, not a short
  reply. A `Done` before the `Flush` is ignored, and a voice that is done without
  any audio is an error, because the history would say the user heard the reply.
- **What was heard** is worked out from the device's played samples, converted to
  the voice's rate. The [resampler](../../crates/voco-audio/src/resample.rs) keeps
  back its last samples, under a millisecond, until more audio or the end comes,
  so once everything queued has played, all the audio the voice gave counts as
  played.
- **When a reply is over.** Once the device has counted every sample the engine
  queued. If something else flushes the queue, the turn ends as `TimedOut` at
  playback, and the history has only what was heard.
- **Backpressure.** The middle is not read while a phrase waits for the
  text-to-speech stage (8 phrases), and that stage is not read while its last
  audio waits for playback.
- **Limits.** Next text 15 s, next audio 10 s, speaker 2 s, whole reply 5 min.
  The last one ends a middle or a voice that goes on for ever, which no wait for
  the next item can. The text-to-speech limit runs only once the whole reply is
  sent or while the stage takes no text, because a streaming voice may hold back
  its last words until more text comes ([spec 6.5](../spec.md)). Empty text and
  empty audio do not count as progress. The numbers are the author's own and
  unmeasured.
- **Half duplex.** The microphone is ignored from the end of the user's turn until
  200 ms after the playback buffer is empty, because the device still holds some
  audio then.
- **A stop** is looked at again after every poll. A stage that computes in its
  poll may give its result after the stop, and it must not start a request to the
  next stage.
- **Stalled text** is spoken after the chunker's idle time only if the middle
  stalled. Time in which the engine held the middle back for a slow voice does not
  count, or a slow voice would get broken-up phrases.
- **A tool call** fails the turn. The engine has no tools to run
  ([spec section 1](../spec.md), non-goals).
- `AudioEngine::playback_sample_rate` is new in `voco-audio`.

## Rejected

- A new "aborted" signal in `TurnManager`: a public change to `voco-core` for a
  gap in turn ids that harms nothing.
- Starting the text-to-speech run with the middle, which saves its start-up time
  but wastes a run on every empty or failed reply.
- Reading on to the end of the voice's stream, as the listening half does for
  speech to text:
  [`TtsOutput::Done`](../../crates/voco-core/src/types.rs) already means that all
  flushed text has been spoken.
- Converting the played count and nothing more, which drops the last phrase of a
  reply cut short whenever the two rates differ.
- Adding the resampler's lag to every count, which needs its filter length in
  `voco-audio`'s public API and calls audio heard before it has played.
- Ending a reply once the playback queue is empty:
  [`PlaybackBuffer`](../../crates/voco-audio/src/playback.rs) empties the queue
  before it counts, so a very short reply could end as not heard.
- Unbounded queues, which let a fast voice synthesise a whole reply nobody may
  hear.
- No limit on the whole reply: the microphone is ignored during a reply, so the
  user cannot end it.
- Listening at once after a reply, which hears its end without echo
  cancellation.
- Ignoring a tool call, which would leave the user in silence.
- A playback rate in the options, which can disagree with the device.

## Consequences

- What a voice that breaks the `Done` rule loses is in
  [enhancements.md](../enhancements.md), "A reply counts as spoken when the voice
  says it is done".
- What a stop can still miss is in [enhancements.md](../enhancements.md), "A stop
  can miss the last buffer the device took".
- The audio already queued plays on while a blocking poll lasts
  ([enhancements.md](../enhancements.md), "A stage that blocks its poll holds up
  the engine").
- Every reply goes through the chunker, also for a voice that takes raw deltas
  ([enhancements.md](../enhancements.md), "The engine always sends whole phrases
  to the voice").
- The middle gets only the turn's text
  ([enhancements.md](../enhancements.md), on the Mid crates).
- Revisit: barge-in (M7); keep the microphone open in `Session::is_open`
  ([session.rs](../../crates/voco-engine/src/session.rs)) and feed
  `Conversation::overlap`.
- Revisit: a history input in `voco-core`; change `Session::answer` in the same
  file.

## Sources

[spec.md](../spec.md) 1, 3.5, 3.6 and 6.5;
[enhancements.md](../enhancements.md);
[duplex.rs](../../crates/voco-core/src/duplex.rs),
[chunk.rs](../../crates/voco-core/src/chunk.rs),
[types.rs](../../crates/voco-core/src/types.rs),
[resample.rs](../../crates/voco-audio/src/resample.rs),
[playback.rs](../../crates/voco-audio/src/playback.rs).

Edit (2026-12-24): since pull request #PRNUM the middle also gets what was said in
earlier turns, as `MidInput::History` before the turn's text. The consequence
above that it gets only the turn's text no longer holds, and the last `Revisit`
line is done. The file of that pull request in this folder has the decision.
