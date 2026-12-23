## PR #100 — 2026-12-19

Split a `TtsInput::Text` delta on the parent side into several `text` lines, each at most `MAX_LINE_BYTES` before the newline (counting `<=`). Split points fall on whole characters by JSON-escaped width. All pieces carry the event's `turn_id` and `seq`. Only child-process channels are split; `WebSocketLaunch` is not, as its limit is 2^26 bytes (docs/api-m9a.md "Hosting", and `tests/host.rs`, `a_text_line_over_the_one_mib_child_limit_is_accepted`). Sources: docs/enhancements.md option 1 (now removed), crates/voco-adapter/src/wire.rs `text_lines`, src/run.rs `write_loop`, and the limit in `voco_wire::MAX_LINE_BYTES` (crates/voco-wire/src/lib.rs:20).

Rejected: renumbering the pieces' `seq`, which would collide with the next event's seq and the flush's `done` seq (the author's own); splitting on every transport, which changes the WebSocket path and the existing host test (the author's own); documenting the parent's lines as unlimited (the enhancement's other option), since the child's own limit would reject them.

Revisit: if a child needs a distinct `seq` per piece, or Mid lines need the same treatment; change `text_lines` or add a renumbering counter in `run.rs` (cheap, internal).
