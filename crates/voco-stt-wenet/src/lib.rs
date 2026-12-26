//! Streaming English speech-to-text on the CPU, with WeNet's U2++ conformer for LibriSpeech.
//!
//! [`WenetStt`] is an [`Stt`](voco_core::Stt) stage. The model runs in pure Rust, on
//! [`rten`](https://github.com/robertknight/rten).
//!
//! # Temporary, and held back from releases
//!
//! WeNet is the temporary speech-to-text model of voco-rs, not the final pick. No release may
//! contain this crate until the licence of the model files is confirmed (they state none; CC BY
//! 4.0 is inferred) and the project owner's own test with a real microphone looks good. What that
//! means for the next release is in `docs/stt-wenet.md`.
//!
//! Write code against [`Stt`](voco_core::Stt) and name [`WenetStt`] only where the stage is made,
//! so that another model can take its place.
//!
//! # Use
//!
//! Get the files that [`WenetModel::files`] lists into one directory; this crate never downloads
//! them. Load the stage once and start a run for each utterance:
//!
//! ```no_run
//! use futures::StreamExt;
//! use futures::stream::BoxStream;
//! use voco_core::{AudioFrame, CancelToken, Error, Stt, SttEvent};
//! use voco_stt_wenet::{WenetModel, WenetOptions, WenetStt};
//!
//! async fn transcribe(speech: BoxStream<'static, AudioFrame>) -> Result<(), Error> {
//!     for file in WenetModel::default().files() {
//!         println!("{} from {}, SHA-256 {}", file.name, file.url, file.sha256);
//!     }
//!     let stt = WenetStt::load("models/wenet", WenetOptions::default())?;
//!     let mut events = stt.run(speech, CancelToken::new());
//!     while let Some(event) = events.next().await {
//!         match event?.kind {
//!             SttEvent::Partial { text, .. } => println!("... {text}"),
//!             SttEvent::Final { text, .. } => println!("{text}"),
//!             _ => {}
//!         }
//!     }
//!     Ok(())
//! }
//! ```
//!
//! End the audio stream when the speech ends, as a voice activity detector reports it: that is
//! what brings the final transcript. No silence is needed after the last word. Start the stream a
//! little before the speech, so that its first sound is not cut.
//!
//! Build with optimisation. A debug build of the model is many times slower than speech.
//!
//! # Limits
//!
//! The model knows only English read aloud in quiet rooms. It makes many errors in noise and
//! writes neither punctuation nor capitals, and its partials come every 640 ms.
//!
//! # Another model
//!
//! [`Fbank`] makes the features on its own, for any model that reads Kaldi's 80 log-mel bins.

mod chunker;
mod ctc;
mod fbank;
mod files;
mod network;
mod options;
mod run;
mod stt;
mod tokens;

pub use fbank::Fbank;
pub use files::{ModelFile, WenetModel};
pub use options::WenetOptions;
pub use stt::WenetStt;
