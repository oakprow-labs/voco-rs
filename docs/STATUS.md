# Status

The release step updates this file; PRs into `gpullela/dev` do not. Keep one
short line per item. The milestone checklist is [plan.md](plan.md), known limits
are in [enhancements.md](enhancements.md), and the design is
[spec.md](spec.md).

## Milestones

- [x] M0, repo hygiene: licence (Apache-2.0), `deny.toml` and CI are in place
- [x] M1, scaffold, core traits and fakes: merged in #3
- [x] M2, event bus, turn manager, cancellation: merged in #4
- [ ] M3, audio engine: engine, playback buffer, resampler and fake device merged in #7; `cpal` backend still to come
- [ ] M4, VAD and endpointing: merged in #6 except the Silero licence question
- [ ] M5, streaming Mid crates: in flight on `work/m5-mid-compat`
- [ ] M3b, M4a, M5a, M6 to M11: not started

Milestones done: 3 of 18 in [plan.md](plan.md) (M0, M1, M2).

## Crates

- `voco-core`: traits, `Capabilities`, event bus, turn manager, fakes
- `voco-vad`: `Vad` trait, `EarshotVad`, silence `Endpointer`

## Tests

Test count: measured at release (run `cargo test --workspace` on the release
commit and record the number here).

## Docs

Per-milestone API notes: [M1](api-m1.md), [M2](api-m2.md), [M4](api-m4.md).
