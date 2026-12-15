# Plan

Milestone checklist, derived from section 8 of [spec.md](spec.md). The spec
holds each milestone's full text and acceptance check; this file only tracks
what is done. Pick the next unchecked milestone whose predecessors it needs are
checked, and tick its box in the PR that finishes it.

Each milestone is sized so a pull request can be reviewed properly. If one
grows past that, split it into two PRs rather than one large one.

An API note per milestone (`api-m<n>.md`) records the names and shapes chosen
in it; the notes are listed in [README.md](README.md).

Releases go from `gpullela/dev` to `main`: 0.1.0 once M3 and M4 are done, then a
minor release (0.x.0) for each later major milestone. Releases stay pre-1.0
(alpha or beta) until the public API is settled; when to release 1.0.0 is a
separate decision.

- [x] **M0. Repo hygiene.** merged: licence, `deny.toml` and CI are in the repo.
- [x] **M1. Workspace scaffold, core traits, fake backends.** merged in #3.
- [x] **M2. Event bus, turn manager, cancellation.** merged in #4.
- [ ] **M3. Audio engine.** engine, playback buffer, resampler and fake device merged in #7, the `cpal` device backend in #13. The hardware loopback check is deferred to a validation day, proposed for 2026-12-22, by GP's decision of 2026-12-15; its steps are in [manual-validation.md](manual-validation.md). For 0.1.0 the fake-device loopback tests count (`crates/voco-audio/tests/engine.rs` and `tests/loopback.rs`), and `cpal` stays an off-by-default feature marked experimental until the hardware check passes.
- [ ] **M3b. Bindings.**
- [ ] **M4. VAD.** `Vad` trait, earshot backend and silence endpointer merged in #6. Open: earshot's training data is undocumented, and a replacement is under evaluation (see [api-m4.md](api-m4.md)). 0.1.0 ships on earshot by GP's decision of 2026-12-15, with the undocumented training data stated in the release notes, until our own VAD replaces it ([enhancement 4B](enhancements.md#4b-an-open-vad-model-trained-on-data-we-disclose)). M4 stays open while M4b's real clips wait on GP's answers about AMI's consent terms, the clip source and the nightly job.
- [x] **M4a. Test data.** merged in #14.
- [ ] **M4b. Real-data test clips.** Fill the bundled manifest of `voco-testdata` with a few dozen pinned real clips: our own small HTTPS download client on the hyper and rustls crates M5 already uses (not `hf-hub`), a chosen clip source, a reading of AMI's consent documents, and the two tests in `crates/voco-testdata/tests/bundled_real_data.rs` passing with `VOCO_REAL_DATA=1`. Split out of M4a (GP, 2026-12-15); its spec row is in section 8 (#16).
- [x] **M5. Anthropic and OpenAI-compatible Mid crates.** merged in #9.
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
