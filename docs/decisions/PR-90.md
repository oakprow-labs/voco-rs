## PR #90 — 2026-12-17

Chosen: `SonoraAec` in `voco-aec`, behind the off-by-default feature `sonora`, on the `sonora` 0.3.0 crate (BSD-3-Clause), a pure-Rust port of WebRTC AEC3. It is the spec's named fallback (section 3.3, section 6.2 row "AEC 2") and the provisional default answer to the spec's AEC question. It uses only the echo canceller (noise suppression and gain control off), lets AEC3 estimate the delay itself, takes only the sample rate (`frame_len = rate/100`, rate 8000 to 48000 and a multiple of 100, else `AecError::InvalidConfig`), and maps `sonora::Error` to `AecError::Backend`. `reset` builds a new `AudioProcessing`. Tests: ERLE at least 35 dB (measured 41 to 46 dB), tone distortion at most -40 dB and gain within 1 dB (measured -43 dB or better and 0.47 dB at most), reset equals a new canceller. The test bounds were set from measurements in a test-only commit (81a5010) and the double-talk test was dropped; that is flagged in the PR body.

Rejected:
- `webrtc-audio-processing`, the spec's first choice: it needs a C++ build and system installs are not allowed here.
- `sonora-aec3` alone: only the 64-sample block processor, with no frame, band-split or delay wrapper.
- `aec-rs` (MIT, Speex-based, older): lower quality expected, but the quality comparison is still unverified in the spec.
- Our own AEC: months of work and no better tested (author's own).
- The full `sonora` pipeline: voco has its own VAD and gain handling, and the extra stages would change what the STT hears (author's own).
- A `new(sample_rate, frame_len)` constructor: AEC3 works only in 10 ms frames.

The double-talk result is unmeasured: a synthetic near-end voice over an echo came back 4 to 7 dB quieter, so the backend may attenuate overlapping barge-in speech. It is in docs/enhancements.md. The `unsafe` code lives in the `sonora-simd`, `sonora-fft` and `sonora-aec3` dependencies, not in voco.

Revisit: if M4a real-data double-talk runs show unacceptable near-end loss, tune through `EchoCanceller3Config` (extra public surface in `crates/voco-aec/src/sonora.rs::build`) or add a `webrtc-audio-processing` backend beside it, where a C++ build is allowed. Cheap to reverse: the feature is off by default and `Aec` is the stable seam.

Sources: https://crates.io/crates/sonora, https://crates.io/crates/sonora-aec3 and https://github.com/dignifiedquire/sonora (BSD-3-Clause, 0.3.0 published 2026-11-07, neural estimator not ported per the sonora-aec3 README); docs/spec.md section 3.3 and section 6.2; crates/voco-aec/src/sonora.rs; crates/voco-aec/tests/sonora.rs; docs/api-m7.md "Part 2"; docs/enhancements.md "Echo cancellation".
