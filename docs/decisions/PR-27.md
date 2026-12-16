## PR #27 — 2026-12-15

FLAC decoding with `claxon` 0.4.3 (Apache-2.0, pure Rust, no runtime dependencies; RUSTSEC-2018-0004 patched from 0.4.1), so LibriSpeech's FLAC files can be pinned byte for byte as upstream ships them (orchestrator's decision, provisional). Only 16-bit mono is accepted, like the WAV reader; a stream that ends short of the sample count in its stream info is an error. Rejected: `symphonia` and its FLAC bundle (0.6.1, MPL-2.0 on https://crates.io/crates/symphonia and https://crates.io/crates/symphonia-bundle-flac, refused by the licence rule); a decoder of our own (FLAC needs LPC and fixed predictors and Rice residuals, several hundred lines; not "clearly small", author's own estimate); transcoding to WAV in a fetch step, as M4a had chosen (the pinned file would be ours, not upstream's, and could not be checked against the upstream archive).

Revisit: if `claxon` gets an advisory or stops building, or 24-bit or stereo FLAC is needed; swap the body of `crates/voco-testdata/src/flac.rs`, nothing else calls the crate. Cheap to reverse.

Sources: https://crates.io/crates/claxon (0.4.3, Apache-2.0, 2020-08-09), https://github.com/ruuda/claxon/blob/master/license (Apache-2.0), https://github.com/rustsec/advisory-db/blob/main/crates/claxon/RUSTSEC-2018-0004.md, FLAC format https://xiph.org/flac/format.html (for the test encoder's verbatim frames).
