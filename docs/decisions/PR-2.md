## PR #2 — 2026-12-15

Chosen: Apache-2.0 only, to match rcad-kernel and the Apache-based CLA, and for its patent grant (owner's call). A single-crate workspace with workspace lints that deny `unsafe_code` and, in clippy, `unwrap_used`, `expect_used` and `panic`. `deny.toml` allows MIT, Apache-2.0, BSD-2/3, ISC, Zlib and Unicode-3.0 from crates.io only. Rejected: MIT or MIT OR Apache-2.0, because the owner chose Apache-2.0 only (MIT can still be added later under the CLA). The CI cache action `Swatinem/rust-cache` is LGPL-3.0 but runs only as a CI step and is not linked into the code, so it is accepted and flagged. No automated CLA check yet: only the document is added, since CONTRIBUTING takes pull requests from collaborators only.

Sources: [PR #2](https://github.com/oakprow-labs/voco-rs/pull/2); [spec.md](../spec.md) section 9, question 1 (licence); `LICENSE`, `deny.toml`, `.github/workflows/ci.yml`.
