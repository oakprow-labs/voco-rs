## PR #6 — 2026-12-15

Chosen: the `voco-vad` crate with no `voco-core` dependency, a synchronous `Vad` trait returning a 0 to 1 score, the pure-Rust `earshot` 2.0.0 backend (MIT OR Apache-2.0; 16 kHz only, 16 ms frames) and an `Endpointer` over it. Voiced means score `>=` threshold; durations become whole frames by `ceil`, at least 1, compared with `>=`; shorter silence is bridged; `finish` closes open speech. Defaults (threshold 0.5, min speech 96 ms, min silence 320 ms) are a starting point for M4a to tune. Rejected: shipping Silero behind a feature flag, because a flag does not settle whether the weights may be used commercially (repository LICENSE says MIT, README badge says CC BY-NC 4.0), so the "Silero licence question closed" part of M4's acceptance stays open. `#![allow(dead_code)]` is used only in the shared test module.

Every item's rejected alternative is in the [M4 "Chosen in M4" table](../api-m4.md#chosen-in-m4).

Sources: [PR #6](https://github.com/oakprow-labs/voco-rs/pull/6); [api-m4.md](../api-m4.md); [spec.md](../spec.md) sections 3.3, 6.2, 7 and 8 (M4); [earshot](https://crates.io/crates/earshot).

Revisit: the defaults, when the M4a clip set measures them; Silero, when its licence is settled ([enhancements.md](../enhancements.md)).
