## PR #97 — 2026-12-19
Chose `WebSocketHost::{stt,tts,mid}`, one constructor per role taking the backend by value. The host binds, accepts, bounds connections (admitted iff open < `max_connections`, otherwise TCP closed before the upgrade), and reuses MessageReader/MessageWriter, voco_wire::Encoder and the stdio message set. Source: crates/voco-adapter/src/host.rs, websocket.rs; docs/api-m9a.md "Hosting a backend over WebSocket".
- Rejected a role enum with one `host()`: the trait fixes the role at compile time (the author's own).
- Rejected taking an accepted `TcpStream`: every caller would rewrite the accept loop and limit (the author's own).
- Rejected passing the cancel on as `TtsInput::Cancel` or `MidInput::Cancel`: the peer ends the run after any cancel, and waiting for a stuck backend to read it has no bound. The token plus drop is the whole effect (the author's own).
- Rejected a bounded input channel: a cancel queued behind a full channel would exceed 100 ms.
- Rejected an HTTP 503 for over-limit connections: more code, same client behaviour (the author's own).
Revisit: if a backend needs the Cancel input, deliver it before setting the token, with a bounded wait, in `read_inputs` and `connection` in host.rs. If hosted-run errors must reach the caller, add an error callback to `HostOptions` (additive).

