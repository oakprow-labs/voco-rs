## PR #72 — 2026-12-16

Chosen: document the speculation, duplex and overlap modules as rustdoc, stating units and comparison operators exactly as the code does: speculation times are `Duration`, overlap times are `u64` milliseconds; `min_silence`, `min_end_of_turn_p` and `min_stable_words` use `>=`, `max_speech_duration` and `max_edit_distance` use `<=`. `max_retries` is documented as the cap on speculations started per turn including the first, since that is what the code counts, even though the name suggests restarts only. Rejected (author's own): renaming `max_retries`, which is a public name change and not a docs task; leaving the operators unstated, which hides the boundary behaviour tests rely on.

Chosen: no new test for a comment-only change; the doc build with no warnings checks the intra-doc links. Rejected (author's own): a test that scans the source for undocumented items, which would be code outside the three files this task may edit; a `missing_docs` lint, which waits until all three parts and #68, #70, #71 are in.

Chosen: leave docs/enhancements.md unchanged here; its count update follows after part 3 and #68, #70, #71 land. Rejected (author's own): editing the count now, which conflicts with those open PRs.

Revisit: if `Speculator`, `Conversation` or `OverlapClassifier::classify` change behaviour, update their docs in the same PR; docs-only and cheap to change. Turn on `missing_docs` for voco-core once part 3 lands (lib.rs, one line).

Sources: crates/voco-core/src/speculation.rs:8-455, duplex.rs:17-376, overlap.rs:1-218 on gpullela/dev 8559870; [PR-31](PR-31.md) (M8 overlap defaults, units), [PR-33](PR-33.md) (M8b speculation defaults, normalisation, `stable_prefix_len` in bytes, `wasted_tokens`), [PR-64](PR-64.md) (last-wins); spec sections 3.4 and 3.6 (https://github.com/oakprow-labs/voco-rs/blob/gpullela/dev/docs/spec.md).
