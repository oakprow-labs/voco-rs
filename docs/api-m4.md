# M4 API note: VAD and silence endpointing

Status: M4, implemented; ships in 0.1.0 on the `earshot` backend. Spec sections 3.3, 6.2 and 7 name the roles (`SpeechStarted`, `SpeechStopped`, "VAD trait + Silero (ort) and earshot backends", "synchronous frame processors", silence endpointing as strategy 1) and the crate name `voco-vad` (provisional). Exact names and signatures are M4 work. Everything below is chosen in M4 unless marked "spec". voco-rs is unpublished, so each is cheap to rename. Enums and option structs are `#[non_exhaustive]`; option structs get `Default` plus `with_*` setters.

## Scope of this PR

The `Vad` trait, the silence endpointer and one pure-Rust backend, `earshot`. Silero through `ort` is not in this PR: spec 6.2 flags its licence (repository LICENSE and the GitHub API say MIT, the README badge says CC BY-NC 4.0) and 6.2 marks `ort` as a pre-release. That is the part of the M4 acceptance ("Silero licence question closed") that this PR left open. GP decided on 2026-12-15 to ship 0.1.0 on earshot and to bring Silero in only later, behind a feature, once `ort` 2.0 is stable; the earshot training-data caveat is in [known-limits.md](known-limits.md). Rejected: shipping Silero behind a feature flag now, because a feature flag does not settle whether the weights may be used commercially.

## Named by the spec

`voco-vad` crate (7), `Vad` as a synchronous frame processor (7), `SpeechStarted` and `SpeechStopped` from VAD (3.3), `earshot` as a pure-Rust backend (3.3, 6.2), silence endpointing as a hold time over VAD stop (3.3 strategy 1).

## Chosen in M4

