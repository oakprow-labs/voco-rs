## PR #130 — 2026-12-22

Chosen: the WebSocket byte reader (`MessageReader`, crates/voco-adapter/src/websocket.rs) is sticky at the end. After a Close, the end of the stream or a transport error, every later read reports end-of-stream without polling the socket. This fixes a hang introduced with #128: `Reader::audio` (crates/voco-adapter/src/wire.rs) consumed the Close in `fill_buf`, and `read_exact` then polled the closed socket and stayed pending while the peer held TCP open.

Rejected (the author's own alternative): return an error from `Reader::audio` when `fill_buf` comes back empty. It fixes only that call site and leaves any later read able to poll an ended socket again.

Revisit: if a transport ever has to be read again after reporting its end; the `closed` check in `MessageReader::poll_read` is the place to change.
