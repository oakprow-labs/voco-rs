# 142. Run the Phonon model with the ptts crate

Status: proposed, 2026-12-23.

## Context

`voco-tts-phonon` has its run loop and no model. It now speaks with the real
model, through the [`ptts`](https://crates.io/crates/ptts/0.10.0) crate. It is
provisional until the project owner accepts the dependency and the backend.
[ADR 0141](0141-phonon-instead-of-kokoro-for-first-tts.md)
says why Phonon.

## Decision

- **`ptts` =0.10.0, exactly.** It is the
  [model authors' runtime](https://github.com/gradium-ai/xn-ptts), in Rust, MIT OR
  Apache-2.0. Pinned because it moves fast: 0.4.0 to 0.10.0 in about two months.
- **Default features off, only `hf`** (the tokenizer). `hub` would download,
  `audio` adds decoders, `kai` compiles C and assembly
  ([features](https://docs.rs/crate/ptts/0.10.0/features)). Cargo turns a feature
  on for the whole build if one crate asks for it, so `tests/features.rs` reads
  `cargo tree` over the workspace, for all targets.
- **The program sets the CPU flag.** `xn`, the tensor crate under `ptts`, picks
  its kernels with
  [`cfg(target_feature)`](https://docs.rs/crate/xn/0.2.16/source/src/quantized/k_quants.rs),
  and a library cannot set the flag for its users. We document
  `target-cpu=x86-64-v3` and export `BUILT_WITHOUT_AVX2`.
- **The thread count is left to `RAYON_NUM_THREADS`.**
- **`open` speaks one word to nobody,** so a model that cannot run fails there and
  the first reply is not slower than the others.
- **A text of which `ptts` leaves nothing is silent.** `ptts` refuses such a text,
  so the engine first applies the
  [same clean-up](https://docs.rs/crate/ptts/0.10.0/source/src/preprocess.rs) and
  answers with a speech without audio if no letter or digit is left. Of all
  characters that Unicode counts as letters or digits, the 121 that `ptts` refuses
  on their own are caught by this.
- **One voice, no option for others.** The model's own default voice is covered by
  its licence file.
- **The real model is tested on request** (`VOCO_PHONON_DIR`), by form and not
  against stored audio, because two readings of one text are not equal sample for
  sample. Times are printed, not asserted.

## Rejected

- ONNX Runtime or sherpa-onnx, which add a native library; and our own port of the
  model, which is far more code to keep.
- A comment in `Cargo.toml` to guard the features, which nobody would see break.
- Refusing to open without AVX2: a plain build still speaks, only later.
- A CPU flag in the repository's `.cargo/config.toml`, which would change every
  build here and nothing for users.
- [`xn::set_num_threads`](https://docs.rs/crate/xn/0.2.16/source/src/utils.rs),
  which sets an environment variable while other threads may read it; that is
  [not sound](https://doc.rust-lang.org/std/env/fn.set_var.html), and the thread
  pool belongs to the whole process.
- Opening a little faster and paying for it in the first reply.
- A list of the symbols `ptts` refuses (author's own), which would go stale with
  the next release.
- Recognising the error by its text (author's own), because its type covers other
  mistakes too.
- For now, [gradium/phonon-voices](https://huggingface.co/gradium/phonon-voices),
  tagged Apache-2.0 but without a licence file or a word on who recorded them.
- Fetching the 65 MB of model files in every CI run.

## Consequences

- A build without AVX2 speaks much later
  ([enhancements.md](../enhancements.md), "Phonon: fast only when the program is
  built for AVX2"; measurements in [tts-phonon.md](../tts-phonon.md)).
- Revisit: `xn` chooses kernels at run time; drop `BUILT_WITHOUT_AVX2` and the
  flag ([lib.rs](../../crates/voco-tts-phonon/src/lib.rs)).
- Revisit: a new `ptts` release;
  [model.rs](../../crates/voco-tts-phonon/src/model.rs) is the only file that uses
  it, and [features.rs](../../crates/voco-tts-phonon/tests/features.rs) must be
  read again.

## Sources

[ptts 0.10.0](https://crates.io/crates/ptts/0.10.0),
[xn-ptts](https://github.com/gradium-ai/xn-ptts),
[ptts features](https://docs.rs/crate/ptts/0.10.0/features),
[ptts preprocess.rs](https://docs.rs/crate/ptts/0.10.0/source/src/preprocess.rs),
[xn k_quants.rs](https://docs.rs/crate/xn/0.2.16/source/src/quantized/k_quants.rs),
[xn utils.rs](https://docs.rs/crate/xn/0.2.16/source/src/utils.rs),
[std::env::set_var](https://doc.rust-lang.org/std/env/fn.set_var.html),
[gradium/phonon-voices](https://huggingface.co/gradium/phonon-voices);
[tts-phonon.md](../tts-phonon.md).
