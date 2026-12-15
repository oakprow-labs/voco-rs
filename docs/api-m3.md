# M3 API note: audio engine

Status: M3, implemented. Spec sections 3.1, 3.2, 6.1 and 7 give the data flow (device, ringbuf, resample to 16 kHz mono, playback buffer with a played-frame counter) and the crate name `voco-audio` (provisional); exact names and signatures are M3 work. Everything below is chosen in M3 unless marked "spec". voco-rs is unpublished, so each is cheap to rename. All enums and option structs are `#[non_exhaustive]`; option structs get `Default` plus `with_*` setters.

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
| Callback size | Both callbacks split their input into chunks of at most `buffer_frames` and resample each chunk into buffers reserved at `start` for that size, so they reuse the same memory whatever size the driver delivers (tested: the reserved buffers never move or grow; no test counts allocations yet, see enhancements.md). The resampled output is bit-identical to one `Resampler::process` over the same samples, and a full queue drops the same frames | Sizing the buffers to the largest callback seen: the first oversized callback allocates in the real-time thread. Resampling on the reader's side: moves work out of the callback but changes when capture frames count as dropped. |
| Errors | `AudioError { InvalidConfig(String), Resample(String), Device(String) }`, `#[non_exhaustive]`, own type | Reusing `voco_core::Error`: its variants are about pipeline roles, and the crate has no core dependency. |

## Feature and dependencies

- Features: `cpal` (off by default) will hold the real backend, `CpalDevice`. It is not declared in this commit: the tests do not need it, and declaring an optional dependency adds `cpal` and its ALSA crates to `Cargo.lock`. The implementer adds the feature with the backend.
- `CpalDevice` (feature `cpal`, `crates/voco-audio/src/cpal_device.rs`): `CpalDevice::new() -> Result<Self, AudioError>` opens the default output and input devices, `with_buffer_frames(usize)`, `stream_errors() -> u64`, and the `AudioDevice` trait. See "Real-device backend" below.
- On the authoring box `pkg-config --exists alsa` fails and `/usr/include/alsa` is absent (only the runtime `libasound.so.2` is installed), so `alsa-sys` cannot build and `cpal` stays off here. CI needs the ALSA development package (`libasound2-dev` on Debian and Ubuntu) to build with the feature.
- Implemented with no new dependencies; this departs from spec 3.2 and 6.1, which name `rubato` and `ringbuf`:
  - Resampler: our own polyphase windowed-sinc filter (8 zero crossings, at most 1024 phases), so the exact output-length rule above holds for any chunking. Rejected: `rubato`. The implementer's own estimate, not tested: fitting its fixed chunk sizes and filter delay to the exact-length rule would take a wrapper about as large as the filter. `rubato` was not tried.
    Revisit: if the filter's quality or its 1024-phase limit falls short on real rates, or `rubato` turns out to meet the length rule with a thin wrapper; swap the backend inside `Resampler` (`resample.rs`), and the public API and tests stay as they are. Cheap to reverse.
  - Playback buffer and capture queue: a `Mutex` around a ring, held only for a copy. Rejected for now: lock-free `ringbuf`. The implementer's own reading, from memory and not checked against its docs: its split producer and consumer halves do not fit one cloneable handle whose `flush` empties the buffer from the producer side. Risk: a `Mutex` in the real-time callback can block if the other side is preempted while holding it. Revisit with the `cpal` backend: replace the lock with an SPSC ring plus atomics inside `PlaybackBuffer` and the engine; the public API does not change.
  - `[profile.dev.package.voco-audio] opt-level = 3` in the root `Cargo.toml`, so the 10-minute virtual loopback test takes about 2 s in debug instead of about 51 s.
- Candidates checked on crates.io, 2026-12-15, for later: `rubato` 5.1.1, MIT OR Apache-2.0, https://crates.io/crates/rubato (rust-version 1.87); `ringbuf` 0.6.0, MIT OR Apache-2.0, https://crates.io/crates/ringbuf; `cpal` 0.18.2, Apache-2.0, https://crates.io/crates/cpal (rust-version 1.85, behind the feature). None is added in M3.

## Real-device backend

| Item | Choice | Rejected alternative, and why |
|---|---|---|
| Devices | The host's default output and default input device, at the output device's default sample rate. `config()` reports that rate and the requested buffer (default 480 frames); the buffer is passed as `BufferSize::Fixed`, clamped into the range the device reports, and left to the driver when the device reports none | Letting each side run at its own rate: `AudioDevice` has one `sample_rate`. If the input device cannot run at the output rate, `start` fails with `AudioError::Device`; resampling inside the backend is not done |
| Channels and format | Streams are opened as `f32` with the device's default channel count. Input frames are averaged to mono (chunks of 4096 frames, no allocation in the callback); output mono is copied to every channel | Mono-only streams: many devices refuse them. Taking one channel of the input: loses a microphone that sits on the second channel |
| Callback granularity | The callbacks are handed at most 4096 frames at a time, whatever size the driver delivers | Allocating a scratch buffer to the driver's size: a heap allocation in the real-time callback |
| Errors | Every cpal error becomes `AudioError::Device("<step>: <cause>")`; no default device is `Device` too. Errors after start (xrun, device change) only increment `stream_errors()` | A new `AudioError` variant, or logging: both widen the public surface for something a caller can already read from the counter |
| Lifecycle | `start` builds and plays both streams and keeps them in the device; a second `start` is `Device("device already started")`; dropping the device stops them | Restartable device: no caller needs it yet |

