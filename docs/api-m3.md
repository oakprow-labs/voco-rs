# M3 API note: audio engine

Status: M3, test-author draft. Spec sections 3.1, 3.2, 6.1 and 7 give the data flow (device, ringbuf, resample to 16 kHz mono, playback buffer with a played-frame counter) and the crate name `voco-audio` (provisional); exact names and signatures are M3 work. Everything below is chosen in M3 unless marked "spec". voco-rs is unpublished, so each is cheap to rename. All enums and option structs are `#[non_exhaustive]`; option structs get `Default` plus `with_*` setters.

## Named by the spec

`voco-audio` crate (7), "playback buffer and played-frame counter" (3.1, 3.2), 16 kHz mono f32 input side (3.2), `Pause, Resume, Flush` on the playback buffer (3.1), capture frames dropped, never blocked (3.2), `cpal`, `rubato`, `ringbuf` (3.2, 6.1).

## Chosen in M3

| Item | Choice | Rejected alternative, and why |
|---|---|---|
| Crate | `voco-audio`, no dependency on `voco-core` yet; it moves `&[f32]` slices | Depending on `AudioFrame` now: pulls the pipeline types into the audio path before anything needs them. The engine-to-pipeline adapter comes with M7. |
| Device trait | `AudioDevice { fn config(&self) -> DeviceConfig; fn start(&mut self, output: OutputCallback, input: InputCallback) -> Result<(), AudioError> }`, `OutputCallback = Box<dyn FnMut(&mut [f32]) + Send>`, `InputCallback = Box<dyn FnMut(&[f32]) + Send>` | A pull trait (`read`/`write` methods): cpal is callback-driven, and a pull wrapper would hide the real-time constraint the tests must model. |
| Device config | `DeviceConfig { sample_rate: u32, buffer_frames: usize }`, mono f32 only, `Default` = 48000 and 480 (10 ms) | Channel count and sample formats: mono f32 is all section 3.2 uses; stereo downmix is the cpal backend's job. |
| Fake device | `FakeDevice` on a virtual clock: `new(DeviceConfig)`, `with_input_fn(FnMut(u64) -> f32)` (sample index to value), `with_recording()`, `advance(Duration)`, `now()`, `frames_played()`, `output()` | Real-time sleeping, or a pre-built input `Vec`: 10 minutes would take 10 minutes, or 115 MB. |
| Fake clock rule | Tick `k` fires when `k * period <= now` (`period = buffer_frames / sample_rate`) and renders the span `[k*period, (k+1)*period)`. `frames_played()` counts the audible frames of spans that have ended by `now`; padding is not audible. The fake marks the buffer with NaN before each output callback, counts frames the callback overwrote, and records NaN as 0.0 | Counting non-zero samples: a real zero sample would read as padding. |
| Playback buffer | `PlaybackBuffer`: cheap `Clone` handle (shared state), all methods `&self`. `new(capacity_frames) -> Result<_, AudioError>` (0 is `InvalidConfig`), `push(&[f32]) -> usize` (frames accepted, never blocks, the excess is dropped by the caller), `free()`, `len()`, `is_empty()`, `capacity()`, `render(&mut [f32]) -> usize` (frames taken from the buffer; the rest of `out` is silence), `played_frames() -> u64`, `underruns() -> u64`, `pause()`, `resume()`, `is_paused()`, `flush() -> usize` (frames dropped) | Separate producer and consumer types: `flush` is a producer-side control that the consumer must honour, so one handle is simpler; the lock-free internals (ringbuf, atomics) are the implementer's choice. |
| Counter | `played_frames()` counts frames handed to the speaker, silence padding excluded, and never goes down. It leads what the speaker has emitted by less than one device buffer. After `flush` it keeps its value; frames dropped by a flush are not counted; later frames continue from it. While paused, `render` returns 0 frames of silence and the counter stands still | Counting frames pushed: overstates what was heard after a barge-in, which breaks `PlayedUpTo`. |
| Underrun | One underrun per starvation episode: a `render` that returns fewer frames than asked while not paused and after a push since the last flush. Further short renders add nothing until a full render ends the episode. A buffer drained exactly is not an underrun; a buffer never fed, or flushed, is idle, not an underrun | Counting every short callback: one idle second would read as 100. |
| Flush | `flush()` empties the buffer and leaves the paused state as it was (M2 `FlushPlayback`); a second flush returns 0 | Resuming on flush: M2 sends `ResumePlayback` explicitly. |
| Resampler | `Resampler::new(from_hz, to_hz) -> Result<_, AudioError>` (0 Hz is `InvalidConfig`), `process(&mut self, &[f32]) -> Result<Vec<f32>, AudioError>`, `finish(&mut self) -> Result<Vec<f32>, AudioError>`. Mono. Equal rates pass the input through unchanged and with no delay. Otherwise streaming output lags by the filter delay, and `finish` returns the tail so that the total output is exactly `round(total_in * to / from)` (half rounds up) for any chunking of the input | Leaving the length to rubato's delay: a caller cannot predict lengths, and 48 to 16 kHz and back must keep the length. Rejected: exposing rubato types, so the backend stays replaceable (spec 6.1 names libsamplerate-rs as the alternative). |
| Engine | `AudioEngine::start(&mut impl AudioDevice, EngineConfig) -> Result<AudioEngine, AudioError>`, `playback() -> PlaybackBuffer`, `read_capture(&mut self, &mut [f32]) -> usize`, `capture_dropped() -> u64`, `CAPTURE_SAMPLE_RATE = 16_000` | The engine owning the device: the fake's virtual clock must be driven by the test, so the engine does not hold it. |
| Engine config | `EngineConfig { playback_capacity_frames, capture_capacity_frames }`, `Default` 48000 and 32000 | A 16000 default (1 s of capture): the fake fires a tick at exactly 1.000 s, so 1 s plus one device buffer needs headroom. 32000 holds 1 s plus at least one device buffer. |
| Capture | The input callback resamples device rate to 16 kHz and pushes into a bounded queue; when it is full the new frames are dropped and counted, never blocked (spec 3.2) | Growing the queue: unbounded memory when the consumer stalls. |
| Errors | `AudioError { InvalidConfig(String), Resample(String), Device(String) }`, `#[non_exhaustive]`, own type | Reusing `voco_core::Error`: its variants are about pipeline roles, and the crate has no core dependency. |

