<div align="center">

# voco-rs

**A full-duplex voice pipeline for AI, written in Rust: connect the speech-to-text, LLM and text-to-speech models of your choice.**

[![CI](https://github.com/oakprow-labs/voco-rs/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/oakprow-labs/voco-rs/actions/workflows/ci.yml)
[![OpenSSF Best Practices](https://www.bestpractices.dev/projects/18861/badge)](https://www.bestpractices.dev/projects/18861)
[![Licence: Apache-2.0](https://img.shields.io/badge/licence-Apache--2.0-blue.svg)](LICENSE)
![Rust 2024](https://img.shields.io/badge/rust-2024_edition-orange.svg)
![Status: pre-alpha](https://img.shields.io/badge/status-pre--alpha-red.svg)

[Spec](docs/spec.md) · [Status](docs/STATUS.md) · [Live progress](https://github.com/oakprow-labs/voco-rs/blob/gpullela/dev/README.md#status) · [Plan](docs/plan.md) · [Decisions](docs/adr/) · [Enhancements](docs/enhancements.md)

</div>

> [!WARNING]
> voco-rs is a pre-alpha project and a work in progress. Its API changes
> without notice, nothing is published, and it is not ready for use. The
> command-line tool only hears recorded files, not a microphone, the only
> speech-to-text and text-to-speech backends are provisional, and the real
> audio device backend has not been validated on hardware.

voco-rs is meant to let a program listen, think and speak at once: the user can
interrupt the agent, and the agent hears and answers while it is still talking.
The design is in [docs/spec.md](docs/spec.md). What exists today:

- **Plug-in boundaries.** `Stt`, `Mid` and `Tts` are traits, and `Capabilities`
  says what a middle component handles, so a text-only middle gets STT and TTS
  inserted and an audio-in, audio-out one does not.
- **Turn handling.** An event bus numbers events with a turn id and a sequence
  number, a turn manager runs the turn state machine, and cancelling a turn
  stops its late events.
- **Audio engine.** A playback buffer whose counter tracks the frames handed
  to the speaker, resampling to 16 kHz, a fake device on a virtual clock, and
  an experimental `cpal` backend behind an off-by-default feature. The
  10-minute loopback check passes on the fake device; the hardware run is
  deferred to a [validation day](docs/manual-validation.md).
- **Voice activity detection.** A `Vad` trait and a silence endpointer on top.
  The current `earshot` backend's training data is undocumented; releases use
  it until our own VAD replaces it.
- **A temporary speech-to-text backend.** `voco-stt-wenet` transcribes
  English with WeNet's streaming model on the CPU, from model files you
  download yourself. It is not the final pick and is
  [held back from releases](docs/stt-wenet.md#temporary-and-held-back-from-releases)
  for now.
- **A provisional text-to-speech backend.** `voco-tts-phonon` speaks English
  with the Phonon 31m model on the CPU, from model files you download
  yourself; see [tts-phonon.md](docs/tts-phonon.md).
- **Test data.** A manifest of pinned real clips (LibriSpeech, LibriTTS,
  LJ Speech, MUSAN and AMI) with SHA-256 checksums, fetched at test time by our
  own download client and cached outside the repository. Only small generated
  clips are committed; AMI clips are used in tests only. Credits are in [NOTICE](NOTICE).
- **Tested with fakes.** Scripted STT and TTS and echo middles run whole
  conversations in the tests, with no network or audio device.
- **Few dependencies.** Licences are limited to MIT, Apache-2.0, BSD, ISC, Zlib
  and Unicode-3.0, and `cargo deny` checks them.

## Status

voco-rs is pre-alpha. What works today, on fake backends and a fake audio
device: turns, the event bus and cancellation, the audio engine, voice activity
detection, barge-in that keeps the text of the audio that finished
playing, overlap handling, speculative generation, a latency benchmark, an echo canceller backend (optional,
`sonora`) and an out-of-process adapter over stdio. Coded but checked only
against fakes and scripted servers: the Anthropic and OpenAI-compatible
middles, the wire format and C ABI, the MCP and AG-UI integrations, and the
WebSocket adapter transport and host. The WeNet speech-to-text and Phonon
text-to-speech backends are tested on fake models in CI; their tests with the
real models run only where the model files are. Not yet: the spec's
speech-to-text and text-to-speech backends, language bindings, the demo app, a
client-facing WebSocket and the speculator in the async engine.

Current focus: the first speech backends (M6), alongside the remaining
bindings and agent-framework adapters.

<p align="center">
  <a href="docs/PROGRESS.md"><img src="docs/progress/score.svg" alt="Progress score, from docs/PROGRESS.md"></a>
</p>

<p align="center">
  <a href="docs/PROGRESS.md">
    <picture>
      <source media="(prefers-color-scheme: light)" srcset="docs/progress/map-light.svg">
      <img src="docs/progress/map-dark.svg" alt="Progress map: one tile per feature of docs/PROGRESS.md, coloured by state" width="900">
    </picture>
  </a>
</p>

Each tile is one feature of [docs/PROGRESS.md](docs/PROGRESS.md), and each
area gets the same space, as it does in the score. Dark green is verified
against an independent reference, mid green peer-checked against a reference we
wrote ourselves (a stdlib Python peer, parser or caller), pale green coded but
checked only against voco-rs itself or a fake of the outside system it talks
to, orange partial, red known wrong answers, grey
missing. An area's state comes from its score: Works from 85%, Mostly works
from 60%, Partial below that, Missing at 0.

| Area | State | Notes |
|---|---|---|
| Core and turns | Works | Traits, `Capabilities`, scripted fakes, the event bus, the turn manager, cancellation, the text chunker and the half-duplex engine, on scripted stages |
| Audio engine | Mostly works | Playback counter, resampling and a ten-minute loopback on the fake device. The `cpal` backend has not run on hardware |
| VAD | Mostly works | Silence endpointing and `earshot`. Its training data is undocumented, and loud hiss scores as speech |
| Test data | Works | Manifest, checksums, readers and our own download client. The real clips are fetched only in the nightly job |
| Middles | Mostly works | Anthropic and OpenAI-compatible streaming, tested against stdlib Python peers that check the request and replay the documented stream, never a real API. Earlier turns, and refused or filtered replies, were tested only against scripted servers |
| Bindings | Partial | The JSON wire format and a provisional C ABI. No Python, Node, WASM, Swift or Kotlin package yet |
| Agent integrations | Partial | An MCP server and AG-UI mapping (partial transcripts and playback progress included), on fake backends. No framework adapter yet |
| Speech backends | Partial | The temporary [WeNet](docs/stt-wenet.md) speech-to-text, held back from releases, and the provisional [Phonon](docs/tts-phonon.md) text-to-speech, not the spec's sherpa-onnx and Kokoro (M6). CI does not run the real models |
| Command line | Partial | [`voco talk`](docs/cli.md) over recorded files, with stand-ins or the two speech models. No live microphone, and no real language model tried yet |
| Demo app | Missing | M6a comes after M6 |
| Full duplex | Mostly works | Barge-in, far-end tap, overlap handling, speculation with speculative TTS, an engine that listens during replies and answers what interrupts, on scripted transcripts, and the optional `sonora` echo canceller on synthetic echo. Double talk is unmeasured, and the speculator is not in the async engine |
| Turn end and latency | Partial | End-of-turn hold logic, the tracer and a replay benchmark. No turn-end model, and only rough figures from one cloud machine, without a language model |
| Adapter and transport | Mostly works | Python sample STT, TTS and Mid run as child processes with cancel, and a WebSocket transport and host work on loopback against scripted peers. No client-facing WebSocket, Opus or speech-to-speech crate yet |

[docs/PROGRESS.md](docs/PROGRESS.md) gives the evidence for every tile and how
the score is weighted.

Work lands on `gpullela/dev` first, and the
[Status section of its README](https://github.com/oakprow-labs/voco-rs/blob/gpullela/dev/README.md#status)
is the live view. [docs/STATUS.md](docs/STATUS.md) describes the last release,
because only the release step updates it. [docs/plan.md](docs/plan.md) is the
checklist this table follows. [docs/known-limits.md](docs/known-limits.md) lists
the known limits of each release; those of newer work are in
[docs/enhancements.md](docs/enhancements.md).

## How it fits together

| Crate | Holds |
|---|---|
| [`voco-core`](crates/voco-core) | The traits, `Capabilities`, events, the event bus, the turn manager, and the scripted fakes and conversation harness used in tests |
| [`voco-audio`](crates/voco-audio) | The audio engine: `AudioDevice` trait, `FakeDevice`, `PlaybackBuffer` with its played-frame counter, `Resampler` and `AudioEngine`; `CpalDevice` and `CpalInput` (a microphone alone) behind the experimental `cpal` feature |
| [`voco-vad`](crates/voco-vad) | The `Vad` trait, `EarshotVad`, the silence `Endpointer` and the end-of-turn hold logic |
| [`voco-engine`](crates/voco-engine) | `HalfDuplexEngine`: a spoken conversation, one side at a time, over any `Stt`, `Mid` and `Tts`. `FullDuplexEngine`: also listens while it speaks, through an `Aec`, and pauses the reply for a sound. Words end the reply and are the next turn. Both are tested on fakes |
| [`voco-tts-phonon`](crates/voco-tts-phonon) | A text-to-speech stage for the Phonon 31m English model on the CPU; the model files are yours to download, see [tts-phonon.md](docs/tts-phonon.md) |
| [`voco-testdata`](crates/voco-testdata) | The test-data manifest, checksums, cache and download client, and WAV and FLAC readers |
| [`voco-aec`](crates/voco-aec) | The `Aec` trait, a pass-through fake, the reframer and the optional `sonora` AEC3 backend |
| [`voco-stt-wenet`](crates/voco-stt-wenet) | A speech-to-text stage for WeNet's streaming English model on the CPU, and its log-mel features (`Fbank`); temporary and [held back from releases](docs/stt-wenet.md#temporary-and-held-back-from-releases); the model files are yours to download, see [stt-wenet.md](docs/stt-wenet.md) |
| [`voco-mic-test`](crates/voco-mic-test) | A test to run by hand: read ten lines into a real microphone and see which words speech-to-text got wrong; see [mic-test.md](docs/mic-test.md) |
| [`voco-mid-anthropic`](crates/voco-mid-anthropic), [`voco-mid-openai-compat`](crates/voco-mid-openai-compat) | Streaming `Mid` implementations for the Anthropic Messages and OpenAI-compatible chat completions APIs |
| [`voco-wire`](crates/voco-wire) | The provisional versioned JSON wire format for events |
| [`voco-ffi`](crates/voco-ffi) | The safe session facade under the C ABI, over a scripted conversation; meant to be shared by the later bindings |
| [`voco-capi`](crates/voco-capi) | A C ABI over a scripted conversation |
| [`voco-mcp`](crates/voco-mcp), [`voco-agui`](crates/voco-agui) | An MCP server for voice sessions, and AG-UI events mapped from the event bus |
| [`voco-adapter`](crates/voco-adapter) | The out-of-process adapter that runs an STT, TTS or Mid backend as a child process over stdio or over WebSocket, and a WebSocket host that serves one |
| [`voco-cli`](crates/voco-cli) | The `voco` command: a conversation over recorded files, one side at a time, with the WeNet and Phonon models and an OpenAI-compatible server, or with stand-ins for them, and a report of how fast it answers; see [cli.md](docs/cli.md) |
| [`voco-test-sse`](crates/voco-test-sse) | A scripted fake SSE server for tests |

Every crate sets `publish = false`; none is released. The planned crates and
their layout are in section 7 of the [spec](docs/spec.md).

## Roadmap

```mermaid
flowchart LR
    m1["M1<br/>traits, fakes ✅"] --> m2["M2<br/>turns, cancel ✅"]
    m1 --> m3["M3<br/>audio engine ✅"]
    m1 --> m4["M4<br/>VAD ✅"]
    m4a["M4a, M4b<br/>test data ✅"] --> m4
    m1 --> m5["M5<br/>Mid crates ✅"]
    m1 --> m3b["M3b<br/>bindings 🚧"]
    m3 --> m6["M6<br/>first backends 🔜"]
    m4 --> m7
    m2 --> m7
    m6 --> m7["M7<br/>full duplex 🚧"]
    m7 --> m8["M8<br/>overlap ✅"]
    m8 --> m9["M9<br/>latency 🚧"]
```

M1, M2, M3, M4, M4a, M4b, M5 and M8 are done (✅); M3's hardware run is deferred. The bindings
(M3b), full duplex (M7) and latency (M9) are in progress (🚧), with their first
parts merged on the fake backends. The first STT and TTS backends of the spec
(M6) are planned (🔜); beside them stand the temporary WeNet STT backend and the
provisional Phonon TTS backend.
The arrows are a simplified reading of the order, not a checked dependency list; every milestone's acceptance check is in
section 8 of the [spec](docs/spec.md), and [docs/plan.md](docs/plan.md) lists
them all.

## Building and testing

Use the stable Rust toolchain. On Linux, `--all-features` also needs the ALSA
development package for the optional `cpal` feature: `libasound2-dev` on Debian
and Ubuntu, `alsa-lib-devel` on Fedora, `alsa-lib` on Arch. Without it, leave
out `--all-features`; only the code for real microphones and speakers is then
not checked.

The tests also need Python 3 on `PATH` as `python3`. Without it some
`voco-adapter` tests fail, and the tests that check against a Python program
skip themselves but still count as passed. `cargo deny` is a separate tool:
`cargo install --locked cargo-deny` installs it.

CI runs:

```bash
cargo fmt --all --check
```

```bash
cargo clippy --all-targets --all-features -- -D warnings
```

```bash
cargo test --workspace --all-features
```

```bash
cargo deny check licenses bans sources
```

Once a week, [scorecard.yml](.github/workflows/scorecard.yml) also runs the
[OpenSSF Scorecard](https://github.com/ossf/scorecard) supply-chain checks on
`main`.

## Contributing and licence

Report bugs and ask for features in the
[GitHub issues](https://github.com/oakprow-labs/voco-rs/issues). Report security
problems privately, as [SECURITY.md](SECURITY.md) says. To contribute, see
[CONTRIBUTING.md](CONTRIBUTING.md) and [CLA.md](CLA.md).

voco-rs is open source under the [Apache License 2.0](LICENSE). In short:
anyone may use, change and share it, including in closed and commercial
products. Whoever passes it on includes the licence text, keeps the copyright
and attribution notices and [NOTICE](NOTICE), and marks the files they changed.
It includes a patent licence, which ends for anyone who brings a patent lawsuit
claiming that voco-rs infringes. The [LICENSE](LICENSE) text is what applies.

The licence covers the code only. Speech models and test data belong to others
and keep their own terms; see [NOTICE](NOTICE). Versions published earlier keep
the licence they were published under.

The API notes are [M1](docs/api-m1.md), [M2](docs/api-m2.md),
[M3](docs/api-m3.md), [M3b wire format](docs/api-m3b-wire.md),
[M3b session facade](docs/api-m3b-ffi.md), [M4](docs/api-m4.md),
[M4a](docs/api-m4a.md), [M5](docs/api-m5.md), [M5a](docs/api-m5a.md),
[M7](docs/api-m7.md), [M8](docs/api-m8.md), [M8a](docs/api-m8a.md),
[M8b](docs/api-m8b.md), [M9](docs/api-m9.md) and [M9a](docs/api-m9a.md).

---

Oakprow™ is the software arm of [Tiphys Labs™](https://github.com/tiphyslabs). See [TRADEMARKS.md](TRADEMARKS.md).
