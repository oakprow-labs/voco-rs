# Progress

What each part of voco-rs does today, and how well that is checked. The
README's status table, score badge and progress map summarise this page.
Milestone ticks are in [plan.md](plan.md) and release-by-release progress is in
[STATUS.md](STATUS.md).

The states were read from commit `a3b0d47` of `work/nightly-2026-12-20`. A verified or
unchecked row cites the test it rests on; a partial, broken or missing row
cites the document that says what is open. Where no test measures a feature, it
is marked down, not guessed. Test helpers are not rows of their own.

## States

| State | Colour | Meaning |
|---|---|---|
| verified | dark green | A test under a crate's `tests/` checks it against a reference independent of the code under test: values worked by hand, a standard test vector, a labelled clip, or a real child process. |
| peer-checked | mid green | A test checks it against an independent reference we wrote ourselves (a stdlib Python peer, parser or ctypes caller), not a standard test vector, hand-worked values or a real third-party program. A shared misreading by the same authors could pass both sides. |
| unchecked | pale green | The code exists, but its tests only check voco-rs against itself, or against a fake standing in for the outside system the feature talks to: a scripted provider server, a fake speech backend in place of a real one, or its own golden log. A fake that only feeds input to voco-rs's own logic, checked against values worked out independently, does not make a row unchecked. Nor does a stand-in written in another language from the vendor's public documents, which checks the request itself and whose expected output is written by hand: it is an independent reference, though still not the real service. |
| partial | orange | Part of the planned scope is coded; the rest waits on open work named in the Evidence column. |
| broken | red | A test or [known-limits.md](known-limits.md) records wrong answers. |
| missing | grey | No code yet. |

No test has called a real provider API, run the `cpal` backend on hardware, or
run a real speech-to-text or text-to-speech model, because none of those
backends exist or have been validated yet. So the agent integrations are
unchecked at best, however many tests they have, and the middles, the C ABI,
the wire variants and the download client are peer-checked at best: their
reference is a stdlib Python peer, parser or caller we wrote, not the real API
or a third-party program. A row lifts to verified once a real provider or other
third-party reference checks it.

## Score

Weights: verified 1, peer-checked ¾, unchecked ½, partial ¼, broken and missing 0. An area's
score is the mean weight of its features, and the overall score is the mean
of the areas, so every area counts the same however many rows it has. A test
in `crates/voco-core/tests/progress_map.rs` works the score, the treemaps and
badge in `docs/progress/` and each area's word in the README's status table
out from the table below, and fails if any is out of date. After changing the
table, run it with `VOCO_UPDATE_PROGRESS=1` to rewrite the pictures. In the
treemap each area has the same space and its features share it equally. An
area is Works from 85%, Mostly works from 60%, Missing at 0 and Partial
otherwise.

Overall score: 55%.

## Features

