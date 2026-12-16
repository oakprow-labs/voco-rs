## PR #78 — 2026-12-16

- Document every public item of `voco-aec`, `voco-adapter` and `voco-mcp` with rustdoc, saying the defaults, the error cases and the frame and line framing, each checked against the code and `docs/api-m7.md`, `docs/api-m9a.md`, `docs/api-m5a.md`. Rejected: documenting only the items the milestone names, which would leave the public surface half documented (author's own).
- The four `pub use` lines of `voco-aec` carry no `///`. Rejected: a doc comment on each re-export, because rustdoc merges it into the re-exported item's own page (author's own); the crate-level `//!` links all four instead.
- No `missing_docs` lint yet. Rejected: turning it on now, because that edits the protected `[workspace.lints]`. The check was run once with `RUSTDOCFLAGS='-D warnings -W missing_docs'` over the three crates and reported nothing; it is not committed.
  Revisit: turn on `missing_docs = "warn"` under `[workspace.lints.rust]` once every crate is documented, with GP's OK.
- The `docs/enhancements.md` entry "About 120 public items have no rustdoc" is not edited here (#76 edits that file). It is removed in a follow-up once #76 and this PR have landed.
- Doc claims describe existing behaviour only; no behaviour, name or dependency changed. `voco-mcp/src/main.rs` (a binary) is skipped.

Sources: crates/voco-aec/src/reframe.rs:57-86 (push), crates/voco-adapter/src/run.rs:103-135 and 470-480 (timeouts), crates/voco-adapter/src/run.rs:86-92 (reap), crates/voco-mcp/src/server.rs (start_session limit, serve), crates/voco-mcp/src/session.rs (drive_tts pacing), docs/api-m7.md, docs/api-m9a.md (Timeout), docs/api-m5a.md, rustdoc lints: https://doc.rust-lang.org/rustdoc/lints.html#missing_docs