## Feature and dependencies

- Features: `cpal` (off by default) will hold the real backend, `CpalDevice`. It is not declared in this commit: the tests do not need it, and declaring an optional dependency adds `cpal` and its ALSA crates to `Cargo.lock`. The implementer adds the feature with the backend.
- On the authoring box `pkg-config --exists alsa` fails and `/usr/include/alsa` is absent (only the runtime `libasound.so.2` is installed), so `alsa-sys` cannot build and `cpal` stays off here. CI needs the ALSA development package (`libasound2-dev` on Debian and Ubuntu) to build with the feature.
- To add with the implementation (checked on crates.io, 2026-12-15): `rubato` 5.1.1, MIT OR Apache-2.0, https://crates.io/crates/rubato (rust-version 1.87); `ringbuf` 0.6.0, MIT OR Apache-2.0, https://crates.io/crates/ringbuf; `cpal` 0.18.2, Apache-2.0, https://crates.io/crates/cpal (rust-version 1.85, behind the feature). None is added in this commit.

## Acceptance (spec section 8, M3)

"Loopback recording shows no underruns over 10 minutes; counter matches samples played within one buffer" needs hardware. The tests run it on the fake device's virtual clock: 10 simulated minutes of capture, 48 kHz to 16 kHz and back, into the playback buffer; `underruns() == 0` at the end, and at every step `|played_frames() - device.frames_played()| <= buffer_frames`. A hardware run stays a manual check for the `cpal` backend.

## Test changes

- `barge_in_flush_keeps_the_counter_at_what_was_handed_to_the_speaker` (tests/engine.rs): the last `advance` went from 10 ms to 20 ms. The test asserted `device.frames_played() == playback.played_frames()` right after the tick that rendered the final 100 frames, but that span ends 10 ms later, and the fake clock rule says a span counts only once it has ended. The assertion is unchanged and still exact.
