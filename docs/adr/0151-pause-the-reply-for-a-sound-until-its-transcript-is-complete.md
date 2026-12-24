# 151. Pause the reply for a sound and decide once its transcript is complete

Status: proposed, 2026-12-24.

## Context

`FullDuplexEngine` ran an echo canceller but ignored the user during replies.
`Conversation::overlap` in `voco-core` can already tell noise, a backchannel and an
interruption apart, but nothing gave it sounds, words and time. Two facts make that
harder than passing events on. The detector reports the end of a sound 320 ms late.
And WeNet gives the text of a short word only after its audio has closed, 55 to 75 ms
later in a trial.

## Decision

- **A confirmed sound pauses playback** and gets a speech-to-text run of its own, with
  the pre-roll. The run's audio closes when the detector reports the end of the sound.
- **The conversation learns of the end only once the run has ended,** or once
  `overlap_stt_limit` (500 ms) has passed. It then gets the transcript and the end, with
  the end's own time.
- **Those 500 ms are the limit for a short sound,** one that lasted for less than
  `min_speech_ms` after the pause, and for any sound that has words. A longer sound that has
  ended without words waits for a run that has not ended until 2.5 s after the pause, or
  until the 500 ms have passed if that is later.
- **Time stands still where the sound was last heard.** This also covers the silence in
  which the detector is still waiting, which `Endpointer::pending_silence` tells.
  Otherwise that silence would count as speech and take a short sound past 500 ms.
- **Overlap time counts from the pause,** as `voco-core` defines it, which is 30 to 98 ms
  after the sound began.
- **A sound and a run that have both ended without words mean noise at once,** whatever the
  resume timeout is. The 2 s timeout is for a sound or a run that has not ended. If the run
  ends early while the sound goes on, the reply stays paused until the sound ends, or until
  2.5 s after the pause. This departs from step 5 of spec section 3.6 and from rule 6 of M8.
- **One sound is listened to for `min_speech_ms` plus `resume_timeout_ms` at most,** 2.5 s
  by default. This time runs on while the detector waits for the end of a silence. A sound
  that still goes on then and has no words is noise at once. Otherwise the run has
  `overlap_stt_limit` to finish, so a sound holds the reply for 3 s at most. An endless
  voice that began with "yeah" would otherwise hold it for ever.
- **An incomplete transcript that may still become a listed backchannel is held back,**
  such as "a" of "a ha". The engine compares the letters and digits of the words in
  lower case, as `voco-core` does.
- **`max_reply` and `playback_limit` stand still during a pause.** The limits of the
  middle and of the voice run on.
- **The pause belongs to a guard that resumes playback when it is dropped.** Every way
  out of a pause goes through it: a decision, a failure, a stop, a dropped future.
- **If all of the reply has played when a sound is confirmed,** the turn is complete and
  the sound is the next turn. `listen_delay` is not used.
- **A second sound ends the wait for the first one's transcript.** The first is judged by
  the words known by then. If they are an interruption, the second sound is the next turn.
- **Speech that comes while the transcript of the user's turn is on the way waits for it,**
  for as long as `stt_limit` allows. A run may leave what waited when it began and 5 s more
  unread.
- **Speech that waited is judged as if the user spoke from the pause on.** Its audio comes
  all at once, but every wait ends when it would for any other sound. Only words count
  sooner, as soon as they are there. What follows a sound that waited is listened to no
  faster than it was spoken until that sound is decided, so a second one does not end the
  wait before it began.
- **While the run gets audio, a failure on the way to it fails the turn:** lost audio, a
  refused frame, a detector error, a microphone that stops. An error of the
  speech-to-text stage does so as long as its run lasts. Otherwise they are reported.
- **An interruption ends the turn as `Interrupted`.** The history keeps the heard text.
  The user's words are not answered yet.

## Rejected

- Closing the run after the end-of-turn hold of 600 ms: the reply would stand still for
  that much longer.
- Passing the end of the sound on at once: a short word would come too late and count as
  noise.
- Holding back only the end and not the time: ticks alone would make a cough a long sound.
- Ignoring every partial: a real interruption would wait for the end of the speech.
- Counting overlap time from the beginning of the sound: 500 ms would mean something else
  with each detector setting.
