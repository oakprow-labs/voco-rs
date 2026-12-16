# Known limits

Limits a release ships with, for its release notes. The release step copies the
section of the release it builds into the changelog and the release
description. Smaller limits that no milestone covers are in
[enhancements.md](enhancements.md).

## Known limits for 0.1.0

- **VAD training data is undocumented.** 0.1.0 detects speech with the
  `earshot` 2.0.0 backend, whose weights do not say what data they were trained
  on. GP decided on 2026-12-15 to ship on it, with this stated in the release
  notes, until our own VAD replaces it. The path to that is
  [enhancement 4B](enhancements.md#4b-an-open-vad-model-trained-on-data-we-disclose):
  an open model trained on datasets we disclose.
- **The VAD scores frames with NaN or infinite samples without an error.**
  `EarshotVad::process` returns `Ok` with a score in 0.0 to 1.0 for a frame
  that contains NaN or ±infinity: earshot reads NaN as a zero sample and clamps
  ±infinity to full scale, so a corrupt frame gets an ordinary-looking score.
  Callers should pass finite samples. We are looking into a fix. Details in
  [api-m4.md](api-m4.md).
- **The VAD scores loud white noise as speech for a moment.** earshot scores
  white noise at amplitude 0.1 (a linear fraction of full scale) as speech for
  about 144 ms ([earshot issue #9](https://github.com/pykeio/earshot/issues/9)),
  so a burst of hiss can start a short false turn. The M4 acceptance test for
  this case, `earshot_reports_no_speech_in_the_hiss_clip` in
  `crates/voco-vad/tests/acceptance.rs`, is `#[ignore]`d with that reason until
  earshot is improved or replaced; see [decisions/PR-23.md](decisions/PR-23.md).
- **The `cpal` device backend is not yet validated on hardware.** `CpalDevice`
  sits behind the `cpal` feature, off by default, and is experimental. M3's
  acceptance check ("loopback recording shows no underruns over 10 minutes;
  counter matches samples played within one buffer") passes on the fake device
  only. The check on real devices is deferred to a validation day (GP,
  2026-12-15), proposed for 2026-12-22; its steps are in
  [manual-validation.md](manual-validation.md).
