## PR #79 — 2026-12-16

- Replace the enhancements entry "91 public items have no rustdoc" with "No lint keeps the public API documented", rather than deleting it. The rustdoc gap is closed (the missing_docs check on ec31c4e finds only the `voco-mcp` binary's crate doc), but the limit that let it open, no `missing_docs` lint, remains. Rejected: deleting the entry outright, which would drop the only record of that limit (author's own).
- Recommend `missing_docs = "warn"` in `[workspace.lints.rust]` over a per-crate `#![warn(missing_docs)]`: one place, and CI's `clippy -D warnings` makes it an error. Not applied here, because `[workspace.lints]` is protected.
  Revisit: when GP decides Q60; the change is one line in the root Cargo.toml (or one attribute per library crate) and is cheap to reverse.

Sources: check log of `RUSTFLAGS="-W missing_docs" cargo check --workspace --lib --bins` on ec31c4e (1 warning, crates/voco-mcp/src/main.rs:1); rustc missing_docs lint: https://doc.rust-lang.org/rustc/lints/listing/allowed-by-default.html#missing-docs; PRs #68-#73, #76-#78.
