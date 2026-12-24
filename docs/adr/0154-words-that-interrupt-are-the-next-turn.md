# 154. Go on with what interrupts the reply as the next turn

Status: proposed, 2026-12-24.

## Context

`FullDuplexEngine` ended the reply for an interruption, but what the user had said was in no
transcript and not in the history, and the rest of it was ignored until they paused. They had to
say it again. `Conversation` in `voco-core` already opens the next turn when an interruption is
confirmed, and the speech-to-text run that heard the words is still getting audio if the user is
still speaking.

This replaces "The user's words are not answered yet" in
[decision 151](0151-pause-the-reply-for-a-sound-until-its-transcript-is-complete.md), for a user
who is still speaking.

## Decision

- **The run that heard the interruption goes on as the run of the new turn.** It has all of the
  audio, from the pre-roll on. Its audio closes at the end of the turn, as in any turn.
- **The turn id is the one that `Conversation` gives** when the interruption is confirmed.
- **Everything happens in one step:** both stages are cancelled, playback is flushed and goes on,
  and the events come in the order `Overlap`, `TurnEnded` of the reply, `TurnStarted` of the new
  turn, and a partial `Transcript` with the words so far, if there are any.
- **The middle learns of the interruption from the history** of the next request. The reply ends
  there with the last chunk that was heard to its end, and is marked as interrupted. It may be
  missing if no chunk was heard. `MidInput::Interrupted` is not sent, which departs from step 3 of
  spec section 3.6.
- **Every turn gets a new `LatencyTracer`.** The end of the user's speech may lie before the last
  mark of the reply that was cut off, and a tracer refuses such a time.
- **The longest utterance counts from the beginning of the sound,** not from the interruption.
- **`EngineEvent::Overlap` also reports `counts` and `silent_after`:** how many sounds of each
  class there have been in this run, and how long the reply was still playing after the sound had
  begun. A pause does not count as playing. The variant is `#[non_exhaustive]`.
- **An interruption that has no words in the end does not bring the reply back.** The new turn
  ends without words, and the rest of the reply is lost. This departs from step 5 of spec section
  3.6, which goes on with the text that was not played.
- **An interruption whose run is already closed when it is decided stays as it was.** It ends the
  reply and is not answered. That is a short one such as "stop", and speech that is no longer
  listened to.

## Rejected

No source gives these alternatives, except where one is named. They are the author's own.

- A new run that gets the audio again: every word would be computed twice, and the answer would
  come later.
- A `SpeechStarted` of its own for the new turn: the core has already begun it.
- `TurnStarted` at the beginning of the sound: two turns would be open at once, also for every
  cough.
- No transcript until the next partial: the words that stopped the agent would not be shown.
- Waiting for the cancelled stages to end: a slow one would hold up the user's turn.
- `MidInput::Interrupted`, from spec section 3.6: the run it would go to is cancelled.
- Going on with the rest of the reply if no words come, from step 5 of spec section 3.6: the
  reply would have to be kept at every interruption until the new turn has its transcript. How
  often a stage takes all of its words back has not been measured.
- One tracer for the whole run, as before: the new turn would have no `SpeechEnd` and no total if
  the reply was still being made after the user's last word.
- Counting the longest utterance from the interruption: the run would get more than
  `max_utterance`.
- A method on the engine for the counts: `run` borrows the engine for as long as it lasts.
- Marks in `LatencyTracer` for the time until silence: they keep only the first time, so a cough
  would hide the interruption after it.
- The time from the cancel to silence, from spec section 3.8: the reply pauses before it is
  cancelled, so it would always be zero.

## Consequences

- With scripted stages on the virtual clock, the reply is silent 100 to 110 ms after the first
  sample of speech, where spec section 4 allows 150 ms. This is for detector frames of 10 ms.
  Frames of 16 or 20 ms give up to 120 ms, and frames of 30 ms up to 150 ms, which leaves no room
  for a real device. Both stages are cancelled in the step in which the words arrive, where the
  spec allows 100 ms. A real detector and a real device come on top.
- An interruption cannot be undone. If the speech-to-text stage takes the words back, the agent
  says nothing.
- A middle that wants to react to being cut off can do so only in the next request.
- "Stop" ends the reply but gets no answer until the text of a closed run can start a turn.
- Playback still stops without the short fade of spec section 3.6, step 3.
- Revisit: undoing an interruption, once a real speech-to-text stage shows how often it takes words
  back; the options are in enhancements.md. Asking for the same words in two partials would be a
  change in `overlap.rs` of `voco-engine` and would delay every interruption.
- Revisit: `MidInput::Interrupted`, once a middle keeps one run open over several turns; it would be
  sent in `end_turn` of `session.rs`.
- Revisit: the names `counts` and `silent_after` before the first release; they are cheap to change
  until then and a breaking change afterwards.

## Sources

- Spec sections [3.6](../spec.md) (interruption, heard text, resume), [3.8](../spec.md) (counts
  by class, cancel-to-silence time) and [4](../spec.md) (150 ms and 100 ms).
- [api-m7.md](../api-m7.md), "Part 4" and "Part 5"; [api-m8.md](../api-m8.md), "Rules" and
  "Confirmation".
- [enhancements.md](../enhancements.md), "An interruption that is soon over is not answered" and
  "Words taken back after an interruption leave a silence".
- `crates/voco-core/src/duplex.rs`, `crates/voco-core/src/overlap.rs`,
  `crates/voco-engine/src/session.rs`, `crates/voco-engine/src/overlap.rs`,
  `crates/voco-engine/src/reply.rs`.
- The times until silence are our own measurements, with the fakes of `crates/voco-engine/tests`
  and speech that begins at every sample in turn. `tests/interruption.rs` checks the 150 ms.

Edit (2026-12-24): since PR #PRNUM an interruption whose run is closed when it is decided is
the next turn too, a short one such as "stop" as well as speech that had been listened to for the longest
time. This replaces the last point of "Decision" and the consequence that "Stop" ends the reply
but gets no answer. The enhancements entry "An interruption that is soon over is not answered"
is gone with that limit. A run that is still getting audio goes on as decided above; for a
closed one see [api-m7.md](../api-m7.md), "Part 6".
