# Status

The release step updates this file; PRs into `gpullela/dev` do not. Keep one
short line per item. The milestone checklist is [plan.md](plan.md), known limits
are in [known-limits.md](known-limits.md) and [enhancements.md](enhancements.md),
and the design is [spec.md](spec.md).

Release: 0.2.0, the second release into `main`, from the frozen `gpullela/dev`
commit fc70c18. 0.1.0 came from 26498d3.

Licence: PolyForm Shield 1.0.0, source available (#127). 0.1.0 was Apache-2.0.

Freeze checks: see the pull request into main.

## Milestones

- [x] M0, repo hygiene: licence (Apache-2.0), `deny.toml` and CI (#2)
- [x] M1, scaffold, core traits and fakes (#3)
- [x] M2, event bus, turn manager, cancellation (#4)
- [x] M3, audio engine (#7, #11, #39) and the experimental `cpal` backend (#13); ticked on the fake-device loopback tests, hardware run deferred
- [ ] M3b, bindings: `voco-wire` (#20) and the C ABI (#21) merged; `voco-ffi` facade (#62); Python, Node, WASM, Swift and Kotlin to come
- [x] M4, VAD on `earshot` 2.0.0 and silence endpointing (#6), acceptance test (#23)
- [x] M4a, test data (#14)
- [x] M4b, real-data test clips (#22, #26, #27, #53), nightly real-data run (#51)
- [x] M5, Anthropic and OpenAI-compatible Mid crates (#9)
- [ ] M5a, agent integrations: MCP server (#34, #46) and AG-UI mapping (#35, #47, #108, #126) merged; framework adapters surveyed (#98), none built
- [ ] M6, M6a: not started
- [ ] M7, full duplex: barge-in, truncation and far-end tap (#28, #44), reframer (#45), `sonora` echo canceller behind a feature (#90); not wired to the engine
- [x] M8, overlap handling (#31)
- [ ] M8a, turn-end prediction: hold logic merged (#38); no model backend
- [ ] M8b, speculative generation: speculator merged and wired in (#33, #36, #40, #63); speculative TTS buffer (#93, not routed by `Conversation`) and prefix-cache request order (#94)
- [ ] M9, latency tracer and replay benchmark merged (#30, #50, #64, #105)
- [ ] M9a, out-of-process adapter over stdio (#37, #41, #42, #49) and WebSocket (#89), `AdapterMid` (#96) and a WebSocket host (#97) merged
- [ ] M10, M11: not started

Milestones done: 9 of 20 in [plan.md](plan.md) (M0, M1, M2, M3, M4, M4a, M4b,
M5, M8).

In progress: M3b, M5a, M7, M8a, M8b, M9 and M9a have parts merged; next is
M6 (first STT backend).

## Crates

- `voco-core`: traits, `Capabilities`, events, event bus, turn manager, fakes
- `voco-audio`: `AudioDevice`, `FakeDevice`, `PlaybackBuffer`, `Resampler`, `AudioEngine`; `CpalDevice` behind `cpal`
- `voco-vad`: `Vad` trait, `EarshotVad`, silence `Endpointer`, end-of-turn hold
- `voco-testdata`: manifest, checksums, cache, download client, WAV and FLAC readers
- `voco-aec`: `Aec` trait, pass-through fake, reframer; `SonoraAec` behind `sonora`
- `voco-mid-anthropic`, `voco-mid-openai-compat`: streaming `Mid` crates
- `voco-wire`: provisional versioned JSON wire format
- `voco-ffi`: safe scripted `Session` behind the C ABI (provisional)
- `voco-capi`: C ABI over a scripted conversation (provisional)
- `voco-mcp`, `voco-agui`: MCP server for voice sessions, AG-UI event mapping
- `voco-adapter`: STT, TTS and Mid backends as child processes over stdio or
  over WebSocket, and a WebSocket host
- `voco-test-sse`: scripted fake SSE server for tests

The public API is provisional (pre-1.0).

## New API since 0.1.0

- Breaking: `Conversation::played_up_to` takes a `TurnId` (#65)
- `voco_ffi::{Session, SessionError}` (#62); `Display` and `Error` for `voco_core::Error` (#66)
- `VadError::NonFiniteSample` (#82); `SonoraAec` (#90); `HttpFetcher::with_header_timeout` (#99)
- `Speculator::{tts_output, take_promoted_tts}`, `TtsRoute`, `PromotedTts`,
  speculative TTS settings and counters (#93); `BenchTurn::event_times` (#105)
- Mid configs: `can_speculate` for Anthropic (#63), `history`, `tools` (#94),
  `max_event_bytes`, `DEFAULT_MAX_EVENT_BYTES` (#107)
- `WebSocketLaunch` (#89), `AdapterMid` (#96), `WebSocketHost`, `HostOptions` (#97)
- `AguiMapper::{playback, heard}`, `CustomEvent::{Playback, Heard}` (#108, #126)

## Tests

`cargo test --workspace --all-features` on fc70c18: 1465 passed, 0 failed,
1 ignored (`earshot_reports_no_speech_in_the_hiss_clip`, earshot issue #9),
over 137 test targets and doc-test runs. From the log of the `push check` job of
CI push run 51016253265 (Linux) on that commit. It is measured again on the
release pull request's own commit.

## Docs

Per-milestone API notes: [M1](api-m1.md), [M2](api-m2.md), [M3](api-m3.md),
[M3b wire](api-m3b-wire.md), [M4](api-m4.md), [M4a](api-m4a.md),
[M5](api-m5.md), [M5a](api-m5a.md), [M7](api-m7.md), [M8](api-m8.md),
[M8a](api-m8a.md), [M8b](api-m8b.md), [M9](api-m9.md), [M9a](api-m9a.md).
Known limits for 0.2.0 are in the [changelog](../CHANGELOG.md);
[known-limits.md](known-limits.md) still carries the 0.1.0 list.