- Counting the longest time only up to where the sound was last heard (the author's own,
  built first): the detector's 320 ms came on top, and a sound could hold the reply for
  3.3 s.
- Giving the run `overlap_stt_limit` after the longest time also when there are no words
  yet: it would help only a stage without partials, and every endless noise would hold the
  reply for 3 s instead of 2.5 s.
- Counting the length of speech that waited as time that has passed (the author's own,
  built first): from 2.6 s of speech on, it was noise before the stage had read any of it.
- Letting a second sound wait until the first one's transcript is there (the author's own):
  with many sounds and a slow stage, the audio would fall further and further behind.
- Joining the texts of two sounds in a row (the author's own): it needs the same change
  as an interruption by a short word, and comes with it.
- Ignoring speech while a transcript is on the way, as half duplex does: the user would
  have to say it again.
- Counting audio that waited before a run began as unread (the author's own, built first):
  the run failed for audio that the stage had no chance to read.
- A `Transcript` event for words over a reply (the author's own): it would replace the
  transcript of the turn's own question.
- `Stopped` as the outcome of an interruption (the author's own): it means that the
  caller stopped the engine.

## Consequences

- With WeNet, "mm-hm" and "yeah" may end the reply, because it wrote "and mi" and "ye" for
  them. It invented a word in 13 of 400 runs, so a cough may end it too. The tests use
  scripted transcripts.
- A speech-to-text stage needs partials. One that gives words only after its audio has
  closed cannot be interrupted by a sentence that still goes on 2.5 s after the pause.
- Each backchannel silences the agent for 0.8 to 1.2 s, by estimate.
- Playback stops without the short fade of spec section 3.6, step 3.
- Until interruptions become turns, the user has to repeat what they said.
- If speech that waited becomes the next turn, its pauses are judged before its words are
  there, so an unfinished sentence may become two turns.
- With an endless resume timeout, a long sound without words whose speech-to-text run never
  ends holds the reply for ever, as the setting asks.
- Real speakers are not tested yet.
- Revisit: the 500 ms limit and the held-back beginnings, once a speech-to-text stage has
  been measured on real backchannels; both are cheap to change, in `EngineOptions` and in
  `overlap.rs` of `voco-engine`.
- Revisit: pausing at all, if user tests find the pauses choppy; lowering the volume needs
  a gain in `PlaybackBuffer` and a rule for what counts as heard.

## Sources

- Spec sections [3.6](../spec.md) (listening while speaking) and [4](../spec.md) (150 ms
  until playback is silent).
- [api-m8.md](../api-m8.md), "Rules" and "Confirmation"; [api-m7.md](../api-m7.md), "Part 4".
- `crates/voco-core/src/duplex.rs`, `crates/voco-core/src/overlap.rs`,
  `crates/voco-vad/src/endpointer.rs`, `crates/voco-vad/src/turn_end.rs`,
  `crates/voco-audio/src/playback.rs`.
- [stt-wenet.md](../stt-wenet.md) (a partial for each 640 ms of audio that adds text).
- [enhancements.md](../enhancements.md), "WeNet: an invented word at the end" (13 of 400
  runs).
- The WeNet transcripts and the 55 to 75 ms come from our own trial of the model. The 30 to
  98 ms are our own measurement of the detector.

Edit (2026-12-24): since PR #154, what interrupts the reply is the next turn if the
speech-to-text run that heard it is still getting audio when that is decided. "The user's
words are not answered yet" and "the user has to repeat what they said" now hold only for
an interruption whose run is closed by then, such as a short "stop". See the decisions
entry of PR #154 and [api-m7.md](../api-m7.md), "Part 5".

Edit (2026-12-24): since PR #PRNUM, a short interruption such as "stop" is the next turn too,
so neither of the two sentences quoted above holds any more. "Rejected" says that joining the
texts of two sounds in a row comes with that change. It came only in part. Two sounds are one
turn if the words of the first that are known when the second is confirmed are an
interruption. If there are none yet, or only a backchannel, the first is dropped and the second
is judged on its own. See the decisions entry of PR #PRNUM and
[enhancements.md](../enhancements.md), "Some words over a reply are not heard".
