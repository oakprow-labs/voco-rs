# Text-to-speech with Phonon

`voco-tts-phonon` speaks English with the
[Phonon 31m](https://huggingface.co/gradium/phonon-31m-en) model from Gradium.
It runs on the CPU, inside the process, and gives 24 kHz mono audio while it is
still computing.

The crate is provisional. [spec.md](spec.md) names Kokoro as the first
text-to-speech backend, and that has not been changed.

## Get the model

Nothing is downloaded for you. Fetch four files of one pinned revision (65 MB)
into a directory:

```bash
base=https://huggingface.co/gradium/phonon-31m-en/resolve/a924866d9e6e2ad91fc3c797d3ef28587f021026
mkdir -p phonon-31m-en && cd phonon-31m-en
for file in model.q8.gguf config.json tokenizer.json default-voice.safetensors; do
  curl -fLO "$base/$file"
done
```

`PhononTts::open` checks the SHA-256 of each file before it loads anything. If
one is missing or different, the error names the file, its address and the hash
it should have. Other files in the directory are ignored.

## Use it

```rust
use voco_tts_phonon::{PhononOptions, PhononTts};

let tts = PhononTts::open("phonon-31m-en", PhononOptions::default())?;
```

`PhononTts` is a `voco_core::Tts`:

- Each `TtsInput::Text` is spoken on its own, so send whole phrases or
  sentences, not single words.
- `Flush` is answered with `Done` once everything before it has been spoken.
- Text without a letter or digit that the model can read, such as an emoji,
  makes no sound.
- A phrase counts as heard once its last sample has played; the model gives no
  times for words. Silent text counts as heard with the next phrase, so at the
  very end of a turn it never does.
- The cancel token, `TtsInput::Cancel` and dropping the stream all end a run at
  once. The next run starts without waiting for the old one, unless three or
  more cancelled speeches are still stopping.
- A `TtsInput::Cancel` sent while 64 KiB or more of text waits to be spoken is
  not read until less is waiting. The token and dropping the stream always work.
- When the caller stops taking audio, the model pauses once its queues are full,
  which can be several seconds of audio ahead.
- `PhononOptions::temperature` (default 0.3) sets how freely the voice varies. Two
  readings of the same text sound alike but are not equal sample for sample.

## Build for AVX2

The model's fast kernels are chosen when the program is compiled, not when it
runs. On x86-64, build your program with:

```bash
RUSTFLAGS="-C target-cpu=x86-64-v3" cargo build --release
```

Such a program needs a CPU with AVX2 and crashes on one without it. A library
cannot set the flag for you. If it was missing,
`voco_tts_phonon::BUILT_WITHOUT_AVX2` is `true`, and your program can say so.
Other architectures need no flag. A debug build is far too slow to talk to.

## Threads

The model computes on one thread pool, shared by the whole process and as wide
as the machine. Set `RAYON_NUM_THREADS=2` before the process starts: two
threads are enough, and more gave less even times here. The pool is that of
`xn`, the tensor crate under `ptts`, which reads the same variable as
[rayon](https://docs.rs/rayon). So the setting also applies to everything in your
program that uses rayon, but setting the width of rayon's pool in code does not
change the threads of the model.

## Speed

Time to the first audio and to the last, for one sentence of 4.6 s of audio.
Middle of three runs of `real_model.rs` on 2026-12-23, on a cloud machine with
8 virtual CPUs (AMD EPYC 9R45). Other jobs ran on it at the same time, so take
these as rough:

| Build | `RAYON_NUM_THREADS` | First audio | All audio |
|---|---|---|---|
| `x86-64-v3` | 2 | 18 ms | 0.30 s |
| `x86-64-v3` | not set | 34 ms (19 to 109) | 0.38 s |
| plain x86-64 | 2 | 113 ms | 0.47 s |
| plain x86-64 | not set | 66 ms (65 to 93) | 0.52 s |

An earlier trial on a smaller and busier machine took 54 to 104 ms with the flag
and 360 to 450 ms without it. Not measured: a quiet machine, ARM, macOS,
Windows, and playback through a real device.

## Memory

In a stress run on Linux, with very long texts and more than a thousand
interruptions, the process stayed at about 570 to 750 MB and did not grow from
one interruption to the next. With `MALLOC_ARENA_MAX=2` set before it started,
which limits the memory pools of glibc, it stayed at about 360 to 385 MB.

## Check it with the real model

The usual tests need no model. One test speaks with it, and runs only when it is
told where the files are:

```bash
RAYON_NUM_THREADS=2 VOCO_PHONON_DIR=/path/to/phonon-31m-en \
  RUSTFLAGS="-C target-cpu=x86-64-v3" \
  cargo test --release -p voco-tts-phonon --test real_model -- --nocapture
```

## Licence and origin

- The weights, tokenizer and default voice are
  [Apache-2.0](https://huggingface.co/gradium/phonon-31m-en/blob/a924866d9e6e2ad91fc3c797d3ef28587f021026/LICENSE).
  The larger Phonon models are CC BY-NC; the pinned hashes keep them out.
- The model card asks users not to impersonate real people, not to deceive
  listeners about who is speaking, and not to clone a voice without consent, and
  to tell listeners that speech is synthetic where that matters to them.
- The card does not say what the model was trained on or who recorded the voice.
- It is not known whether the model reuses weights of Kyutai's Pocket TTS or its
  Mimi codec. The card says that Phonon builds on both, and no more. Those
  weights are [CC BY 4.0](https://huggingface.co/kyutai/pocket-tts), and their
  card has a "Prohibited use" section. [NOTICE](../NOTICE) credits Kyutai.
- The model runs on [`ptts`](https://crates.io/crates/ptts) 0.10.0
  (MIT OR Apache-2.0), in pure Rust. Its downloads, audio decoders, GPU backends
  and C code are behind features that are off, and a test fails if any crate in
  the workspace turns one on, for any target.
