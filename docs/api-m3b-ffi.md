# M3b API note: the safe session facade (voco-ffi)

Status: provisional. Working names with no stability promise; nothing is published. The bindings for Python and Node will bind this crate directly, and the C ABI in `voco-capi` wraps it.

## Names

| Item | Shape |
|---|---|
| crate `voco-ffi` (path `voco_ffi`) | safe Rust, no `unsafe` (workspace `unsafe_code = "forbid"`) |
| `Session::scripted() -> Session` | runs the M1 scripted conversation (`ScriptedStt`, `EchoMid`, `ScriptedTts`) |
| `feed(&mut self, AudioFrame) -> Result<(), SessionError>` | appends input; `BadState` after `finish` |
| `finish(&mut self) -> Result<(), SessionError>` | ends input and runs the conversation, blocking the calling thread (`futures::executor::block_on`); `BadState` when called twice |
| `cancel(&mut self)` | idempotent; drops queued events and audio. Before `finish`, later input is accepted and the session yields no events; after it, input is `BadState` |
| `peek_event(&self) -> Option<&str>` | next event as one wire-format JSON line ([api-m3b-wire.md](api-m3b-wire.md)), without its newline; stays queued |
| `pop_event(&mut self)` | drops the next event |
| `audio(&self, id: u64) -> Option<&AudioFrame>` | the frame an event's `"audio":{"id":N,...}` refers to; `None` for an unknown id, including ids past `usize::MAX` |
| `impl Debug for Session` | a state summary (`finished`, `cancelled`, `input_frames`, `queued_events`, `audio_frames`), never the samples; the field list is not a stable format |
| `SessionError` (`#[non_exhaustive]`) | `BadState(&'static str)`, `Backend(String)`; `Display` as `bad state: ...` and `backend error: ...`; implements `std::error::Error` |

The events joined with newlines equal `crates/voco-wire/tests/golden/fake_conversation.jsonl` byte for byte (`crates/voco-ffi/tests/session.rs`).

## Where the names come from

- `voco-ffi`: GP's M3b answer of 2026-12-15, item 4 ("voco-ffi stays unsafe-free"), and the layering in the draft for the bindings, a working note that is not in this repository. The spec names no such crate. The decision is [ADR 62](adr/0062-shared-safe-crate-for-bindings.md).
- `Session` and its methods, and `SessionError` with its two variants: ours, unchanged from the private module that was `crates/voco-capi/src/session.rs` (PR #21). New here: the types are public, `SessionError` is `#[non_exhaustive]` and has `Display` and `std::error::Error`, and `Session` has a sample-free `Debug`.

## How voco-capi maps the errors

`BadState` becomes `VOCO_ERR_BAD_STATE` and `Backend` becomes `VOCO_ERR_BACKEND`, each with its inner text as the error message, as before. A variant added later maps to `VOCO_ERR_BACKEND` with its `Display` text until it gets its own code. No C symbol, header item or error code changed.

## Rejected

- Keeping the session private in `voco-capi` and copying it into each binding: the copies would drift (ours).
- Python and Node binding the C surface of `voco-capi`: loses typed errors and costs a C round trip per event (from the same draft).
- A tokio runtime, threads, a `next_event` timeout or callbacks now: rejected in PR #21 until a real backend or async host needs them; not retried.
- The session in `voco-core`: it would put binding-shaped API into the core (ours).
