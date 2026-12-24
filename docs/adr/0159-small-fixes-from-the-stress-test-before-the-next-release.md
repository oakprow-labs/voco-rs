# 159. Small fixes from the stress test before the next release

Status: accepted, 2026-12-24.

## Context

The stress test before the release after 0.2.0 found small faults in the Phonon backend, `voco`, `voco-mic-test`, `voco-fetch` and the check script of the C interface. It also found places where the docs promise more than the code does. The most serious one is echo cancellation with a speaker and a microphone on two clocks.

## Decision

- **A Phonon model file has to be a regular file, or a link to one.** `PhononTts::open` looks at the type before it hashes the file, so a pipe or a device is refused at once. `voco-stt-wenet` needs no change: it compares the size first, and a pipe or a device has size 0.
- **`voco` refuses recordings below 8000 Hz.** The check is where a recording is converted to the rate of the device, so it holds for WAV, FLAC and `voco bench` alike. 8000 Hz itself is accepted. It is the lowest of the common rates in [api-m3.md](../api-m3.md).
- **`voco-fetch` asks for every clip, also after one that failed.** It names each failure at once and ends with exit code 1. `Store::ensure_all` still stops at the first error, as its docs say. The licences of all datasets are still checked before anything is fetched.
- **`voco-mic-test` and `voco-fetch` end with exit code 1 when their output is closed.** They used to panic.
- **The check script of the C interface asks `cargo metadata` for the target folder.** This also covers a folder set in a cargo config file.
- **Two clocks: a warning in the docs, no code.** `SonoraAec`, `FullDuplexEngine` and `CpalDevice` say that the speaker and the microphone should be one device or share a clock. The figures and the options are in [enhancements.md](../enhancements.md), "Echo cancellation".
- **The other limits are documented and not changed:** the range of delays of `SonoraAec`, a `Cancel` behind 64 KiB of text for Phonon, and the late times of a WeNet final.

## Rejected

- Pinning the size of each Phonon file, as `voco-stt-wenet` does: it would also refuse a huge wrong file faster, but such a file is refused correctly today, only slowly.
- A lower limit in `Resampler` instead of `voco` (author's own): it is a general part, and others may have a use for low rates.
- Moving the AMI dataset to the end of the manifest: the other clips would come first, but one busy server would still hide the clips after it.
- Making `Store::ensure_all` go on after an error (author's own): it would change what a public function promises, and its callers in the tests want the first error.
- Skipping the other clips of a server that has failed once (author's own): it would be quicker without a network, but the busy server often answers the next request.
- `${CARGO_TARGET_DIR:-$root/target}` in the check script: shorter, but it misses a folder set in a cargo config file.
- Correcting the clocks now, by resampling one side: it has not been built or tried, and development is frozen before the release.
- The `has_clock_drift` setting of `sonora`: it changed nothing at 50 and 100 ppm.
- Subtracting a fixed delay from the times of a WeNet final: the delay varies by several tenths of a second.

## Consequences

- A recording below 8000 Hz that `voco` used to take is now refused. Convert it first.
- Without a network, `voco-fetch` tries all 33 clips and waits at least 93 s for each, so a whole run takes about 50 minutes or more. It used to stop after the first clip. Each failure is printed at once.
- With two separate audio devices, full duplex on speakers stays unreliable until the clocks are corrected.
- The check script of the C interface has no test of its own for `CARGO_TARGET_DIR`; it was checked by hand.
- Revisit: someone uses full duplex on two devices, or the hardware check shows that such pairs are common; work out the difference of the clocks and resample one side before the canceller, in `crates/voco-engine/src/microphone.rs`. Not cheap: it needs a measure of both clocks and new tests.
- Revisit: someone has speakers with more than 500 ms of delay; raise `delay.num_filters` in `crates/voco-aec/src/sonora.rs`. Cheap to change, but its CPU cost has to be measured.
- Revisit: someone needs recordings below 8000 Hz; lower `LOWEST_RATE` in `crates/voco-cli/src/run.rs`. Cheap to change.
- Revisit: the long run of `voco-fetch` without a network gets in the way; skip the other clips of a server that cannot be reached at all, in `crates/voco-testdata/src/bin/voco-fetch.rs`. Cheap to change.

## Sources

- [Sample Rate Offset Compensated Acoustic Echo Cancellation for Multi-Device Scenarios](https://arxiv.org/html/2507.05399v1), which simulates offsets up to 150 ppm
- [sonora-aec3 0.3.0, config.rs](https://docs.rs/crate/sonora-aec3/0.3.0/source/src/config.rs): five delay filters
- [sonora 0.3.0, config.rs](https://docs.rs/crate/sonora/0.3.0/source/src/config.rs): internal rate of 32 kHz
- [xn 0.2.16, threadpool.rs](https://docs.rs/crate/xn/0.2.16/source/src/threadpool.rs) and [utils.rs](https://docs.rs/crate/xn/0.2.16/source/src/utils.rs)
- [cargo metadata](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html)
- [ADR 0143](0143-wenet-for-first-speech-to-text.md), [ADR 0152](0152-build-the-voco-stages-from-flags-and-variables.md), [api-m3.md](../api-m3.md), [api-m7.md](../api-m7.md)
