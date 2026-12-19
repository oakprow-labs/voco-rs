# M5a API note: the MCP server (voco-mcp) and AG-UI events (voco-agui)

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
| Tools | `start_session {}`, `send_text {session_id, text}`, `stream_events {session_id, cursor = 0, wait_ms = 0}`, `cancel {session_id}`; snake_case | Dotted names (`session.start`): accepted by the MCP name rules but rendered awkwardly by some clients; a single `session` tool with an `action` field: weaker schemas for the model |
| Results | Structured content (also sent as JSON text): `{session_id}`; `{session_id, turn_id}`; `{events, next_cursor, state}`; `{session_id, cancelled_turn, state}` with `cancelled_turn` null when no turn ran | Plain text results: a model or script must parse prose |
| Events | Each event is the M3b wire object (`{"v":1,"stage":"mid"|"tts",...}`), Mid and Tts output in the order recorded; audio is a reference (`{id, sample_rate, samples}`), samples are not sent over MCP | A new MCP-only event shape: two formats for the same events |
| Streaming | Pull with a cursor: `stream_events` returns the events from `cursor` and `next_cursor`; `cursor == len` is empty, `cursor > len` is the error `cursor_out_of_range`. An optional `wait_ms` (M5a follow-up) long-polls: while no event is at or after `cursor` and the state is `responding`, the call waits until an event is recorded, the turn ends, the session is cancelled (also by the server closing) or `wait_ms` passes, and then returns the page as usual; at the timeout (now ≥ start + `wait_ms`, never before) the page is empty. Absent or 0 returns at once, as before; `wait_ms` above 30 000 is clamped to 30 000, not refused, so a waiting call stays well inside the MCP TypeScript SDK's 60 s default request timeout. A waiting call holds no session lock, so `cancel` and other calls go through | MCP progress notifications or resource subscriptions: many clients do not surface them to the model. A wait argument in seconds: too coarse for a turn's first event. Refusing `wait_ms` over the cap: a client cannot know the cap, and a shorter wait is still a correct answer |
| States | `idle`, `responding`, `cancelled` | Exposing `TurnState`: an MCP session has no user speech yet, so `UserSpeaking` and `Speculating` would never show |
| Cancel | Cancels the session: the running turn's token is cancelled, its task aborted and both stage gates (`TurnGate`) closed under the session lock, so no event is recorded after `cancel` returns; the session takes no more text, its events stay readable until a read reaches their end (see Limit); a second cancel succeeds with `cancelled_turn: null` | Cancelling only the turn and keeping the session: can be added as an optional `turn_id` argument without breaking callers. Removing the session: a client could not read the events up to the cancel |
| Errors | Tool errors are results with `isError: true` and `{error, message}`; codes `unknown_session`, `session_cancelled`, `turn_in_progress`, `empty_text`, `session_limit`, `cursor_out_of_range`. Missing or mistyped arguments are rmcp's own tool error (`isError`, text message) | JSON-RPC errors: MCP clients often hide them from the model |
| Limit | `max_sessions` counts live (not cancelled) sessions; `start_session` succeeds while `live < max_sessions` and fails at `live == max_sessions`. A cancelled session is removed by the `stream_events` read whose cursor equals the number of events (that read still returns its empty page); a session cancelled before any event goes on the first read at cursor 0. Later calls on it are `unknown_session`. A cancelled session not yet read to its end, or read only partway, stays, so a server that cancels sessions and never reads them to the end still keeps them until it exits | Counting cancelled sessions too: a client could never free a slot |
| Busy | `send_text` while a turn runs is `turn_in_progress`; the running turn is not touched | Barge-in by text (cancel and replace): M7's interruption rules, not a session tool's |
| Ids | Session ids `s0`, `s1` ... per server; turn ids from `TurnId(0)` per session | UUIDs: rmcp's `server` feature brings `uuid` anyway, but counters keep tests and logs readable; a stdio server has one client |
| Pacing | With `realtime_playback`, each TTS audio frame holds the turn for its duration (samples / rate) before the next output is read, standing in for the speaker | Recording every event at once: "cancel stops audio" could not be tested |
| Mid error | An `Err` from the Mid stream is recorded as a Mid `error` event (wire `{"type":"error","message":...}`) and ends the turn; the session returns to `idle` | A separate `error` field in `stream_events`: a second place to look |
| Overlong event (0.1.0 freeze fix) | A Mid event whose wire line is over `voco_wire::MAX_LINE_BYTES` (1 MiB) cannot be encoded; it is replaced by a Mid `error` event at the next seq whose message names its seq, its length and the limit, and the turn ends as for a Mid error. Tts lines carry audio separately and stay far under the limit | Leaving the event out: before this fix the turn ended with no `done` and no reason. Recording it unencoded: every other event in the log is a wire line, and the bindings read the same lines |
| Mid event at seq `u64::MAX` | No seq above `u64::MAX` exists, so a Mid event there other than `done` or `error` is replaced by one Mid `error` event at `u64::MAX` ("mid event seqs are used up"), and an overlong `done` or `error` there by one `error` event at `u64::MAX` ("could not be sent"). The turn ends; seqs stay strictly increasing and nothing overflows, in debug builds too. Unreachable in practice: a producer would have to emit 2^64 - 1 events in one turn | Wire format and public API unchanged |
| Lost turn | A turn whose task ends without finishing, such as a backend that panics, records a Mid `error` event with the message `the turn stopped unexpectedly` and the session returns to `idle`; a guard dropped with the task does this, so a cancel (which already ended the turn) records nothing | Leaving the session `responding` until cancel: one panic would hold a session slot and refuse all text. Returning to `idle` with no event: the client would see a turn with no `done` and no reason |

