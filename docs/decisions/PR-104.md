## PR #104 — 2026-12-20

**Chosen.** For a child process (a `Channel` with `line_limited`, the same condition that turns on the `text` split), a `user_text`, `interrupted` or `tool_result` line over `MAX_LINE_BYTES` fails the run on the parent side, before anything is written. The error is `adapter: a <type> message of <len> bytes is over the limit of 1048576 bytes a child reads`. The limit counts bytes before the newline, so exactly `MAX_LINE_BYTES` is sent and one byte more fails. A WebSocket connection is not limited, as for the `text` split. The writer task sends one internal note (`Note::TooLong`) and stops. The stream fails with it, which stops and reaps the child as for any adapter error. `Outgoing` gains a private field `unsplittable: Option<&'static str>` set only for these three types in `mid_message`. There is no public API change. The solved entry is removed from docs/enhancements.md.

**Rejected.**
- Splitting the text into several messages. A Mid would see several inputs where the producer sent one, and each type needs its own rule for what a piece means. A `tool_result` has an id, and an `interrupted` has `heard_text` that a Mid reads as a whole. This option is listed in docs/enhancements.md, and the reasoning is that entry's own.
- Leaving it (today's behaviour). The child's reader rejects the line with its own error after the line was written, which names neither the type nor the limit. This option is listed in docs/enhancements.md.
- Checking in `mid_message`, in `stages.rs`. It does not know whether the connection is line limited, so a WebSocket run would fail on a line its peer accepts. The author's own reasoning; no source.
- A new `voco_core::Error` variant. It would change the core crate's public enum for one crate. Rejected the same way as the existing "Errors" row of docs/api-m9a.md.

**Revisit:** if a Mid needs a user text or tool output over 1 MiB, split it with a continuation field in the messages. The change is cheap to reverse: it touches `crates/voco-adapter/src/stages.rs` and `run.rs` and adds a field to the wire messages (provisional, owner question 12).

**Sources.**
- docs/enhancements.md, the removed entry "Out-of-process adapter: a long Mid input line is not split", from PR #100 and api-m9a.md.
- docs/api-m9a.md line 9 (the child's line limit, counted before the newline) and line 42 (the text split; the WebSocket message limit is 2^26).
- crates/voco-adapter/src/run.rs:340 for the check and `Note::TooLong` in `Running::next`.
- crates/voco-adapter/src/launch.rs:19 and :40 for `line_limited`.
- crates/voco-adapter/src/websocket.rs:76 for `unlimited()`.