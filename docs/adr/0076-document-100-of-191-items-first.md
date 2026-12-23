## PR #76 — 2026-12-16

Documented 100 of the 191 undocumented public items in one docs-only PR (about half), by crate and file, not the whole workspace: it stays a 20-30 minute review because it is only `///` lines. Rejected: all 191 in one PR (author's own: too long to check each claim against code); one PR per crate (author's own: more queue churn for the same lines).

`missing_docs` is not enabled. Rejected: turning it on in this PR, because it is a protected `[workspace.lints]` change and 91 items would still warn. Revisit: when the last items are documented; add `missing_docs = "warn"` under `[workspace.lints.rust]` with GP's OK.

The `docs/enhancements.md` entry now gives a measured count (91) from `RUSTFLAGS="-W missing_docs" cargo check --workspace --lib --bins` on the final commit, with the crates left. Rejected: keeping "about 120" (it was out of date) or removing the entry (the count is not zero). The count includes struct fields and enum variants and covers lib and bin targets only; all-targets adds test-file noise.

Doc text states what the code does, read from the code (for example `Encoder::encode` leaves the audio numbering unchanged on `LineTooLong`, from `encode.rs`; `voco_session_options.flags` must be 0, from `abi.rs`). Where an item's behaviour is a decision recorded elsewhere, the comment says what it does and leaves the reasoning to `docs/decisions/`.

Sources: `crates/voco-wire/src/encode.rs:48-76`, `crates/voco-capi/src/abi.rs:120-135`, `crates/voco-mid-anthropic/src/lib.rs:110-130`, `crates/voco-mid-openai-compat/src/lib.rs:92-112`, `crates/voco-agui/src/mapper.rs:100-175`, `docs/api-m3b-wire.md:14-16`; rustc `missing_docs` lint, https://doc.rust-lang.org/rustc/lints/listing/allowed-by-default.html#missing-docs
