//! Text-to-speech with the [Phonon 31m](https://huggingface.co/gradium/phonon-31m-en) English
//! model, on the CPU.
//!
//! ```no_run
//! use voco_tts_phonon::{PhononOptions, PhononTts};
//!
//! let tts = PhononTts::open("phonon-31m-en", PhononOptions::default())?;
//! # Ok::<(), voco_core::Error>(())
//! ```
//!
//! [`PhononTts`] is a [`voco_core::Tts`]. Three things are up to the program that uses it;
//! [docs/tts-phonon.md] has the details:
//!
//! - **The model files.** Nothing is downloaded. The directory must hold `model.q8.gguf`,
//!   `config.json`, `tokenizer.json` and `default-voice.safetensors` from one pinned revision
//!   of the model; an error from [`PhononTts::open`] gives the address of each.
//! - **CPU flags.** The model's fast kernels are chosen when the program is compiled. On x86-64
//!   build a release with `RUSTFLAGS="-C target-cpu=x86-64-v3"`; without it the first audio
//!   comes several times later. [`BUILT_WITHOUT_AVX2`] says that the flag was missing.
//! - **Threads.** The model uses one thread pool per process, as wide as the machine unless
//!   `RAYON_NUM_THREADS` was set before the process started.
//!
//! [docs/tts-phonon.md]: https://github.com/oakprow-labs/voco-rs/blob/main/docs/tts-phonon.md

mod engine;
mod files;
mod model;
mod options;
mod phrase;
mod run;
mod speeches;
mod tts;

pub use options::PhononOptions;
pub use tts::PhononTts;

/// Whether this is a build for x86-64 without AVX2, which speaks much later than it could.
///
/// Always `false` on other architectures. It cannot tell whether the CPU has AVX2.
pub const BUILT_WITHOUT_AVX2: bool =
    cfg!(all(target_arch = "x86_64", not(target_feature = "avx2")));
