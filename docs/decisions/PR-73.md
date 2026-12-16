## PR #73 — 2026-12-16

Chose to document variants and variant fields, not only the top-level items. Rejected: documenting only structs, enums and functions (the author's own option), because `missing_docs` also flags variants and their fields and we want a clean run on these five files.

Chose to describe each `Mark` and `LatencyRow` by the span it measures, copied from `LatencyRow::span`, so the docs cannot drift from the code. Rejected: prose descriptions of the stages (the author's own option), which would restate the spec and could go stale.

Chose not to add `#![warn(missing_docs)]` to `lib.rs`; that is a lint change and waits until all of voco-core is documented. Rejected: enabling it in this PR, because it would turn the still-open #68, #71 and #72 items into warnings.

Revisit: enable `missing_docs` in `[workspace.lints]` once every crate is documented; GP's OK is needed (protected file), and the change is one line in the root `Cargo.toml`.

Sources:
- crates/voco-core/src/latency.rs:92-170 (`Mark`, `LatencyRow`, `LatencyRow::span`)
- crates/voco-core/src/fakes.rs:13-14 (TTS constants used in the `ScriptedTts` docs)
- Rust API guidelines on documentation: https://rust-lang.github.io/api-guidelines/documentation.html
