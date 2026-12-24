# 157. A short interruption is the next turn, with a second run for what follows

Status: proposed, 2026-12-24.

## Context

The run of the speech-to-text stage that hears a sound over the reply gets no more
audio once the detector reports the end of the sound. The words of "stop" mostly come
only after that. So when it was known that the user had interrupted, the run was
closed. The reply ended, and what the user said was in no transcript and not in the
history. The same happened to a sound that was listened to for the longest time, 2.5 s.

## Decision

- **The turn.** Every interruption begins the next turn. If its run is closed, the turn
  starts with the text of that run and is not over yet.
- **The hold.** It counts from the end of the word that the detector reported, with the
  text known at the time, as in any turn. If it has passed by the time the word is
  known, the turn is over with the next audio.
- **The user goes on.** A second run hears the rest, and its text is joined to that of
  the first. Speech that is confirmed exactly at the end of the hold is still in time.
  The transcript is complete once both runs have ended. An error of either fails the
  turn. Only the last run's end-of-turn hint counts.
- **Before it is known.** If the user goes on while the first words are still on the way,
  and those known by then interrupt, both sounds are one turn, however long the pause
  was. `overlap_stt_limit` bounds it.
- **A sound that lasted too long.** If its run was closed after 2.5 s and it turns out to
  be an interruption, a second run gets everything from there on. Until it is known what
  the sound is, lost audio, a refused frame, a detector error or a microphone that stops
  fails the turn, as while the first run was hearing the sound.
- **Stream time** goes on when the detector starts afresh after lost audio. Lost audio
  does not count towards a hold.
- **After a turn** of the full-duplex engine the detector goes on. It starts afresh only
  after an utterance that was cut off at `max_utterance`.

No public name is new.

## Rejected

These alternatives are the author's own; no source gives them.

- Ending the turn as soon as the word is known: whoever says "stop", takes a breath and
  goes on would get two answers.
- Keeping the first run open for the length of the hold: the reply would stand still for
  600 ms and not 320 ms after every cough, and WeNet gives a short word only once the
  audio closes.
- Counting the hold from when the word is known: every short interruption would be
  answered later, by the time the stage took.
- A hold of 600 ms after "Stop." too, although its text ends like a sentence: what the user
  adds would be joined, but every answer to such a word would come about 0.2 s later.
- One new run that gets both parts: the audio of the first would have to be kept, and
  every word computed twice.
- Two turns if the hold had passed before the first words were known: nobody has answered
  the first yet, so its answer would be cut off at once.
- Going on ignoring a sound after 2.5 s until there is a pause: the user would have to
  repeat it.
- Only reporting audio that is lost before a long sound is judged: the middle would answer
  a sentence with a hole in it, and nothing in the turn would say so.
- Failing only the next turn for such a gap, and only if the sound interrupts: a "yeah"
  would then not end the reply, but the rule would differ from the one for the first 2.5 s.
- Starting the detector afresh after every turn, as before: speech that began just before
  the end of a hold would be confirmed up to 90 ms later. After a turn that was only a
  short word it would also lose as much of its beginning if there is no pre-roll.
- Joining two sounds before it is known what the first one is: the wait for the first
  transcript would have to go on beside the second sound. It stays in
  `docs/enhancements.md`, "Some words over a reply are not heard".
  [Decision 151](0151-pause-the-reply-for-a-sound-until-its-transcript-is-complete.md)
  expected it to come with this change; an edit there corrects that.

## Consequences

- "stop" is sent to the middle like any other text, and the agent answers it.
- Two runs of the speech-to-text stage may be open at once for a moment. A backend that
  can serve only one at a time makes the second wait.
- With the default settings, a text that ends like a sentence has a hold of 200 ms, which
  is over before the detector reports the end of the word. A stage that writes "Stop." gets
  no second run after it, and what the user adds is a turn of its own.
- A word at the 2.5 s cut is split between two runs. See `docs/enhancements.md`, "A long
  interruption may be cut within a word".
- Speech that begins just before the end of an ordinary turn still has its first part, up to
  90 ms, in the run of that turn. This was so before. See `docs/enhancements.md`, "The first
  sound of a word may go to the turn before".
- A gap in the audio while a long sound waits for its verdict also ends the reply if the
  sound would have been a backchannel.
- Four older tests expected the old behaviour; `docs/test-changes.md` says what changed.
- Revisit: if the pause after a single word turns out too short or too long with real
  speech, or a stage that writes full stops is used; change the hold in `HoldConfig` or give
  a turn that began this way its own, in `Session::close_if_over`. Cheap to reverse, no
  caller sees it.
- Revisit: if users who say "stop" want silence and not an answer; decide it before the text
  goes to the middle, in `Session::answer`. It can be added as an option.
- Revisit: if a speech-to-text stage cannot run twice at once; start the second run only
  when the first has ended, in `Session::hear_more`.

## Sources

- [api-m7.md](../api-m7.md), parts 4 to 6.
- [spec.md](../spec.md), sections 3.6 and 4.
- [stt-wenet.md](../stt-wenet.md), one run per utterance.
- [turn_end.rs](../../crates/voco-vad/src/turn_end.rs) (`hold`, `decide`) and
  [endpointer.rs](../../crates/voco-vad/src/endpointer.rs), the hold and the time to confirm.
- [hearing.rs](../../crates/voco-engine/src/hearing.rs),
  [overlap.rs](../../crates/voco-engine/src/overlap.rs) and
  [session.rs](../../crates/voco-engine/src/session.rs).
- [short_interruption.rs](../../crates/voco-engine/tests/short_interruption.rs) and
  [overlap.rs](../../crates/voco-engine/tests/overlap.rs) in the engine's tests.
