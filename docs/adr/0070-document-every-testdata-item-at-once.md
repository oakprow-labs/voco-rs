## PR #70 — 2026-12-16

- Document every public item of `voco-testdata` in one PR, crate by crate (voco-vad is #68, voco-audio #69). Rejected: documenting only the items named in the milestone, which would leave the public surface half documented (author's own).
- No `missing_docs` lint yet. Rejected: turning it on now, because that is a change to the protected `[workspace.lints]` and would fail the other crates until their docs land. The check was run once with `RUSTDOCFLAGS='-W missing_docs'` and not committed.
  Revisit: when #68, #69 and this PR have all merged and the remaining crates are documented; add `missing_docs = "warn"` under `[workspace.lints.rust]` with GP's OK.
- The `docs/enhancements.md` count of undocumented public items is not updated here; it is left for one follow-up after all three docs PRs merge. Rejected: editing it per PR, which would conflict between the three.
- Doc claims describe existing behaviour only, checked against the code and `docs/api-m4a.md`; no behaviour changed.

Sources: crates/voco-testdata/src/synth.rs:19-30, crates/voco-testdata/src/http.rs:343-376, crates/voco-testdata/src/store.rs (ensure, ensure_all, load), docs/api-m4a.md (M4b update: retries, idle timeout, Retry-After, archive members), Cargo book on rustdoc lints: https://doc.rust-lang.org/rustdoc/lints.html#missing_docs
