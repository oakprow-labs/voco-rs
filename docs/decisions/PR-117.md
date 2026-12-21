## PR #117 — 2026-12-20

Chosen: check the WebSocket client transport against a hand-rolled RFC 6455 server in the Python standard library (socket, hashlib, base64, struct). It shares no code with tokio-tungstenite, so a shared misreading of the protocol would now fail. The peer validates the Upgrade request, recomputes Sec-WebSocket-Accept from the RFC GUID and self-checks it against the RFC sample key. It also checks that frames are masked, FIN is set and length forms are minimal, and it sends fragmented and ping frames. The Rust tests assert hand-written events and lines taken from the wire format. The peer lives under tests/fixtures and spawns in its own process group, killed on drop, with a 25 s alarm. The tests skip when python3 is missing.

Rejected (the author's own alternatives, no source): a second Rust WebSocket crate as the independent peer, because it adds a dependency and could share a misreading; and a Python library such as `websockets`, because it needs a package install.

The peer found that the client sends no Close frame and does not answer a peer's Close (RFC 6455 section 5.5.1). Because of that, the row stays unchecked rather than verified. The finding is in docs/enhancements.md. A test that expects the Close frame is left for the PR that fixes it, since a committed failing or ignored test would hide the finding.

The host row (ws_client.py against WebSocketHost) is deferred to its own PR to keep this one reviewable.

Revisit: if the Close finding is fixed, add the Close-frame test to ws_stdlib_peer.rs and lift the client row to verified. Cheap to reverse, since it only adds test files and doc text.

Edit (2026-12-21): PR #124 makes the client send and answer Close frames.
