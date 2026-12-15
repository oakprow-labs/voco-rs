# Plan

Milestone checklist, derived from section 8 of [spec.md](spec.md). The spec
holds each milestone's full text and acceptance check; this file only tracks
what is done. Pick the next unchecked milestone whose predecessors it needs are
checked, and tick its box in the PR that finishes it.

Each milestone is sized so a pull request can be reviewed properly. If one
grows past that, split it into two PRs rather than one large one.

An API note per milestone (`api-m<n>.md`) records the names and shapes chosen
in it; the notes are listed in [README.md](README.md).

- [x] **M0. Repo hygiene.** merged: licence, `deny.toml` and CI are in the repo.
- [x] **M1. Workspace scaffold, core traits, fake backends.** merged in #3.
- [x] **M2. Event bus, turn manager, cancellation.** merged in #4.
- [ ] **M3. Audio engine.** engine, playback buffer, resampler and fake device merged in #7; the `cpal` device backend and the hardware loopback check are still to come.
- [ ] **M3b. Bindings.**
- [ ] **M4. VAD.** `Vad` trait, earshot backend and silence endpointer merged in #6. Open: the owner asked (2026-12-15) for a backend whose training data is documented to replace earshot (see [api-m4.md](api-m4.md)).
- [ ] **M4a. Test data.**
- [ ] **M5. Anthropic and OpenAI-compatible Mid crates.** in flight on `work/m5-mid-compat`.
- [ ] **M5a. Agent integrations.**
- [ ] **M6. First STT backend.**
- [ ] **M6a. Demo app.**
- [ ] **M7. Full-duplex.**
- [ ] **M8. Overlap handling.**
- [ ] **M8a. Turn-end prediction.**
- [ ] **M8b. Speculative generation.**
- [ ] **M9. Latency tracer and benchmark.**
- [ ] **M9a. Out-of-process adapter.**
- [ ] **M10. WebSocket client transport.**
- [ ] **M11. Fallback STT, docs and NOTICE.**
