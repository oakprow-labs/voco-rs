# Changelog

What landed on `gpullela/dev`, grouped by release. The reasons behind a change
are in [docs/adr/](docs/adr/) (from now on, one file per PR) and in
the per-milestone API notes, [docs/api-m1.md](docs/api-m1.md) and its
siblings.

The changelog is written once per release, from the merged pull requests
(`gh pr list --state merged --base gpullela/dev`), not by each PR: a line added
at the top by every PR would make every PR in flight conflict. PRs into
`gpullela/dev` do not touch this file.

## Unreleased

### Changed

- The licence is now the Apache License 2.0, for every crate; the manifests
  declare `license = "Apache-2.0"`. It covers the code only: speech models and
  test data keep their own terms. Versions published earlier keep the licence
  they were published under: 0.2.0 stays under PolyForm Shield 1.0.0, 0.1.0
  under Apache-2.0 (#166).

## 0.2.0

The second release from `gpullela/dev` into `main`: the pull requests merged
into `gpullela/dev` since 0.1.0, #61 to #131 (nightly pull requests carried
their task pull requests with them). The public API is provisional; voco-rs
stays below 1.0 until it is settled.

### Breaking

- The licence is now the PolyForm Shield License 1.0.0. voco-rs is source
  available, not open source: any use is allowed except providing a product
  that competes with voco-rs or with a product the licensor or its affiliates
  provide using it; [LICENSE](LICENSE) is what applies. 0.1.0 was Apache-2.0;
  an Apache-2.0 text with an added exclusion (#121) was replaced before this
  release. Earlier commits keep the licence they carried (#127). The crates
  declare `license-file` instead of an SPDX `license` (#121).
- `Conversation::played_up_to` takes the `TurnId` the position belongs to and
  drops a report for any other turn (#65).

### Added

- `voco-ffi`, a safe crate holding the scripted `Session` and `SessionError`
  that the C ABI wraps (#62).
- `voco_core::Error` implements `Display` and `std::error::Error` (#66).
- A sonora (AEC3) echo canceller, `SonoraAec` in `voco-aec`, behind the
  off-by-default `sonora` feature. Double talk is not measured (#90).
- Speculative generation: `AnthropicConfig::can_speculate` (#63); speculative
  TTS into a private audio buffer, off by default, with
  `Speculator::tts_output`, `take_promoted_tts`, `TtsRoute`, `PromotedTts`,
  `SpeculationConfig::speculative_tts` and `speculative_audio_cap`, and wasted
  audio in `SpeculationStats`. `Conversation` does not route it yet (#93).
- Both Mid crates take `history` and `tools` and order the request for prefix
  caching (tools, system, history, user text) (#94); `max_event_bytes` and
  `DEFAULT_MAX_EVENT_BYTES` set the SSE line and event cap, 1 MiB by default
  (#107).
- Out-of-process adapter: a WebSocket client, `WebSocketLaunch`, `ws://` only
  (#89); `AdapterMid`, a Mid as a child process, with the new messages it needs
  (#96); `WebSocketHost` and `HostOptions`, which serve an STT, TTS or Mid
  backend over WebSocket (#97).
- AG-UI: partial transcripts as `voco.transcript` with `final: false`, and
  playback progress as `voco.playback` (`AguiMapper::playback`) (#108); the
  text the user heard of an interrupted reply as `voco.heard`
  (`AguiMapper::heard`) (#126).
- `HttpFetcher::with_header_timeout`, off by default (#99).
- `BenchTurn::event_times`, to replay STT events at their scripted times
  (#105).
- `voco-testdata` reads mono 16-bit `WAVE_FORMAT_EXTENSIBLE` files and a
  `Retry-After` given as an IMF-fixdate (#85).
- Crate descriptions, keywords and categories (#122). The crates stay
  unpublished.
- Rustdoc on the public items of the library crates (#68 to #73, #76 to #78).
- A nightly CI run with sweeps and mutation shards, `dev gate` and `main gate`
  jobs (#74), and a workflow meant to close pull requests from outside the
  organisation (#123); GitHub blocks its trigger, `pull_request_target`, on
  public repositories by default, so it does not run yet.
- A progress score, treemap and status table in the README, from
  [docs/PROGRESS.md](docs/PROGRESS.md) (#81, #112, #118).
- Checks against independent or stdlib peers for the wire format, download
  client, C ABI, WebSocket client, both Mid crates and the MCP server, and
  boundary tests for `voco-audio`, `voco-capi` and the OpenAI-compatible Mid
  (#109 to #111, #113 to #118).
- A framework adapter survey for M5a, docs only (#98).
- Attribution and trademark notice (#119).

### Changed

- `VadError::NonFiniteSample`: `EarshotVad` refuses a frame holding NaN or
  infinity, which 0.1.0 scored (#82).
- The resampler accepts upsampling ratios of up to 2560 filter phases, up from
  1024, so 11025 to 32000, 96000 and 192000 Hz and 22050 to 192000 Hz work
  (#88, #92; the table-bits check runs on Linux only, #91).
- `FakeDevice` refuses a second `start`, counts output from the tick of
  `start` and keeps NaN samples (#86).
- In the latency tracer a later speech end before the endpoint replaces the
  earlier one and clears the turn's other marks (#64).
- In speculative mode the benchmark sends several finals one by one, as plain
  mode does (#105).
- A cancelled MCP session is dropped once its events are read to the end;
  later calls return `unknown_session` (#106).
- `AguiMapper` remembers the 1024 most recently closed turns, not all of them
  (#84).
- A text delta too long for one line to a child process is split (#100); an
  over-long Mid input line fails in the parent before it is written (#104).
- The WebSocket adapter sends and answers Close frames (#124). It refuses a
  text message holding a newline, and samples that do not come as one binary
  message of the promised size (#128, #130).
- `SonoraAec` refuses a frame holding NaN or infinity instead of returning
  non-finite output from then on (#129).
- The adapter stops reading from a child once 1 MiB of decoded text and samples
  is waiting (#125).
- The project uses the organisation's code of conduct (#80).

### Fixed

- The Anthropic Mid no longer emits buffered events after a cancel (#63).
- An MCP turn ends with an error when the Mid sequence numbers run out (#83),
  and the abandon error is recorded at the last one (#101).
- The adapter delivers events a child wrote in time however late the caller
  polls; before, a caller slower than `reply_timeout` lost them (#128).
- `WebSocketHost` ends a run and frees its connection slot when the peer closes
  after `end` (#128).
- Concurrent `Store::ensure` calls for one clip in a process download it once
  (#87).
- The archive pacer is keyed on scheme, host and effective port (#102).
- CI no longer fails on the runner's Microsoft apt source (#75).

### Dependencies

- `tokio-tungstenite` 0.30.0 (MIT), in `voco-adapter` (#89).
- `sonora` 0.3.0 (BSD-3-Clause), optional, in `voco-aec` (#90).

### Known limits

- VAD training data is undocumented: `earshot` 2.0.0's weights do not say what
  they were trained on.
- earshot scores white noise at amplitude 0.1 as speech for about 144 ms
  (earshot issue #9); the M4 hiss acceptance test is ignored for this.
- The `cpal` backend is not yet validated on hardware.
- The sonora echo canceller is not measured with double talk.
- Speculative TTS is not routed by `Conversation`, and the Mid crates take
  history and tools only as a fixed snapshot.
- The WebSocket adapter has no TLS (`wss://`).
- The adapter wire format is provisional.
- Real-data clips are used by tests only: they are downloaded at test time and
  not shipped or redistributed.

The full list is [docs/known-limits.md](docs/known-limits.md). The smaller
limits are in [docs/enhancements.md](docs/enhancements.md).

## 0.1.0

The first release from `gpullela/dev` into `main`: the pull requests merged
into `gpullela/dev` since `main`'s last merge (#1), #2 to #58. #29 merged into
the branch of #27 and landed with it. The public API is provisional; voco-rs
stays below 1.0 until it is settled.

### Added

- Core traits, `Capabilities`, fake backends and scripted conversations
  (`voco-core`, M1) (#3).
- Event bus, turn manager and cancellation (M2) (#4).
- Audio engine, playback buffer and resampler (`voco-audio`, M3) (#7); a
  lock-free ring for the audio callback (#11); audio callbacks split into
  buffer-sized chunks that reuse reserved buffers (#39).
- The `cpal` real-device backend behind the `cpal` feature, off by default and
  experimental (#13).
- Voice activity detection on the `earshot` 2.0.0 backend and silence
  endpointing (`voco-vad`, M4) (#6); the M4 acceptance test, with earshot named
  in the spec's M4 row (#23).
- OpenAI-compatible and Anthropic Mid crates (M5) (#9); the OpenAI-compatible
  Mid answers speculative partials (#40).
- Test data (`voco-testdata`, M4a): manifest, checksum loader and generated
  clips (#14).
- Real-data test clips (M4b): our own HTTPS download client (#22); per-clip
  source URLs, download retries and two AMI meetings (#26); 16-bit mono FLAC
  decoding, and LibriSpeech, LJ Speech and MUSAN clips from Hub copies checked
  against upstream (#27, with #29); one LibriTTS clip fetched from OpenSLR by a
  single prefix range request (#53); `Retry-After` seconds honoured on 429 and
  503, up to a cap (#43); an idle timeout for stalled downloads (#48); a
  nightly real-data CI run (#51).
- Bindings groundwork (M3b): `voco-wire`, versioned JSON events and the golden
  log (#20); `voco-capi`, the C ABI, its header and a C test (#21). Both
  formats are provisional.
- Full duplex (M7 part 1): barge-in with history truncated to the played text,
  and the far-end tap for echo cancellation (#28); `PlayedUpTo` conversion
  from device-rate frames to the TTS rate (#44); a reframer that cuts audio
  into the echo canceller's fixed frames (#45).
- Overlap handling (M8): pause, classify, then resume or cancel (#31).
- End-of-turn hold logic (M8a part 1) (#38).
- Speculative generation (M8b): speculate on stable partials and promote or
  restart at the end of the turn (#33), run in `Conversation` and the
  benchmark (#36).
- Latency tracer and replay benchmark (M9 part 1) (#30); the hardware named in
  a benchmark run (#50).
- STT and TTS backends as child processes over stdio (M9a part 1) (#37).
- An MCP server exposing voice sessions (M5a part 1) (#34), with an optional
  `wait_ms` long poll on `stream_events` (#46).
- AG-UI event mapping (`voco-agui`, M5a part 2) (#35); final Stt transcripts
  as `voco.transcript` `CUSTOM` events (#47).
- Licence (Apache-2.0), CLA, contributor files and CI (#2); a security policy
  (#17); CI on Windows and in release (#15); a reduced CI on pushes to bot
  branches (#24).

### Changed

- Spec: why voco-rs, bindings, agent integrations, test data and demo app
  milestones (#5); our own download client for M4a, an M4b row, and
  `noise_amplitude`'s unit (#16).
- Docs layout adopted from rcad-kernel: plan, STATUS, decisions, enhancements
  and changelog (#8), with corrections (#10); enhancement 4B, an open VAD model
  trained on disclosed data (#12).
- Plan: the release plan, M4a ticked (#18); M3's `cpal` backend noted (#19);
  the M3 hardware validation day planned, the fake loopback tests extended and
  0.1.0's known limits recorded (#25).
- A TTS input cancel cuts off a blocked write to the child (#41); the
  adapter's read-ahead of child messages is bounded, so a fast child is held
  back (#42); the TTS text read ahead during a blocked write is capped at
  64 KiB (#49).
- NOTICE credits the AMI Meeting Corpus (#52) and LibriTTS (#54); the 0.1.0
  release step adds LibriSpeech and MUSAN.

### Fixed

- `PlaybackBuffer::free()` no longer underflows when `len` reads more than the
  capacity (#32).
- Freeze fixes from the 0.1.0 stress test: resampler ratios whose filter
  would be too large, and an inverted device buffer range, are refused (#55);
  concurrent cache fills, and the `Content-Range` and 5 s rules pinned, in
  `voco-testdata` (#56); wire lines kept within the adapter's limit, and
  adapter runs ended promptly on cancel or a dead child (#57); errors instead
  of panics on extreme sizes in `voco-aec` and the SSE parsers, and the C ABI
  panic message (#58).

### Known limits

The full list is [docs/known-limits.md](docs/known-limits.md).

- VAD training data is undocumented: 0.1.0 ships on `earshot` 2.0.0, whose
  weights do not say what they were trained on, until our own VAD replaces it
  (enhancement 4B).
- The VAD scores frames with NaN or infinite samples without an error (NaN is
  read as zero, ±infinity clamped to full scale).
- earshot scores white noise at amplitude 0.1 as speech for about 144 ms
  (earshot issue #9); the M4 hiss acceptance test is ignored for this.
- The `cpal` backend is not yet validated on hardware; M3's loopback check
  passes on the fake device only.
- Real-data clips (AMI, LibriSpeech, LibriTTS, LJ Speech, MUSAN) are used by
  tests only: they are downloaded at test time and not shipped or
  redistributed.
