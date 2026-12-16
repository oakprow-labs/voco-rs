# Changelog

What landed on `gpullela/dev`, grouped by release. The reasons behind a change
are in [docs/decisions/](docs/decisions/) (from now on, one file per PR) and in
the per-milestone API notes, [docs/api-m1.md](docs/api-m1.md) and its
siblings.

The changelog is written once per release, from the merged pull requests
(`gh pr list --state merged --base gpullela/dev`), not by each PR: a line added
at the top by every PR would make every PR in flight conflict. PRs into
`gpullela/dev` do not touch this file.

## Unreleased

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
