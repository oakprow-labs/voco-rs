# 141. Use Phonon 31m instead of Kokoro as the first text-to-speech backend

Status: proposed, 2026-12-23.

## Context

M6 needs a first text-to-speech stage, and [spec 6.5](../spec.md) names Kokoro.
This pull request is `voco-tts-phonon` without its model: options, file check,
run loop and cancel. It is provisional until the project owner accepts the
backend.

## Decision

- **Phonon 31m English instead of Kokoro.**
  [Phonon](https://huggingface.co/gradium/phonon-31m-en/blob/a924866d9e6e2ad91fc3c797d3ef28587f021026/README.md)
  takes text directly, streams, and is Apache-2.0.
- **It is not known whether Phonon reuses Kyutai's weights.** Its card says that
  it
  [builds on Pocket TTS and Mimi](https://huggingface.co/gradium/phonon-31m-en/blob/a924866d9e6e2ad91fc3c797d3ef28587f021026/README.md),
  not whether any of their weights are in it. Those are CC BY 4.0, and the
  "Prohibited use" section that spoke against Pocket TTS itself would then matter
  here too. Gradium gives the model out under plain Apache-2.0; we rely on that,
  credit Kyutai in `NOTICE` and leave the question to the owner.
- **Revision a924866d, with fixed hashes.** It is the first one with a
  [licence file](https://huggingface.co/gradium/phonon-31m-en/blob/a924866d9e6e2ad91fc3c797d3ef28587f021026/LICENSE).
- **Only a phrase's last 10 ms carry its text.**
  [`HeardTextTracker`](../../crates/voco-core/src/history.rs) counts a frame's
  whole range as heard once the frame has played, and the model gives no times for
  words.
- **One thread per run, which also stops its model.** Dropping a speech blocks
  until the model's current step is done, 0.1 to 0.6 s in our trial, so it
  happens on the run's thread, away from the caller.
- **At most three cancelled speeches of a conversation still compute.** A new
  speech starts beside up to two of them. Runs that nobody cancelled are not
  limited. The number is the author's own.
- **The caller's poll reads the input,** so a `Cancel` in it takes effect while
  the model computes. At most 64 KiB of text is read ahead.
- **Text without a letter or digit is skipped,** because the model returns an
  error for an empty text or an emoji. This is only the cheap check: some symbols,
  such as the emoji of blood type A, count as letters in Unicode and still leave
  the model nothing to say, so an engine may also answer with a speech without
  audio.
- **No text chunker inside.** It belongs before the stage, where every backend can
  use it.

## Rejected

- [Kokoro](https://huggingface.co/hexgrad/Kokoro-82M), which needs phonemes: its
  own tool
  [falls back to espeak-ng](https://github.com/hexgrad/kokoro/blob/main/README.md)
  (GPL-3.0), and the question
  [where its word list comes from](https://github.com/hexgrad/misaki/issues/113)
  had no answer on 2026-12-15.
- [Soprano 80M](https://huggingface.co/ekwek/Soprano-1.1-80M), which took 0.8 to
  1.2 times the length of the audio in our trials, with first audio after 295 to
  529 ms on a busy machine.
- [Kyutai Pocket TTS](https://huggingface.co/kyutai/pocket-tts), whose card has a
  "Prohibited use" section.
- Treating the silence about Kyutai's weights as a no (author's own).
- Loading whatever the model directory holds: the larger Phonon models have the
  same file layout and are CC BY-NC.
- Downloading on open: a library should not use the network unasked.
- The phrase's range on every frame, which records a full sentence as heard after
  80 ms.
- Times estimated from the length of the text (author's own), which are guesses in
  a record of what was said.
- One long-lived thread that drops the speeches of all runs, as first planned: it
  is one more thread with a queue, and it drops them one after the other.
- Always waiting for the old speech, which delays every reply after an
  interruption; or no bound, where each interruption slows all the others.
- Reading the input on the speech thread between chunks, which sees the cancel
  only after the current step.
- Passing on the model's error for a text with nothing to say, which would end a
  reply over one emoji.
- A second text chunker inside the stage, which would hold back a complete phrase
  until more text comes.

## Consequences

- An interrupted phrase does not count as heard.
- A third quick interruption waits for the model, and a cancel token wakes a
  waiting caller only after the current step
  ([enhancements.md](../enhancements.md), "Text-to-speech").
- The crate is unpublished, so its names are cheap to change.
- Revisit: `ptts` gives word times
  ([phrase.rs](../../crates/voco-tts-phonon/src/phrase.rs)) or a way to stop
  within a step ([speeches.rs](../../crates/voco-tts-phonon/src/speeches.rs)).
- Revisit: a server that shares one model among many conversations should count
  the old speeches per conversation, and may want a limit on all of them
  ([speeches.rs](../../crates/voco-tts-phonon/src/speeches.rs)).

## Sources

[spec.md](../spec.md) 6.5;
[Phonon model card](https://huggingface.co/gradium/phonon-31m-en/blob/a924866d9e6e2ad91fc3c797d3ef28587f021026/README.md)
and
[licence](https://huggingface.co/gradium/phonon-31m-en/blob/a924866d9e6e2ad91fc3c797d3ef28587f021026/LICENSE);
[Kokoro](https://huggingface.co/hexgrad/Kokoro-82M),
[its README](https://github.com/hexgrad/kokoro/blob/main/README.md),
[misaki issue 113](https://github.com/hexgrad/misaki/issues/113),
[Soprano](https://huggingface.co/ekwek/Soprano-1.1-80M),
[Pocket TTS](https://huggingface.co/kyutai/pocket-tts);
[history.rs](../../crates/voco-core/src/history.rs).