Tests that need no sound card run everywhere: the channel conversion, buffer clamping and error mapping are plain functions in `adapt.rs` with unit tests (compiled in every test run, with or without the feature). `tests/cpal.rs` opens the real default devices; with no device, or one that will not start, a test prints `skipping: ...` and returns early (no `#[ignore]`). CI runners have no audio device, so there these tests only exercise the skip path: the cpal code is compiled, linted and its helpers tested, and device behaviour is checked by hand.

### Manual hardware loopback check (macOS or Linux, with a speaker and a microphone)

1. `cargo test -p voco-audio --features cpal -- --nocapture`. A line starting `skipping:` means no device was usable; fix that first (System Settings, Sound; on macOS the terminal needs microphone permission).
2. Run a loopback of the engine on `CpalDevice`: start `AudioEngine` on `CpalDevice::new()`, read the capture queue with `read_capture`, resample 16 kHz back to the device rate and `push` it into `engine.playback()` for 10 minutes. Use headphones, or the microphone feeds the speaker.
3. Pass when, after 10 minutes: `playback.underruns() == 0`, `engine.capture_dropped() == 0`, `device.stream_errors() == 0`, and `playback.played_frames()` is within one `buffer_frames` of the frames the output callback was asked for (count them in a wrapper callback).
4. Repeat once with the default output switched to another device (for example Bluetooth headphones) to see the `stream_errors()` count move on a device change.

## Acceptance (spec section 8, M3)

"Loopback recording shows no underruns over 10 minutes; counter matches samples played within one buffer" needs hardware. The tests run it on the fake device's virtual clock: 10 simulated minutes of capture, 48 kHz to 16 kHz and back, into the playback buffer; `underruns() == 0` at the end, and at every step `|played_frames() - device.frames_played()| <= buffer_frames`. A hardware run stays a manual check for the `cpal` backend: see the steps above.

Update (2026-12-15): `tests/loopback.rs` adds 10-minute runs at 44.1 kHz with 512-frame buffers and at 48 kHz with 1024-frame buffers, polled at intervals that do not line up with the device period, and a stall at the exact queue boundary (no underrun) and one period past it (exactly one). The `loopback` example runs the check on either device. The hardware run is deferred to a validation day by GP's decision; [manual-validation.md](manual-validation.md) replaces the steps above.

## Test changes

- `barge_in_flush_keeps_the_counter_at_what_was_handed_to_the_speaker` (tests/engine.rs): the last `advance` went from 10 ms to 20 ms. The test asserted `device.frames_played() == playback.played_frames()` right after the tick that rendered the final 100 frames, but that span ends 10 ms later, and the fake clock rule says a span counts only once it has ended. The assertion is unchanged and still exact.

## Lock-free playback buffer and capture queue (follow-up to PR #7)

No new dependency and no `unsafe` (`unsafe_code = "forbid"`). `ring.rs` holds one bounded SPSC ring of `f32` samples stored as `AtomicU32` bit patterns, with two ever-growing `AtomicU64` indices (`head`, `tail`; a slot is `index % capacity`). The public API and the documented semantics above are unchanged.

| Part | Behaviour |
|---|---|
| `push` | Producer side: stores the samples, then publishes `tail` with `Release`. `PlaybackBuffer::push` takes a small `Mutex<()>` among producers only, so two clones pushing at once cannot interleave; `render` never takes it. The capture queue has one producer (the input callback) and takes no lock. |
| `render` / `read_capture` | Consumer side: reads `head..head+n`, then advances `head` with a compare-and-swap. If a `flush` moved `head` meanwhile, the swap fails, the copied samples are discarded and the read starts again, so `render` never returns or counts flushed frames. No lock, no allocation. |
| `flush` | One `fetch_max(head, tail)`, wait-free from any thread, not a request flag: the buffer is empty when `flush` returns, and the frames dropped are exactly `tail - old head`. Frames `render` took before the swap count as played, the rest as dropped; every accepted frame is either played, flushed or still queued. |
| `played_frames`, `underruns`, `pause`, `fed`, `starving` | Atomics. The underrun episode is one `swap(true)` on `starving`, so two threads cannot count it twice. |
| Ordering | `Release` on publishing an index, `Acquire` on reading it, `AcqRel` on the head swap. Indices never wrap in practice (64 bits), so a stale index cannot look current (no ABA). |

Residual race, accepted: a `flush` that overlaps a `render` can leave `starving` set by that render, so one later short render is not counted as a new episode. The counter and the dropped count stay exact.
