# Speech-to-text with WeNet

`voco-stt-wenet` transcribes English with
[WeNet](https://github.com/wenet-e2e/wenet)'s U2++ streaming conformer, trained
on LibriSpeech. It runs on the CPU, inside the process, and sends text while the
speaker is still talking.

[spec.md](spec.md) names sherpa-onnx as the first speech-to-text backend, and
that has not been changed.

## Temporary, and held back from releases

WeNet is the temporary speech-to-text model, not the final pick (the project
owner's decision, 2026-12-23). It stays out of releases until both of these are
done:

- [ ] **The licence of the model files is confirmed.** The files state none;
      CC BY 4.0 is inferred, see [Licence and origin](#licence-and-origin).
- [ ] **The owner's own test with a real microphone looks good.** So far only
      recordings of read speech have been tried. [mic-test.md](mic-test.md) has
      the steps.

**For the next release.** A release is one pull request that takes all of
`gpullela/dev` into `main`, which is then tagged; no crate is published on its
own. This crate is on `gpullela/dev`, so the next release contains it unless
someone acts. Before `gpullela/dev` is frozen for a release, do one of these:

1. Tick both boxes, in a pull request that says how each was settled. The same
   pull request takes the words about the hold and the unconfirmed licence out of
   this page, the crate's rustdoc, `NOTICE`, the README (feature list and crate
   table), [enhancements.md](enhancements.md#speech-to-text) and
   [known-limits.md](known-limits.md). The crate may then be released. It is
   still not the final pick.
2. Take the crate out, in a pull request into `gpullela/dev`:
   `crates/voco-stt-wenet`, everything that uses it by then (so far
   `crates/voco-mic-test` with [mic-test.md](mic-test.md), and `crates/voco-cli`
   with [cli.md](cli.md)), the packages in `Cargo.lock` that only it needs, its
   lines in `NOTICE`, the README, [enhancements.md](enhancements.md#speech-to-text)
   and [known-limits.md](known-limits.md), and this page. The decision records stay.
   Leave the crate out of the changelog too, which is written from the merged
   pull requests. After the release another pull request can bring it back.

A release pull request with neither done is not ready to merge.

**For code that uses it.** Write against the `voco_core::Stt` trait and name
`WenetStt` only where the stage is made, so that another model can take its
place.

## Get the model

Nothing is downloaded for you. Fetch two files of one pinned revision (145 MB)
into a directory:

```bash
base=https://huggingface.co/csukuangfj/sherpa-onnx-en-wenet-librispeech/resolve/1e15713049e0cdef7609db97861d87aab5dee117
mkdir -p wenet && cd wenet
for file in model-streaming.onnx tokens.txt; do
  curl -fLO "$base/$file"
done
```

For the 8-bit weights (50 MB) fetch `model-streaming.int8.onnx` in place of
`model-streaming.onnx`, and choose `WenetModel::Int8`.

`WenetStt::load` checks the SHA-256 of each file and loads the model from the
very bytes it checked. If a file is missing or different, the error names the
file, its address and the hash it should have. Other files are ignored.

## Use it

```rust
use voco_stt_wenet::{WenetOptions, WenetStt};

let stt = WenetStt::load("wenet", WenetOptions::default())?;
```

`WenetStt` is a `voco_core::Stt`:

- One run is one utterance. End the audio stream when the speech ends, as a
  voice activity detector reports it: that is what brings the `Final`. No
  silence is needed after the last word, because the run adds 320 ms of its own.
  Start the stream a little before the speech, so that its first sound is not
  cut.
- A `Partial` with all of the text so far follows each 640 ms of audio that
  adds text. The text only ever grows, so there is no `Revision`.
  `stable_prefix_len` covers the words that are complete.
- Each run ends with exactly one `Final`, with empty text if no word was heard.
- Its `start_ms` and `end_ms` are when the model gave its first and its last piece
  of text, not when the sound was heard. The start is mostly 0.2 to 0.6 s late.
  Neither is later than the end of the audio, so for a short word at the very end
  they can be equal. Take exact times from the voice activity detector.
- Audio at another rate than 16 kHz is resampled. A rate that changes within a
  run is an error.
- Speech start, speech stop and end-of-turn hints come from the voice activity
  detector, not from here.
- After a cancel, or once the stream is dropped, nothing more is sent. The
  run's thread stops after the chunk it is computing.

Load the stage once: its runs share the model. `WenetOptions::threads` (default
1) sets how many threads all runs together compute on.

Build with optimisation. A debug build is many times slower than speech. `rten`
0.28.0 needs Rust 1.94 or newer.

## Accuracy and speed

Measured on 2026-12-23 by `real_model.rs`, on the ten LibriSpeech test-clean
clips of `voco-testdata` (291 words) and on the same clips joined and played
three times as one utterance of 310 s. One thread, on a cloud machine with 8
virtual CPUs (AMD EPYC 9R45). Other jobs ran on it at the same time, so take the
times as rough:

| Weights | Words wrong | Final after the end of the audio, median / worst |
|---|---|---|
| `Fp32` | 11 of 291 (3.8%) | 34 / 34 ms |
| `Int8` | 12 of 291 (4.1%) | 33 / 39 ms |
| `Fp32`, 310 s in one run | 38 of 873 (4.4%) | not measured |

After the end of the audio one or two chunks are left to compute, at about 17 ms
each here.

The 310 s took 9 s to transcribe. Ten clips are few: an earlier trial with 50
clips of the same corpus had 4.9% of the words wrong with `Fp32` and 4.7% with
`Int8`, and a final after about 40 to 55 ms on a busier machine.

**Audio that ends with the speech.** Measured with `Fp32` on those 50 clips, each
cut after its last sound and started at eight places: of 400 runs, none lost a
spoken word that more silence would have brought. In 13 of them the text ends in
a word that nobody said, such as "but" or "again".

**Noise is the weak point.** In that trial, with white noise mixed in, 9.9% of
the words were wrong at 15 dB and 58% at 5 dB. The model knows only English read
aloud, and writes neither punctuation nor capitals. Not measured: real
microphones, conversation, accents, ARM, macOS and Windows. More limits are in
[enhancements.md](enhancements.md#speech-to-text).

## Check it with the real model

The usual tests need no model. These run only when they are told where the files
are. They need both sets of weights, and the clips in the test-data cache:

```bash
cargo run -p voco-testdata --features fetch --bin voco-fetch
VOCO_STT_WENET_DIR=/path/to/wenet \
  cargo test --release -p voco-stt-wenet -- --nocapture
```

If `voco-fetch` names a clip that it could not get, run it again: what it has is
kept. The tests need only the ten clips whose names begin with `ls-`.

## Licence and origin

- WeNet says that its pretrained models follow the licence of their data
  ([pretrained_models.md](https://github.com/wenet-e2e/wenet/blob/main/docs/pretrained_models.md)).
  For this one that is LibriSpeech, under
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). If you pass the
  model on, give the credit in [NOTICE](../NOTICE).
  The export itself carries no licence tag or licence file, so this is inferred
  from WeNet's statement.
- The model runs on [`rten`](https://crates.io/crates/rten) 0.28.0
  (MIT OR Apache-2.0), in pure Rust.
