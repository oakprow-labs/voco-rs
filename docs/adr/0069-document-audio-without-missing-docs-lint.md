## PR #69 — 2026-12-16

Documented the public items of `voco-audio` in rustdoc, taking each item's wording from `docs/api-m3.md` and the code's behaviour; docs only. Rejected: enabling `#![warn(missing_docs)]` or a workspace lint now, because `[workspace.lints]` is protected and the check passes by hand with `RUSTDOCFLAGS="-W missing_docs"` (author's own choice). Rejected: documenting `cpal_device.rs` blind, since it cannot be built here (no ALSA headers), so its docs wait for a CI-checked pass (author's own).

Revisit: turn on `missing_docs` for `voco-audio` once GP approves a lint change; `[workspace.lints]` in the root `Cargo.toml` or a `#![warn(missing_docs)]` in `lib.rs`; cheap to reverse.

Sources: [docs/api-m3.md:18-22](https://github.com/oakprow-labs/voco-rs/blob/5141683/docs/api-m3.md#L18-L22) (playback buffer, counter, underrun, flush, resampler rows), [docs/api-m3.md:35](https://github.com/oakprow-labs/voco-rs/blob/5141683/docs/api-m3.md#L35) (resampler limits), [docs/api-m3.md:77-79](https://github.com/oakprow-labs/voco-rs/blob/5141683/docs/api-m3.md#L77-L79) (flush and underrun atomics), [docs/api-m7.md:22](https://github.com/oakprow-labs/voco-rs/blob/5141683/docs/api-m7.md#L22) (far-end tap), and the code in crates/voco-audio/src/{device,engine,error,fake,playback,resample}.rs.
