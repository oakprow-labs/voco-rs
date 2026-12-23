## PR #96 — 2026-12-19

M9a part 3: an out-of-process Mid. Chosen: `AdapterMid` reuses `run::run` with look-ahead on, and the existing handshake, reply timeout, cancel and read-ahead code, so the three adapters differ only in their message builders and decoder; the three `start` bodies were folded into one private `probe::<T>`. Rejected (author's own): a separate runner for Mid, which would duplicate the cancel and timeout code. Source: docs/api-m9a.md, the "an out-of-process Mid" open point.

Wire additions are provisional: `user_text` (with `text_kind`), `user_audio`, `interrupted`, `tool_result`, `cancel` with `spec_id`. Revisit: if the wire document names these differently; the names are in `crates/voco-adapter/src/wire.rs` and the sample child, and renaming is one pass over both.

`AdapterMid` is not `#[non_exhaustive]`, matching `AdapterStt` and `AdapterTts` (private fields, one constructor). Revisit: if a public field is ever added.
