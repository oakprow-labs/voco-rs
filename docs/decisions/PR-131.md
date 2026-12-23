## PR #131 — 2026-12-22

Chosen: the 0.2.0 release docs are corrected from the freeze checks before the release lands. docs/known-limits.md gets its own 0.2.0 section and holds only what a user of the crates can meet, and every confirmed bug or limit not fixed in its own PR is recorded in docs/enhancements.md with source "0.2.0 freeze checks". Rejected: leaving the 0.2.0 limits in CHANGELOG.md only, which is not where the release step copies them from ([known-limits.md](../known-limits.md)).

Chosen: ADP-1, ADP-2, ws-1, ws-2 and audio-vad-1 are not listed as limits, because their fixes land in their own PRs before this one. Rejected: listing them and removing the entries afterwards. Revisit: one of those fixes does not land before this PR; add its entry to docs/enhancements.md, and to docs/known-limits.md if a user can meet it.

Chosen: the `read_flac` frame and allocation gaps are listed as known limits although `voco-testdata` is test support, because its public documentation promises 16-bit mono and samples in -1.0..=1.0 ([flac.rs](../../crates/voco-testdata/src/flac.rs)). Rejected (author's own alternative): recording them in enhancements.md only. Revisit: `read_flac` checks each frame and caps what it decodes; drop the bullet and both enhancement entries.

Findings D5, D7 and D10 are in protected files and are left unchanged. The call-site changes of PR #65 are recorded in [test-changes.md](../test-changes.md).
