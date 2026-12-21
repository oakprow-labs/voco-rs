## PR #124 — 2026-12-21

Chosen: a `MessageWriter` dropped before `poll_shutdown` has finished closes its sink in a background task, bounded by the existing 250 ms `DRAIN_BOUND`. This sends Close, or the queued reply to the peer's Close (RFC 6455 sections [5.5.1](https://www.rfc-editor.org/rfc/rfc6455#section-5.5.1) and [7.1.2](https://www.rfc-editor.org/rfc/rfc6455#section-7.1.2)). One place covers the probe, errors, aborted tasks, a dropped stream and the host, and no caller waits any longer. A Close the client starts carries no status code; a reply echoes the peer's code.

Rejected (the author's own alternatives, no source): calling `shutdown` before each drop in `run.rs`, because an aborted writer task never reaches it and it adds a wait to the close paths; and flushing the reply from the reader, because the reader holds only the stream half.

Revisit: if a backend needs a status code on a Close the client starts (1000, or 1002 and 1009 after an error), or needs the reply before the stream is next polled, send an explicit Close frame or have the read task signal the writer, in `crates/voco-adapter/src/websocket.rs`. Cheap to reverse; no public API change.
