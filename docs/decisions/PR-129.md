## PR #129 — 2026-12-22

`SonoraAec::push_far_end` and `SonoraAec::process` refuse a frame holding a NaN or infinite sample with the existing `AecError::Backend("sample N is not finite")`, as `EarshotVad` refuses one (crates/voco-vad/src/earshot_vad.rs:45), and leave the canceller and `out` untouched. Without this, one NaN near-end sample made every later output frame non-finite until `reset` (freeze finding audio-vad-1; crates/voco-aec/src/sonora.rs).

Rejected: treating the bad samples as silence (hides a broken audio path behind `Ok`); a `NonFiniteSample` variant like `VadError`'s (a new public name); checking only the near end (a non-finite far end did no visible harm, but that rests on `sonora` internals). The alternatives are the author's own.

Revisit: if a caller needs to tell a bad frame from a backend failure without reading the text, add a `NonFiniteSample { index }` variant to `AecError` (it is `#[non_exhaustive]`) and return it from `check_finite` in crates/voco-aec/src/sonora.rs; a caller matching on `Backend` for this case would have to change.
