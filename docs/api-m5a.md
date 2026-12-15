# M5a API note, part 1: the MCP server (voco-mcp)

Status: M5a part 1. Spec section 8 row M5a asks for "an MCP server exposing voice sessions (start, send text, stream events, cancel) using rmcp"; its acceptance check is a script that drives a session through the server (initialize, start session, text in, events out, cancel) against the fake backends, with cancel stopping audio within 100 ms. AG-UI events and the framework adapters (LangGraph, OpenAI Agents SDK, Vercel AI SDK) are later parts. The tool names, result fields and error codes are a provisional wire surface, like the wire format of [api-m3b-wire.md](api-m3b-wire.md); voco-rs is unpublished, so each is cheap to rename.

## Named by the spec

rmcp; the four operations start, send text, stream events, cancel; the fake backends; cancel as an explicit message (section 3, MCP stdio transport); the stdio transport (newline-delimited JSON-RPC).

## Chosen in M5a part 1

| Item | Choice | Rejected alternative, and why |
|---|---|---|
| Crate | `voco-mcp`, library plus a `voco-mcp` binary serving stdio with the fakes | Putting it in `voco-adapter` (spec section 7): that crate is the provisional M9a adapter protocol, a different wire. A `voco-agent` crate for MCP, AG-UI and adapters together: the adapters pull in framework-specific code and belong in their own crates |
| Server | `McpServer::new(Arc<dyn Mid>, Arc<dyn Tts>, ServerOptions) -> Result<Self, ServeError>`, `McpServer::with_fakes(ServerOptions)` (`EchoMid`, `ScriptedTts`), `async fn serve(self, reader, writer) -> Result<(), ServeError>`, returning when the client closes the stream, after cancelling every session (spec section 3: a dropped connection is the backstop that ends the session) | Exposing rmcp's `ServiceExt::serve` only: callers would depend on rmcp's types and version. A `VocoMcpServer` name: repeats the crate name |
| Backends | A text Mid (`takes_text` and `emits_text`) and a text-to-audio Tts; anything else is `ServeError::Unsupported` at `new` | Audio-in Mids: MCP tool calls carry text, and there is no audio input path yet |
| Options | `ServerOptions { max_sessions: 8, realtime_playback: true }`, `#[non_exhaustive]`, `Default` plus setters | Pacing taken from a clock trait: no engine yet; one bool covers tests and the binary |
| Tools | `start_session {}`, `send_text {session_id, text}`, `stream_events {session_id, cursor = 0}`, `cancel {session_id}`; snake_case | Dotted names (`session.start`): accepted by the MCP name rules but rendered awkwardly by some clients; a single `session` tool with an `action` field: weaker schemas for the model |
| Results | Structured content (also sent as JSON text): `{session_id}`; `{session_id, turn_id}`; `{events, next_cursor, state}`; `{session_id, cancelled_turn, state}` with `cancelled_turn` null when no turn ran | Plain text results: a model or script must parse prose |
| Events | Each event is the M3b wire object (`{"v":1,"stage":"mid"|"tts",...}`), Mid and Tts output in the order recorded; audio is a reference (`{id, sample_rate, samples}`), samples are not sent over MCP | A new MCP-only event shape: two formats for the same events |
| Streaming | Pull with a cursor: `stream_events` returns the events from `cursor` and `next_cursor`; `cursor == len` is empty, `cursor > len` is the error `cursor_out_of_range` | MCP progress notifications or resource subscriptions: many clients do not surface them to the model; a long-poll `wait` argument can be added later without breaking callers (see enhancements) |
| States | `idle`, `responding`, `cancelled` | Exposing `TurnState`: an MCP session has no user speech yet, so `UserSpeaking` and `Speculating` would never show |
| Cancel | Cancels the session: the running turn's token is cancelled, its task aborted and both stage gates (`TurnGate`) closed under the session lock, so no event is recorded after `cancel` returns; the session takes no more text, its events stay readable; a second cancel succeeds with `cancelled_turn: null` | Cancelling only the turn and keeping the session: can be added as an optional `turn_id` argument without breaking callers. Removing the session: a client could not read the events up to the cancel |
| Errors | Tool errors are results with `isError: true` and `{error, message}`; codes `unknown_session`, `session_cancelled`, `turn_in_progress`, `empty_text`, `session_limit`, `cursor_out_of_range`. Missing or mistyped arguments are rmcp's own tool error (`isError`, text message) | JSON-RPC errors: MCP clients often hide them from the model |
| Limit | `max_sessions` counts live (not cancelled) sessions; `start_session` succeeds while `live < max_sessions` and fails at `live == max_sessions` | Counting cancelled sessions too: a client could never free a slot |
| Busy | `send_text` while a turn runs is `turn_in_progress`; the running turn is not touched | Barge-in by text (cancel and replace): M7's interruption rules, not a session tool's |
| Ids | Session ids `s0`, `s1` ... per server; turn ids from `TurnId(0)` per session | UUIDs: rmcp's `server` feature brings `uuid` anyway, but counters keep tests and logs readable; a stdio server has one client |
| Pacing | With `realtime_playback`, each TTS audio frame holds the turn for its duration (samples / rate) before the next output is read, standing in for the speaker | Recording every event at once: "cancel stops audio" could not be tested |
| Mid error | An `Err` from the Mid stream is recorded as a Mid `error` event (wire `{"type":"error","message":...}`) and ends the turn; the session returns to `idle` | A separate `error` field in `stream_events`: a second place to look |
| Lost turn | A turn whose task ends without finishing, such as a backend that panics, records a Mid `error` event with the message `the turn stopped unexpectedly` and the session returns to `idle`; a guard dropped with the task does this, so a cancel (which already ended the turn) records nothing | Leaving the session `responding` until cancel: one panic would hold a session slot and refuse all text. Returning to `idle` with no event: the client would see a turn with no `done` and no reason |

## Dependencies

- `rmcp` 3.14.0, Apache-2.0, https://crates.io/crates/rmcp, repository https://github.com/modelcontextprotocol/rust-sdk (its LICENSE: new code Apache-2.0, older contributions may remain MIT). Pinned `=3.14.0` with `default-features = false, features = ["server", "macros", "transport-io"]`; `chrono` (in the defaults) is left out.
- `serde` 1.0.230 and `serde_json` 1.0.157 (MIT OR Apache-2.0) and `tokio` 1.54.2 (MIT), already in the workspace.

## Not in part 1

AG-UI events, the framework adapters, audio input over MCP, delivery of audio samples, and the HTTP transport.