## Dependencies

- `rmcp` 3.14.0, Apache-2.0, https://crates.io/crates/rmcp, repository https://github.com/modelcontextprotocol/rust-sdk (its LICENSE: new code Apache-2.0, older contributions may remain MIT). Pinned `=3.14.0` with `default-features = false, features = ["server", "macros", "transport-io"]`; `chrono` (in the defaults) is left out.
- `serde` 1.0.230 and `serde_json` 1.0.157 (MIT OR Apache-2.0) and `tokio` 1.54.2 (MIT), already in the workspace.

## Not in part 1

AG-UI events, the framework adapters, audio input over MCP, delivery of audio samples, and the HTTP transport.

## Part 2: AG-UI events (voco-agui)

Status: M5a part 2. Spec section 8 row M5a asks for "AG-UI events mapped from the event bus", with the acceptance check "AG-UI event stream for one turn including an interruption validates against AG-UI's published event types". The mapping, the type names and the ids below are a provisional public interface; voco-rs is unpublished, so each is cheap to rename. Reference: the AG-UI 1.0 specification (https://docs.ag-ui.com, sources in the repository https://github.com/ag-ui-protocol/ag-ui under `docs/spec/1.0/` and the generated schema `sdks/typescript/packages/core/src/generated/schemas.ts`, read 2026-12-15 at commit e1a053f; MIT). Read as reference only; nothing is copied.

### Named by the spec

AG-UI; the event bus as the source; one turn with an interruption as the acceptance case.

### Chosen in M5a part 2

| Item | Choice | Rejected alternative, and why |
|---|---|---|
| Crate | `voco-agui`, depending on `voco-core` and `serde` (derive) only; `serde_json` is a dev-dependency | A module of `voco-mcp`: an AG-UI consumer (usually HTTP with server-sent events) would pull in rmcp and tokio. Inside `voco-wire`: that crate is voco's own versioned format, not a third-party protocol |
| Types | `AguiEvent` (`#[non_exhaustive]` enum, `Serialize` and `Deserialize`, tag `type` in SCREAMING_SNAKE_CASE, fields camelCase), `RunOutcome { Success, Cancelled }`, `TextRole { Assistant }`, `TokenUsage { input_tokens, output_tokens, total_tokens }` (all `Option<u64>`) | A `serde_json::Value` per event: no types for callers to match on. Hand-written JSON as in `voco-wire`: AG-UI is plain camelCase JSON that serde derives exactly, and `serde` is already in the workspace |
| Mapper | `AguiMapper::new(thread_id)`, `start_turn(TurnId)`, `mid(&Event<MidOutput>)`, `tts(&Event<TtsOutput>)`, `finish_turn(TurnId)`, `cancel_turn(TurnId)`, each returning `Vec<AguiEvent>` in emission order | A stream adapter over the bus: the bus is not one stream (Mid and Tts run side by side, cancel comes from the caller), so a push mapper fits every driver. `AguiEncoder`: it keeps run state, it does not only encode |
| Run | One voco turn is one AG-UI run; one mapper is one AG-UI stream and thread. `runId` is `turn-<n>`, `threadId` is the caller's (for MCP, the session id) | One run per session: a run cannot be cancelled and continued, so an interruption would end the whole session's run |
| Run start | `RUN_STARTED` on `start_turn` or on the first event of a turn not seen before, so it always comes first | Requiring `start_turn`: an event before it would have no run to belong to |
| Text | Mid `text_delta` opens `TEXT_MESSAGE_START` (`messageId` `turn-<n>-text`, `role` `assistant`) on its first non-empty delta, then `TEXT_MESSAGE_CONTENT` with the delta unchanged; an empty delta emits nothing (AG-UI's events page: `delta` must be non-empty) | Sending empty deltas: the schema accepts them but the prose forbids them. `TEXT_MESSAGE_CHUNK`: consumers must expand it anyway, and the explicit triple is easier to check |
| Mid done | Closes the message (`TEXT_MESSAGE_END`); the run stays open until Tts `done` too (either order), then `RUN_FINISHED` with outcome `success` | `RUN_FINISHED` at Mid `done`: the agent is still speaking, and a barge-in during playback could no longer be reported as a cancelled run |
| Text-only turns | `finish_turn` ends the run as `success`, closing an open message first | A "speech" option on the mapper: one call covers it, and the driver knows when its turn ends |
| Usage | Mid `done` usage goes on `RUN_FINISHED` (`success` or `cancelled`) as one entry `{inputTokens, outputTokens, totalTokens}`; all-zero usage is left out, since voco's `Usage::default()` means "not reported" and AG-UI forbids a zero for a count with no data; `totalTokens` is left out if the sum overflows | Always sending usage: the fakes would report zeros as data |
| Cancel | `cancel_turn` (the MCP `cancel`, or `TurnAction::Cancel(CancelTarget::Turn)`) closes an open message, then `RUN_FINISHED` with outcome `{"type":"cancelled"}`; AG-UI 1.0 lifecycle: a run stopped on purpose MUST close with the cancelled outcome | `RUN_ERROR`: the spec reserves it for failures, and a consumer must show it as one. `success`: forbidden for a stopped run |
| Interleaved turns | An event of a new turn while another run is open cancels that run first (AG-UI forbids `RUN_STARTED` while a run is active); later events of a closed turn are dropped, for the 1024 most recently closed turns (older ones are forgotten so memory stays bounded; see enhancements) | Buffering the new turn until the old run ends: voco starts a new turn only after the old one is interrupted, and AG-UI forbids events after a run closes |
| Mid error | `RUN_ERROR { message, code: "mid_error" }`, open message left unclosed (AG-UI 1.0 lifecycle: `RUN_ERROR` ends whatever was still open along with the run); this includes voco-mcp's "the turn stopped unexpectedly" | Closing the message first: `TEXT_MESSAGE_END` would mark cut-off text complete, and unlike cancel the spec does not ask for it |
| Tool calls | Mid `tool_call` maps to `TOOL_CALL_START` (`toolCallId`, `toolCallName`, `parentMessageId` when the turn has a text message), `TOOL_CALL_ARGS` with the whole argument string (left out when empty), `TOOL_CALL_END` | Leaving tool calls unmapped: AG-UI has events for exactly this |
| Not mapped | Mid `audio`, Tts `audio` (AG-UI has no audio event; samples go separately, as on the M3b wire); Stt events other than a non-empty final (see the follow-up rows below; AG-UI user input arrives with the run request, and partials are revised rather than appended); `TurnSignal` and `TurnAction` other than cancel | `CUSTOM` events for audio and partial transcripts: a later, additive choice (see enhancements) |
| Final transcript (M5a follow-up) | `AguiMapper::stt(&Event<SttEvent>)`: an Stt `final` with non-empty text maps to `CUSTOM` with `name` `voco.transcript` and `value` `{"text", "final": true, "turnId"}` (`turnId` the voco turn id as a number, as `turn_id` on the M3b wire). It follows the lifecycle rules above: it opens the run when it is the turn's first event (after cancelling any other open run), is sent inside the open run without closing an open message, and is dropped for a closed turn. Types: `AguiEvent::Custom(CustomEvent)`, `CustomEvent::Transcript(Transcript)` (`#[non_exhaustive]`, JSON tag `name`, content `value`), `Transcript { text, is_final, turn_id }` (`#[non_exhaustive]`, `Transcript::new`, JSON `final` and `turnId`). An unknown `CUSTOM` name does not deserialise, as an unknown outcome does not. The event name and the type and method names are provisional | A user message (`TEXT_MESSAGE_START` with `role` `user`): AG-UI user input normally arrives with the run request, and a consumer would treat it as a second conversation message. `turnId` as the string `turn-<n>`: repeats `runId`, while the wire uses the number. `value` as a `serde_json::Value`: no type to match on, and `serde_json` would become a dependency of the library |
| Empty final (M5a follow-up) | An Stt `final` with empty text emits nothing and opens no run, so it never cancels the open run; one space is text and is sent | Sending it: an empty user transcript is no input, and opening a run for it would leave a run that no reply ends, cancelled at the next turn. Opening the run, as an empty `text_delta` does: an empty final is not the start of a reply |
| Partials and other Stt events (M5a follow-up) | Stt `partial`, `revision`, `speech_started`, `speech_stopped` and `end_of_turn_hint` emit nothing and open no run | `voco.transcript` with `final: false` for partials: partials are revised rather than appended, so a consumer would need the revision rules too; left for later (see enhancements) |

### Mapping table

| voco event | AG-UI events |
|---|---|
| first event of a new turn, or `start_turn` | `RUN_STARTED` (after `RUN_FINISHED` cancelled for any other open run) |
| Mid `text_delta`, non-empty | `TEXT_MESSAGE_START` (first in the message), `TEXT_MESSAGE_CONTENT` |
| Mid `text_delta`, empty | none |
| Mid `tool_call` | `TOOL_CALL_START`, `TOOL_CALL_ARGS` (non-empty arguments), `TOOL_CALL_END` |
| Mid `done` | `TEXT_MESSAGE_END` if open; `RUN_FINISHED` success if Tts `done` was seen |
| Mid `error` | `RUN_ERROR` with `code` `mid_error` |
| Mid `audio` | none |
| Tts `audio` | none |
| Tts `done` | `RUN_FINISHED` success if Mid `done` was seen |
| `finish_turn` | `TEXT_MESSAGE_END` if open, `RUN_FINISHED` success |
| `cancel_turn` | `TEXT_MESSAGE_END` if open, `RUN_FINISHED` cancelled |
| Stt `final`, non-empty (follow-up) | `CUSTOM` `voco.transcript`, after `RUN_STARTED` if the turn is new |
| Stt `final` empty, other Stt events | none |
| any event of a closed turn (one of the 1024 most recent) | none |

### Dependencies

None new: `serde` 1.0.230 (MIT OR Apache-2.0) and, for tests, `serde_json` 1.0.157 and `futures` 0.3.34 (MIT OR Apache-2.0), all already in the workspace.

### Not in part 2

The framework adapters, an AG-UI transport (HTTP with server-sent events), AG-UI output from `voco-mcp`, and `CUSTOM` events for audio, partial transcripts or the heard text after an interruption.

The M5a follow-up adds the final-transcript `CUSTOM` event (rows marked "M5a follow-up" above). Still not mapped: partial transcripts, playback events, the heard text after an interruption, and `MESSAGES_SNAPSHOT`.

## Part 3: framework adapter survey (LangGraph, OpenAI Agents SDK, Vercel AI SDK)

Status: M5a part 3, docs and decisions only. Spec section 8 row M5a lists adapters for the three frameworks and says one with no usable hook is dropped and recorded, not faked. Each page was read on 2026-12-19 (the pages show no date; versions come from the release tags and package files read the same day). Licences were read from each repository's LICENSE file and meet the minimum (free commercial use, nothing copyleft or share-alike passing to users). Documentation is paraphrased, not copied.

| Framework | Hook for a voice pipeline | Source, version read | Licence | Result |
|---|---|---|---|---|
| LangGraph (Python) | A node or tool may call any streaming client and push chunks through the stream writer, received in `custom` stream mode; token streaming in `messages` mode. No voice or audio interface, and the streaming page does not describe cancelling a stream. voco would be a node or tool inside a graph, not a pipeline the graph plugs into | https://docs.langchain.com/oss/python/langgraph/streaming (v2 stream format, LangGraph 1.1 or later); latest release 1.3.5 | MIT, https://github.com/langchain-ai/langgraph/blob/main/LICENSE | Deferred. The hook is a general one that the MCP server already covers: a graph can call `voco-mcp` tools through any MCP client. A Python package would need a non-Rust toolchain |
| OpenAI Agents SDK (Python) | Yes, a real one: `VoicePipeline` takes a `VoiceWorkflowBase` (an async iterator from transcript to text) and pluggable `STTModel` and `TTSModel` interfaces; `StreamedAudioInput` and a stream of audio, lifecycle (`turn_started`, `turn_ended`) and error events. The SDK has no built-in interruption handling for streamed input | https://openai.github.io/openai-agents-python/voice/pipeline/ and /voice/quickstart/; release v0.28.0 | MIT, https://github.com/openai/openai-agents-python/blob/main/LICENSE | Deferred. The hook is Python and needs the `voice` extra (`pip install 'openai-agents[voice]'`); an adapter is a Python package, outside a std-only Rust crate. Barge-in would be voco's, since the SDK leaves it to the caller |
| Vercel AI SDK (TypeScript) | Language model specification V4: `doGenerate` and `doStream` with stream parts (text, tool-call, finish, error) and `abortSignal` passed to the request. Its speech and transcription model interfaces were not covered by the pages read | https://ai-sdk.dev/providers/community-providers/custom-providers (specification V4; `@ai-sdk/provider` 4.0.43); latest repository tag `@ai-sdk/vue@3.0.351` | Apache-2.0, https://github.com/vercel/ai/blob/main/LICENSE (GitHub's API reports no SPDX id for the file; its text is the Apache License 2.0, and `@ai-sdk/provider` says Apache-2.0) | Deferred. A provider is an npm package (Node toolchain). It would wrap voco as a text model, which uses text in and out only; the speech interfaces still need a read |

No adapter code, crate or dependency is added: each real hook is in Python or TypeScript, and a std-only Rust adapter has nothing to plug into. None is dropped as hookless; OpenAI Agents SDK and Vercel AI SDK have hooks, and LangGraph's is general. The M5a row's acceptance check ("each adapter has one passing example against a fake or recorded model") stays open for the three.

### For the owner

1. May a non-Rust adapter package (Python for OpenAI Agents SDK and LangGraph, TypeScript for the Vercel AI SDK) live in this repository, under a directory and CI job of its own? Recommended: yes for OpenAI Agents SDK first, as the only one with a voice interface, in a later milestone; default if unanswered: stay deferred.
2. Whether the M5a row may be ticked with the adapters recorded as deferred; the spec row and plan.md are protected, so this is not done here.
