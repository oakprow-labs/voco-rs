# 144. Run the WeNet model with rten, one run per utterance

Status: proposed, 2026-12-23.

## Context

`voco-stt-wenet` has the parts around its model. It now transcribes with the
real model, through [`rten`](https://github.com/robertknight/rten), as an `Stt`
stage. It is provisional until the project owner accepts the dependency and the
backend.
[ADR 0143](0143-wenet-for-first-speech-to-text.md)
says why WeNet.

## Decision

- **`rten` =0.28.0 and `rten-tensor` =0.28.0, exactly**
  ([crates.io](https://crates.io/crates/rten/0.28.0), MIT OR Apache-2.0). Pure
  Rust, 32 outside crates over all targets, build-time ones included, and no
  native library; it needs Rust 1.94. Pinned because its interface still changes
  between 0.x releases.
- **The optimiser of `rten` is off.** The export names three lengths `T` that
  differ, `rten` takes them for equal, and the first chunk fails. A test on the
  real model fails once this is no longer needed.
- **Positions start again after 308 chunks (197 s).** The export has a table of
  5,000 positions, and a longer run failed. Measured on 310 s of speech: 38 of 873
  words wrong with 308, 35 to 39 with any restart from 8 to 307 chunks, 41 when
  restarting at each chunk. 308 was chosen because it leaves shorter speech as the
  model computes it.
- **One run is one utterance, and the end of the audio stream ends it.**
  [`Stt::run`](../../crates/voco-core/src/types.rs) has no message for the end of
  the speech.
- **The run adds the silence after the last word,** 320 ms, so a caller ends the
  stream where the speech ends. The numbers are in
  [ADR 0143](0143-wenet-for-first-speech-to-text.md).
- **A frame is taken in pieces of one chunk's step,** so that a run stops within a
  chunk however long the frame is.
- **A thread for each run, and a channel of 4 events.** The model computes for
  tens of milliseconds at a time, which must not happen inside a poll.
- **The thread looks every 10 ms whether it is still wanted.**
  [`CancelToken`](../../crates/voco-core/src/types.rs) wakes nobody.
- **`threads` is an option and not `RTEN_NUM_THREADS`,** so that the program
  decides and not its environment. Default 1: that is already some 30 times faster
  than speech. A number that the system cannot start is ignored, because `rten`
  does not report it; the docs say so.
- **The real model is tested on request** (`VOCO_STT_WENET_DIR`), with a ceiling
  on the wrong words; times are printed, not asserted.

## Rejected

- ONNX Runtime or [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx), which add
  a C++ library; and our own port of the model, which is far more code to keep.
- Editing the ONNX file for the optimiser, because then it is no longer the pinned
  one.
- Refusing speech longer than the position table (the author's own); and starting
  the whole model afresh, which would lose the sound around the seam (the author's
  own).
- Finding the end of the speech in here: the voice activity detector already
  decides it.
- A new input message for the end of speech, which changes `voco-core` and every
  backend.
- Leaving the silence after the last word to the caller (the author's own), who
  loses the last word without a sign that anything is wrong.
- Only saying in the docs that a long frame delays a stop (the author's own): for
  an hour of audio in one frame the thread ran on for over a second.
- tokio's blocking pool, which would tie the crate to one runtime; and one worker
  for all runs, where a cancelled run would hold up the next.
- Adding a waker to `CancelToken`, a change of `voco-core` for a delay that nobody
  notices.
- An upper bound on `threads` (the author's own), which would be a guess.
- Fetching the 195 MB of model files in every CI run.

## Consequences

- Noise, an invented word at the end now and then, partials every 640 ms, one run
  per utterance and `rten` without its optimiser are limits in
  [enhancements.md](../enhancements.md), "Speech-to-text".
- Revisit: a new `rten` release;
  [network.rs](../../crates/voco-stt-wenet/src/network.rs) is the only file that
  uses it.
- Revisit: recordings from real microphones that this model cannot follow, or an
  owner's decision on MUSAN that lets the Zipformer in; change the model in
  `crates/voco-stt-wenet`.

## Sources

[rten](https://github.com/robertknight/rten),
[rten 0.28.0](https://crates.io/crates/rten/0.28.0),
[sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx);
[types.rs](../../crates/voco-core/src/types.rs),
[network.rs](../../crates/voco-stt-wenet/src/network.rs),
[stt-wenet.md](../stt-wenet.md).

Edit (2026-12-23): the project owner decided that WeNet is the temporary
speech-to-text model, not the final pick. The crate stays out of releases until
the licence of the model files is confirmed and the owner's own test with a real
microphone looks good. This says more exactly what "provisional" means for the
model in the context above; how the model is run does not change. What it means
for the next release is in
[stt-wenet.md](../stt-wenet.md#temporary-and-held-back-from-releases).
