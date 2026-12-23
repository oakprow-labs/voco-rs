## PR #68 — 2026-12-16

Chose per-item rustdoc for voco-vad without the `missing_docs` lint. Rejected: turning `missing_docs` on now, because it needs a change to the protected `[workspace.lints]` or a per-crate lint table, which waits on GP; and leaving the api-m*.md notes as the only reference (the undocumented-items entry in docs/enhancements.md), because `cargo doc` and editors then show bare signatures.
Wording restates docs/api-m4.md and docs/api-m8a.md; earshot, Pipecat and Smart Turn are named only as sources, nothing is copied.
Revisit: when voco-audio and voco-testdata are documented; turn on `missing_docs` per crate (a `[lints.rust]` table or the workspace lint, GP's OK) so CI keeps the count at zero.

Sources: docs/api-m4.md:18-28 (Vad, endpointer, config defaults, stream end); docs/api-m8a.md:13-23 (model trait, defaults, validation, probability bands, decision); docs/enhancements.md "About 120 public items have no rustdoc".