| Area | Feature | Plan | State | Evidence |
|---|---|---|---|---|
| Core and turns | `Stt`, `Mid` and `Tts` traits, `Capabilities` and the scripted fakes | M1 | verified | `crates/voco-core/tests/fakes.rs:48` |
| Core and turns | Conversation harness: a text middle gets STT and TTS inserted, an audio one does not | M1 | verified | `crates/voco-core/tests/conversation.rs:14` |
| Core and turns | Event bus numbering events by turn and sequence | M2 | verified | `crates/voco-core/tests/bus.rs:7` |
| Core and turns | Turn manager state machine | M2 | verified | `crates/voco-core/tests/turns.rs:23` |
| Core and turns | Cancelling a turn drops its late events | M2 | verified | `crates/voco-core/tests/cancellation.rs:43` |
| Audio engine | Playback buffer with a played-frame counter, on the fake device | M3 | verified | `crates/voco-audio/tests/engine.rs:81` |
| Audio engine | Resampling to 16 kHz | M3 | verified | `crates/voco-audio/tests/resampler.rs:44` |
| Audio engine | Ten-minute loopback on the fake device: no underruns, counter exact | M3 | verified | `crates/voco-audio/tests/loopback.rs:128` |
| Audio engine | `cpal` backend on a real device (the test skips when there is none; the hardware run waits for the validation day) | M3 | partial | `crates/voco-audio/tests/cpal.rs:39` |
| VAD | `Vad` trait and `earshot` backend: input checks, scores in range | M4 | verified | `crates/voco-vad/tests/earshot.rs:61` |
| VAD | Silence endpointer, at, under and over each threshold | M4 | verified | `crates/voco-vad/tests/endpointer.rs:55` |
| VAD | Speech edges found within tolerance on a generated, labelled clip | M4 | verified | `crates/voco-vad/tests/acceptance.rs:150` |
| VAD | Loud white noise is not scored as speech (earshot issue 9; the test is ignored) | M4 | broken | `crates/voco-vad/tests/acceptance.rs:165` |
| VAD | Frames with NaN or infinite samples are refused | M4 | verified | `crates/voco-vad/tests/earshot.rs:127` |
| VAD | An open VAD trained on data we disclose, to replace `earshot` | enhancement 4B | missing | none: enhancement 4B is not started |
| Test data | SHA-256 checksums, against the standard test vector | M4a | verified | `crates/voco-testdata/tests/hash.rs:12` |
| Test data | Generated clips: length, speech and noise | M4a | verified | `crates/voco-testdata/tests/synth.rs:15` |
| Test data | WAV and FLAC readers | M4a | verified | `crates/voco-testdata/tests/flac.rs:24` |
| Test data | Manifest and cache layout, licence allow-list | M4a, M4b | verified | `crates/voco-testdata/tests/bundled.rs:20` |
| Test data | Our own download client (redirects, ranges, caps), against a local scripted server and an independent stdlib Python server | M4b | peer-checked | `crates/voco-testdata/tests/http_stdlib_server.rs:168` |
| Test data | Pinned real clips fetched and matching their checksums (runs only with `VOCO_REAL_DATA=1`, in the nightly job) | M4b | unchecked | `crates/voco-testdata/tests/bundled_real_fetch.rs:32` |
| Middles | Anthropic streaming middle: request shape, deltas, usage, against a stdlib Python peer that validates the request and replays the vendor-documented stream, never the real API | M5 | peer-checked | `crates/voco-mid-anthropic/tests/stdlib_peer.rs:99` |
| Middles | OpenAI-compatible streaming middle, against a stdlib Python peer that validates the request and replays the vendor-documented stream, never a real provider | M5 | peer-checked | `crates/voco-mid-openai-compat/tests/stdlib_peer.rs:98` |
| Middles | Cancelling a streaming middle drops the rest of its frame | M5 | verified | `crates/voco-mid-anthropic/tests/cancel_buffered.rs:8`, `crates/voco-mid-openai-compat/tests/cancel_buffered.rs:8` |
| Bindings | Versioned JSON wire format: every v1 variant against a hand-written line, read back by an independent JSON parser | M3b | peer-checked | `crates/voco-wire/tests/variants.rs:166` |
| Bindings | C ABI over a scripted conversation (provisional), called through Python ctypes against hand-written expected lines; the golden log is still our own output, so the lift rests on those lines, not the golden file | M3b | peer-checked | `crates/voco-capi/tests/ctypes_peer.rs:132` |
| Bindings | Python package | M3b | missing | none: not started |
| Bindings | Node package | M3b | missing | none: not started |
| Bindings | WASM build | M3b | missing | none: not started |
| Bindings | Swift and Kotlin wrappers | M3b | missing | none: not started |
| Agent integrations | MCP server for voice sessions, against fake backends | M5a | unchecked | `crates/voco-mcp/tests/sessions.rs:42`, `crates/voco-mcp/tests/protocol.rs:91` |
| Agent integrations | AG-UI event mapping, with partial transcripts and playback progress as CUSTOM events, against fake backends | M5a | unchecked | `crates/voco-agui/tests/mapping.rs:42`, `crates/voco-agui/tests/partials.rs:37` |
| Agent integrations | Adapters for LangGraph, the OpenAI Agents SDK and the Vercel AI SDK | M5a | missing | none: not started |
| Speech backends | First STT backend (sherpa-onnx) | M6 | missing | none: not started |
| Speech backends | First TTS backend (Kokoro) | M6 | missing | none: not started |
| Speech backends | Fallback STT (whisper.cpp), docs and NOTICE for CC-BY models | M11 | missing | none: not started |
| Demo app | Tauri demo app | M6a | missing | none: not started |
| Full duplex | Heard text and history cut at the played sample on barge-in | M7 | verified | `crates/voco-core/tests/full_duplex.rs:213` |
| Full duplex | Far-end tap from the audio engine | M7 | verified | `crates/voco-audio/tests/far_end.rs:61` |
| Full duplex | Reframer between the engine and the echo canceller | M7 | verified | `crates/voco-aec/tests/reframe.rs:81` |
| Full duplex | Echo canceller: the `Aec` trait and a pass-through fake | M7 | verified | `crates/voco-aec/tests/aec.rs:36` |
| Full duplex | Echo canceller backend `SonoraAec` (feature `sonora`, off by default): a delayed, attenuated synthetic echo is reduced by the stated ERLE at 16 and 48 kHz, and near-end-only input keeps its gain | M7 | verified | `crates/voco-aec/tests/sonora.rs:119` |
| Full duplex | Echo canceller double talk: a near-end voice over the echo | M7 | missing | none: no test requires it; see enhancements.md, "Double talk with the sonora backend is unmeasured" |
| Full duplex | Overlap handling: a cough and "mm-hm" resume, a real utterance interrupts | M8 | verified | `crates/voco-core/tests/overlap_acceptance.rs:220` |
| Full duplex | Speculative generation on a scripted middle: a hit promotes, a changed final restarts, a long turn skips | M8b | verified | `crates/voco-core/tests/speculation_acceptance.rs:291` |
| Full duplex | Speculative TTS in a private buffer: released on promotion, dropped on discard, exact waste counted | M8b | verified | `crates/voco-core/tests/speculative_tts.rs:132` |
| Full duplex | Cache-friendly request order in both Mids (tools, system, history, user text last; a speculative and a final request equal before the text), against a scripted server | M8b | unchecked | `crates/voco-mid-anthropic/tests/prefix.rs:46` |
| Full duplex | The speculator in the async engine, and speculative TTS through `Conversation` | M8b | missing | none: listed under "Not in M8b" in api-m8b.md and in enhancements.md |
| Turn end and latency | End-of-turn hold logic, at, under and over each bound | M8a | verified | `crates/voco-vad/tests/turn_end.rs:156` |
| Turn end and latency | Smart Turn model backend (waits on owner questions 8 and 11) | M8a | missing | none: see api-m8a.md |
| Turn end and latency | False cut-offs and recall on a labelled clip set, against silence-only | M8a | missing | none: not started |
| Turn end and latency | Latency tracer and percentiles | M9 | verified | `crates/voco-core/tests/latency.rs:73` |
| Turn end and latency | Replay benchmark, on scripted delays | M9 | verified | `crates/voco-core/tests/bench.rs:88` |
| Turn end and latency | p50 and p90 on named hardware, with and without speculation | M9 | missing | none: only the hardware label exists (api-m9.md) |
| Turn end and latency | Kyutai STT and TTS backends | M9 | missing | none: not started |
| Adapter and transport | Child-process adapter over stdio: Python sample STT and TTS run as subprocesses | M9a | verified | `crates/voco-adapter/tests/process.rs:227` |
| Adapter and transport | Cancel stops a sample TTS within 100 ms | M9a | verified | `crates/voco-adapter/tests/process.rs:342` |
| Adapter and transport | A killed child does not hang the turn | M9a | verified | `crates/voco-adapter/tests/process.rs:366` |
| Adapter and transport | Out-of-process Mid (`AdapterMid`): the Python sample Mid runs as a subprocess; cancel stops it within 100 ms; a killed child does not hang the turn | M9a | verified | `crates/voco-adapter/tests/process.rs:1010` |
| Adapter and transport | A long text delta reaches a child that enforces the line limit as several lines, none cut mid-character | M9a | verified | `crates/voco-adapter/tests/split.rs:245` |
| Adapter and transport | WebSocket adapter transport (`ws://` only) for STT, TTS and Mid, against a scripted in-process peer and an independent RFC 6455 server in the Python standard library (handshake, masking, fragmentation, ping/pong, length-form boundaries match; the client sends no Close frame, see [enhancements.md](enhancements.md#websocket-client-no-close-frame-is-sent-and-a-peers-close-is-not-answered)) | M9a | unchecked | `crates/voco-adapter/tests/websocket.rs:202`, `crates/voco-adapter/tests/ws_stdlib_peer.rs:209` |
| Adapter and transport | WebSocket host (`WebSocketHost`) serving an STT, TTS or Mid backend, driven by the adapters and a raw client on loopback | M9a | unchecked | `crates/voco-adapter/tests/host.rs:306` |
| Adapter and transport | WebSocket client transport | M10 | missing | none: not started |
| Adapter and transport | Realtime-style speech-to-speech compatibility crate, and Opus | M10 | missing | none: not started |