| Item | Choice | Rejected alternative, and why |
|---|---|---|
| Crate | `voco-vad`, no dependency on `voco-core`; it moves `&[f32]` slices (same reason as `voco-audio` in M3) | Using `AudioFrame`: it owns a `Vec` per frame, which costs an allocation on the audio thread pool, and ties VAD to the pipeline types. |
| Trait | `Vad { fn sample_rate(&self) -> u32; fn frame_len(&self) -> usize; fn process(&mut self, frame: &[f32]) -> Result<f32, VadError>; fn reset(&mut self); }`. `process` takes exactly `frame_len()` samples and returns the speech probability in 0.0 to 1.0. Object safe | `fn process(..) -> bool`: loses the score, which the hybrid endpointer (3.3) and the M8 classifier need. A `supported_rates()` list: a backend instance is built for one rate, so the rate is a constructor argument and `sample_rate()` reports it. |
| Frame size | A backend states one `frame_len()`; any other length is `VadError::InvalidFrameLength { expected, got }` and the state is unchanged | Accepting any length and buffering inside the backend: hides latency, and the caller (the audio engine) already chunks. The endpointer is where a stream of frames is timed. |
| Errors | `VadError { InvalidFrameLength { expected, got }, NonFiniteSample { index }, UnsupportedSampleRate(u32), InvalidConfig(String), Backend(String) }`, `#[non_exhaustive]`, own type | Reusing `voco_core::Error` or `AudioError`: neither fits, and the crate has no core dependency. |
| Backend | `EarshotVad::new(sample_rate: u32) -> Result<EarshotVad, VadError>`. Earshot 2.0.0 works on 256-sample frames (16 ms) at 16 kHz only, so `new(16000)` is `Ok` with `frame_len() == 256`, and every other rate, 8000 included, is `UnsupportedSampleRate` | A resampling wrapper to accept 8 kHz: the audio engine already delivers 16 kHz (3.2), so a second resampler here has no caller. An energy-based backend as well: the spec names one pure-Rust fallback, and earshot is it. |
| Event | `VadEvent { SpeechStarted { at: Duration }, SpeechStopped { at: Duration } }`. `at` is stream time: for a start, the start of the first voiced frame of the run; for a stop, the start of the silent run (the end of the last voiced frame). Stream time counts from the first frame pushed (or the last `reset`), as samples over rate, so it is exact | Stamping the event with the time it was confirmed: that is later by the hold time, and a consumer that cuts audio at the event would clip the start of speech. Sample indices instead of `Duration`: callers at other rates would have to convert. |
| Endpointer | `Endpointer<V: Vad>`: `new(vad: V, config: EndpointerConfig) -> Result<Self, VadError>`, `push(&mut self, frame: &[f32]) -> Result<Option<VadEvent>, VadError>`, `finish(&mut self) -> Result<Option<VadEvent>, VadError>`, `is_speaking() -> bool`, `reset(&mut self)` | A boxed `dyn Vad` field: a vtable call per frame for no gain; `Box<dyn Vad>` still works because the trait is object safe and `Box<V>` can implement it later. A `Stream` adapter: it would pull in `futures` and the traits are sync (spec 7). |
| Config | `EndpointerConfig`: `Default`, `with_threshold(f32)`, `with_min_speech(Duration)`, `with_min_silence(Duration)` and the getters. Defaults: threshold 0.5, min speech 96 ms, min silence 320 ms. A frame is voiced when its score is `>= threshold`. `new` rejects a threshold that is NaN or outside 0.0 to 1.0 with `InvalidConfig` | Frame counts in the config: they would change meaning with the backend's frame length. Defaults are a starting point; the 0.6 s hold of spec 3.3 is the end-of-turn hold, a later layer on top of `SpeechStopped`, so the VAD stop uses a shorter silence. Revisit when M4's clip set measures them. |
| Durations to frames | A duration of `d` needs `ceil(d / frame_duration)` whole frames, and at least 1. The run must be at least that long: exactly `n` frames counts (`>=`), `n - 1` does not | `>` for the comparison: the minimum would be unreachable at exact multiples, and a configured 96 ms with 16 ms frames would need 7 frames. |
| Start rule | `SpeechStarted` is emitted on the frame that completes `min_speech` consecutive voiced frames. A shorter voiced run is discarded without any event; an unvoiced frame resets the run | Letting short gaps bridge a start run: the bridging is the stop side's job; at the start it would delay every clean start. |
| Stop rule | After a start, `SpeechStopped` is emitted on the frame that completes `min_silence` consecutive unvoiced frames. A shorter silent run is bridged: speech continues and no event comes out | Emitting the stop on the first unvoiced frame and a start again after the gap: it would chop every pause between words. |
| Stream end | `finish` emits `SpeechStopped` if speech is open, with `at` the end of the last voiced frame (the end of the stream when speech ran to the last frame, the start of an unfinished silent run otherwise), and nothing otherwise (a pending start run is dropped). It leaves the endpointer reset | Dropping the open speech at the end: a clip that ends mid-speech would never report its stop. |
| Reset | `reset` clears the run counters, the stream clock and the backend (`Vad::reset`) | Keeping the clock: stream time would not match the new audio. |

## Non-finite samples

`EarshotVad::process` refuses a frame that contains NaN or ±infinity with `VadError::NonFiniteSample { index }`, where `index` is the first such sample. The length check comes first, so a frame of the wrong length gets `InvalidFrameLength` whatever it holds. The refusal happens before earshot sees the frame, so the detector state is unchanged, and `Endpointer::push` passes the error on without counting the frame. Finite extremes (`f32::MAX`, `f32::MIN`, subnormals, `-0.0`) are accepted.

## Dependencies

`earshot` 2.0.0, MIT OR Apache-2.0, https://crates.io/crates/earshot (checked on crates.io 2026-12-15; rust-version 1.95; repository https://github.com/pykeio/earshot). Default features include `runtime-detection`, which uses `std` and SIMD detection; no `unsafe` of ours. Nothing else is added.

## Tests

Endpointer tests use a test-local `Vad` that scores a frame by its RMS, fed tones, noise and silence generated in the test, at 8 kHz and 16 kHz and with frame lengths of 10 ms. Earshot's score on a synthetic tone is not a stable fact, so the earshot tests pin down what is: the rates and frame lengths it accepts and rejects, a silent frame scoring below the threshold, scores staying in 0.0 to 1.0, and `reset`. How well earshot separates real speech from noise is the M4 clip-set check, not a unit test.
