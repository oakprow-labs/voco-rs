<div align="center">

# voco-rs

**A full-duplex voice pipeline for AI, written in Rust: connect the speech-to-text, LLM and text-to-speech models of your choice.**

[![CI](https://github.com/oakprow-labs/voco-rs/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/oakprow-labs/voco-rs/actions/workflows/ci.yml)
[![Licence: Apache-2.0](https://img.shields.io/badge/licence-Apache--2.0-blue.svg)](LICENSE)
![Rust 2024](https://img.shields.io/badge/rust-2024_edition-orange.svg)
![Status: pre-alpha](https://img.shields.io/badge/status-pre--alpha-red.svg)

[Spec](docs/spec.md) · [Status](docs/STATUS.md) · [Live progress](https://github.com/oakprow-labs/voco-rs/blob/gpullela/dev/docs/STATUS.md) · [Plan](docs/plan.md) · [Decisions](docs/decisions/) · [Enhancements](docs/enhancements.md)

</div>

> [!WARNING]
> voco-rs is a pre-alpha project and a work in progress. Its API changes
> without notice, nothing is published, and it is not ready for use. There is
> no audio, no real speech or language model backend and no command-line tool yet.

voco-rs is meant to let a program listen, think and speak at once: the user can
interrupt the agent, and the agent hears and answers while it is still talking.
The design is in [docs/spec.md](docs/spec.md). What exists today:

- **Plug-in boundaries.** `Stt`, `Mid` and `Tts` are traits, and `Capabilities`
  says what a middle component handles, so a text-only middle gets STT and TTS
  inserted and an audio-in, audio-out one does not.
- **Turn handling.** An event bus numbers events with a turn id and a sequence
  number, a turn manager runs the turn state machine, and cancelling a turn
  stops its late events.
- **Voice activity detection.** A `Vad` trait and a silence endpointer on top.
  The current `earshot` backend's training data is undocumented; 0.1.0 uses it
  until our own VAD replaces it.
- **Tested with fakes.** Scripted STT and TTS and echo middles run whole
  conversations in the tests, with no network or audio device.
- **Few dependencies.** Licences are limited to MIT, Apache-2.0, BSD, ISC, Zlib
  and Unicode-3.0, and `cargo deny` checks them.

## At a glance

| | Feature | Where |
|:-:|---|---|
| ✅ | Licence, `deny.toml` allow-list, CI | M0 |
| ✅ | Workspace, `Stt`/`Mid`/`Tts` traits, `Capabilities`, fake backends | M1 |
| ✅ | Event bus, turn manager, cancellation | M2 |
| 🚧 | Audio engine: playback buffer with played-frame counter, resampling to 16 kHz and fake device merged, and the `cpal` device backend behind the off-by-default `cpal` feature. The backend is experimental, not yet validated on hardware: that check waits for a [validation day](docs/manual-validation.md) | M3 |
| 🚧 | VAD and silence endpointing. The `Vad` trait and the endpointer are merged; the `earshot` backend's training data is undocumented. 0.1.0 uses it until our own VAD replaces it | M4 |
| ✅ | Anthropic and OpenAI-compatible streaming middle crates, merged in #9 | M5 |
| 🔜 | Bindings (C, Python, Node, WASM), test data, agent integrations, first STT and TTS backends | M3b, M4a, M5a, M6 |
| 💤 | Full-duplex barge-in, overlap handling, turn-end prediction, speculative generation, latency tracer, adapters, WebSocket, fallback STT | M6a to M11 |

[docs/STATUS.md](docs/STATUS.md) has the details as of this branch. Work in
progress lands on `gpullela/dev` first; its
[STATUS.md](https://github.com/oakprow-labs/voco-rs/blob/gpullela/dev/docs/STATUS.md)
is the live view, and [docs/plan.md](docs/plan.md) is the checklist this table
follows. [docs/known-limits.md](docs/known-limits.md) lists the known limits of
the next release.

## How it fits together

| Crate | Holds |
|---|---|
| [`voco-core`](crates/voco-core) | The traits, `Capabilities`, events, the event bus, the turn manager, and the scripted fakes and conversation harness used in tests |
| [`voco-audio`](crates/voco-audio) | The audio engine: `AudioDevice` trait, `FakeDevice`, `PlaybackBuffer` with its played-frame counter, `Resampler` and `AudioEngine`; `CpalDevice` behind the experimental `cpal` feature |
| [`voco-vad`](crates/voco-vad) | The `Vad` trait, `EarshotVad` and the silence `Endpointer` |

Every crate sets `publish = false`; none is released. The planned crates and
their layout are in section 7 of the [spec](docs/spec.md).

## Roadmap

```mermaid
flowchart LR
    m1["M1<br/>traits, fakes ✅"] --> m2["M2<br/>turns, cancel ✅"]
    m1 --> m3["M3<br/>audio engine 🚧"]
    m1 --> m4["M4<br/>VAD 🚧"]
    m1 --> m5["M5<br/>Mid crates ✅"]
    m1 --> m3b["M3b<br/>bindings 🔜"]
    m3 --> m6["M6<br/>first backends 🔜"]
    m4 --> m7
    m2 --> m7
    m6 --> m7["M7<br/>full duplex 💤"]
    m7 --> m8["M8<br/>overlap 💤"]
    m8 --> m9["M9<br/>latency 💤"]
```

M1, M2 and M5 are done (✅). M3 and M4 are in progress (🚧). The bindings
(M3b) are planned (🔜). Full duplex and everything after it come later (💤).
The arrows are a simplified reading of the order, not a checked dependency list; every milestone's acceptance check is in
section 8 of the [spec](docs/spec.md), and [docs/plan.md](docs/plan.md) lists
them all.

## Building and testing

Use the stable Rust toolchain. CI runs:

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

## Contributing and licence

See [CONTRIBUTING.md](CONTRIBUTING.md) and [CLA.md](CLA.md). Security reports:
[SECURITY.md](SECURITY.md). voco-rs is licensed under [Apache-2.0](LICENSE).

[docs/STATUS.md](docs/STATUS.md) is the source of truth for progress, and the
API notes are [M1](docs/api-m1.md), [M2](docs/api-m2.md) and
[M4](docs/api-m4.md).
