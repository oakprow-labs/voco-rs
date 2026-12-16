# Status

The release step updates this file; PRs into `gpullela/dev` do not. Keep one
short line per item. The milestone checklist is [plan.md](plan.md), known limits
are in [known-limits.md](known-limits.md) and [enhancements.md](enhancements.md),
and the design is [spec.md](spec.md).

Release: 0.1.0, the first release into `main` (M3, M4 and M4b done), from the
frozen `gpullela/dev` commit 26498d3.

## Milestones

- [x] M0, repo hygiene: licence (Apache-2.0), `deny.toml` and CI (#2)
- [x] M1, scaffold, core traits and fakes (#3)
- [x] M2, event bus, turn manager, cancellation (#4)
- [x] M3, audio engine (#7, #11, #39) and the experimental `cpal` backend (#13); ticked on the fake-device loopback tests, hardware run deferred
- [ ] M3b, bindings: `voco-wire` (#20) and the C ABI (#21) merged; Python, Node, WASM, Swift and Kotlin to come
- [x] M4, VAD on `earshot` 2.0.0 and silence endpointing (#6), acceptance test (#23)
- [x] M4a, test data (#14)
- [x] M4b, real-data test clips (#22, #26, #27, #53), nightly real-data run (#51)
- [x] M5, Anthropic and OpenAI-compatible Mid crates (#9)
- [ ] M5a, agent integrations: MCP server (#34, #46) and AG-UI mapping (#35, #47) merged; framework adapters to come
- [ ] M6, M6a: not started
- [ ] M7, full duplex: barge-in, truncation and far-end tap (#28, #44), reframer (#45); no echo canceller backend yet
- [x] M8, overlap handling (#31)
- [ ] M8a, turn-end prediction: hold logic merged (#38)
- [ ] M8b, speculative generation: speculator merged and wired in (#33, #36, #40)
- [ ] M9, latency tracer and replay benchmark merged (#30, #50)
- [ ] M9a, out-of-process adapter over stdio merged (#37, #41, #42, #49)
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
- `voco-aec`: `Aec` trait, pass-through fake, reframer
- `voco-mid-anthropic`, `voco-mid-openai-compat`: streaming `Mid` crates
- `voco-wire`: provisional versioned JSON wire format
- `voco-capi`: C ABI over a scripted conversation (provisional)
- `voco-mcp`, `voco-agui`: MCP server for voice sessions, AG-UI event mapping
- `voco-adapter`: STT and TTS backends as child processes over stdio
- `voco-test-sse`: scripted fake SSE server for tests

The public API is provisional (pre-1.0).

## Tests

`cargo test --workspace --all-features` on the release code: 1004 passed,
0 failed, 1 ignored (`earshot_reports_no_speech_in_the_hiss_clip`, earshot
issue #9), over 101 test targets and doc-test runs. Measured in CI (Linux, with
the ALSA headers the `cpal` feature needs) on 1ae6278, whose code is the frozen
26498d3; the release branch adds docs only.

## Docs

Per-milestone API notes: [M1](api-m1.md), [M2](api-m2.md), [M3](api-m3.md),
[M3b wire](api-m3b-wire.md), [M4](api-m4.md), [M4a](api-m4a.md),
[M5](api-m5.md), [M5a](api-m5a.md), [M7](api-m7.md), [M8](api-m8.md),
[M8a](api-m8a.md), [M8b](api-m8b.md), [M9](api-m9.md), [M9a](api-m9a.md).
Known limits for 0.1.0: [known-limits.md](known-limits.md).
