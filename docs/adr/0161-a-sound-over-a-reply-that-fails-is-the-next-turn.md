# 161. A sound over a reply that fails is the next turn

Status: accepted, 2026-12-24.

## Context
A stress test of the full-duplex engine found three errors. If the language model or the voice failed while the transcript of a sound over the reply was on the way, the sound was dropped, also if it was a finished sentence. The end of speech that had waited for an earlier transcript was marked too late, so the latency report read too short. And `silent_after` counted time in which the reply had run out of audio.

## Decision
- **A reply that fails.** If the language model or the voice fails or times out before it is known what a sound over the reply is, the sound is the next turn, whether the user has finished or not. Its speech-to-text run goes on, as after an interruption. There is no `EngineEvent::Overlap` for it.
- **Other failures stay as they were.** If listening or the speech-to-text stage fails, the sound has a gap or no transcript, and is dropped.
- **The end of speech** is counted back over the audio that still waits too. A hold-up of the program at the end of a turn is therefore part of the total.
- **`silent_after`** is the sum of the stretches in which the reply was heard after the sound had begun.

No public name is new.

## Rejected
The first, the fourth and the last were considered in the review of the finding. The others are the author's own.
- Keeping only a sound whose end is confirmed: that takes 320 ms, and longer for speech that waited, so a finished sentence could still be lost.
- Reporting the loss and not keeping the sound: the user would have to say it again, and it would need a new event.
- Judging the sound by the words known so far: a "yeah" may be the beginning of a sentence.
- For `silent_after`, only the time at which the audio last ran out: a gap in the reply would hide what was heard before it.
- A limit on the audio that waits: it is a new behaviour, and the case is rare. See `docs/enhancements.md`.

## Consequences
- A cough over a reply that fails makes a turn that ends as `NoSpeech`. If the speech-to-text stage never answers, that turn lasts until `stt_limit`.
- `silent_after` is exact to 10 ms, the step in which the engine looks at playback, or to one device callback if that is longer. With such callbacks it is too short if the voice only just keeps up with playback: the engine then takes the reply to have run out of audio, and can report zero.
- One older test expected that the sound is dropped; `docs/test-changes.md` says what changed.
- Revisit: if turns from coughs after a failure disturb; keep only sounds that have words, in `Session::end_turn`. Cheap to reverse, no name changes.
- Revisit: if the delay from audio that waits is seen in practice; put a limit on that audio, in `Session::capture` and `Microphone`.

## Sources
- [api-m7.md](../api-m7.md), parts 4 to 6; [enhancements.md](../enhancements.md), "Full duplex".
- [Decision 151](0151-pause-the-reply-for-a-sound-until-its-transcript-is-complete.md), [153](0153-the-latency-report-plays-each-clip-as-its-own-conversation.md), [154](0154-words-that-interrupt-are-the-next-turn.md) and [157](0157-a-short-interruption-is-answered.md).
- [session.rs](../../crates/voco-engine/src/session.rs), [reply.rs](../../crates/voco-engine/src/reply.rs), and the tests [overlap.rs](../../crates/voco-engine/tests/overlap.rs), [interruption.rs](../../crates/voco-engine/tests/interruption.rs) and [listening.rs](../../crates/voco-engine/tests/listening.rs).

Edit (2026-12-26): a sound that has been judged as anything but an interruption, as
noise for example, is no longer kept, even if it still goes on. The reply goes on, the speech-to-text run of the sound is dropped,
and the rest of the sound starts nothing until there is a pause in it, because the voice
detector still takes it for the same speech. So if the reply fails after that, the rest is not
the next turn ([session.rs](../../crates/voco-engine/src/session.rs), `judge_overlap`).
