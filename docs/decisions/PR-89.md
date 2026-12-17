## PR #89 — 2026-12-17

Chosen: the WebSocket transport is a `Launch`, `WebSocketLaunch { url, connect_timeout }` (`#[non_exhaustive]`, `new` plus setter). It sits behind `Channel` as a byte-stream bridge, so the stdio run code is reused unchanged.
- Each line is one text message without its newline.
- The samples of an `audio` line are one binary message directly after it. A frame of zero samples has no binary message.
- A close message or a closed stream is the end of output.
- `cancel` is a text message followed by a WebSocket close.
- A connection dropped without a close handshake is an error, because the output may be truncated. The turn still ends and never hangs.
- `MessageWriter` splits its flushed buffer at the first newline, because the run code writes exactly one message per flush (`crates/voco-adapter/src/websocket.rs:150`, `run.rs:172`).
- The message size limit is 2^26 bytes, a frame of 2^24 samples, the same maximum the stdio reader accepts.
- Dependency: `tokio-tungstenite` 0.30.0 (MIT), `default-features = false, features = ["connect"]`, so `ws://` only.

Rejected (author's own, no outside source):
- A second protocol path with its own framing, such as a length prefix on every binary message. The announcing line already carries the sample count, and a second path would need its own cancel, timeout and backpressure tests.
- Writing raw stream chunks as binary messages: a peer in another language could not tell lines from audio without re-parsing a byte stream.
- Treating a reset without a close handshake as a clean end: a crash would become a silently truncated turn.
- TLS (`rustls` or `native-tls`): a larger dependency tree and a licence review, so not part of this PR.
- An `AdapterOptions` field for the connect timeout: `Launch` has no options argument, and the timeout is a property of the connector.

Revisit: if a backend must be reached over `wss://`, add a TLS feature and a licence check (`Cargo.toml` features plus the `connect_async_tls_with_config` call in `websocket.rs`). If the owner decides spec question 12 or 17 differently, only `MessageReader` and `MessageWriter` change. Cheap to reverse while the format is provisional.

Provisional: `WebSocketLaunch`, the message mapping and the new dependency wait on GP.

Sources: docs/spec.md:204, :334 and :409 (M9a row, section 3.7, crate choice); https://crates.io/crates/tokio-tungstenite/0.30.0; docs/decisions/PR-37.md, PR-41.md, PR-42.md, PR-49.md, PR-57.md.

Edit (2026-12-17): the Windows CI run of `a_cancel_token_ends_the_audio_and_sends_cancel_within_100_ms` lost the `cancel` message. Chosen: when a `MessageReader` is dropped before the peer's Close frame has arrived, it hands its stream half to a background task that reads and discards messages until the peer's Close arrives or 250 ms pass, then drops the socket; the run's stream still ends at once, so the 100 ms cancel bound does not wait for it. Rejected: waiting for the peer's Close inside the cancel path (it would break the 100 ms bound and block on a peer that never answers), and a fixed sleep before dropping (wastes the bound when the peer answers fast). Cause, not reproduced on Windows: closing a TCP socket that holds unread inbound data sends RST on Windows, which can discard data the peer has not yet read, including the `cancel` written just before; Linux showed the weaker form (the peer's later writes and Close handshake failed, test `the_socket_stays_open_after_a_cancel_until_the_peer_closes_it`). Sources: RFC 6455 section 7.1.1 (the closing handshake: the server closes the TCP connection after the Close exchange) and section 7.1.2; Microsoft Winsock documentation on graceful shutdown and abortive close (https://learn.microsoft.com/en-us/windows/win32/winsock/graceful-shutdown-linger-options-and-socket-closure-2). Revisit: if 250 ms proves too short for a slow peer or too long for many cancels in flight, make the bound an option on `WebSocketLaunch` (`websocket.rs`, `DRAIN_BOUND`); cheap to reverse, no public API changes until then.
