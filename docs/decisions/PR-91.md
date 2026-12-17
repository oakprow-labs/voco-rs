## PR #91 — 2026-12-17

Chosen: the bit-for-bit fingerprint test of #88 runs only on Linux (`#[cfg(target_os = "linux")]` on the test and its helper), where its hashes were recorded.

Rejected: recording one hash per platform (author's own): it would pin each platform's libm rounding, which says nothing about this change, and needs a CI run per platform to record. Also rejected: loosening it to a tolerance, which would stop it proving "unchanged bits"; the reference-comparison tests already cover accuracy on every platform.

Revisit: if the table path's bits need guarding on Windows and macOS, compute the expected output in the test from the formula in f64 and compare to a stated tolerance; `crates/voco-audio/tests/resampler.rs`; cheap.

Sources: CI run for #89 and #90 on windows-latest (the test failed with different hashes); crates/voco-audio/tests/resampler.rs.
