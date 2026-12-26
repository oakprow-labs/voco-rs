# 164. Rate a feature by what CI runs, and place the new rows

Status: accepted, 2026-12-24.

## Context

[PROGRESS.md](../PROGRESS.md) stood at a commit from 2026-12-20. Pull requests #133 to #163 added the first speech backends, two engines, a text chunker, the `voco` program and a microphone test. Several of them proposed rows for the page. Some of those rows did not fit the page's own "States" section, or overlapped.

## Decision

- **A test with a real model that CI skips counts as unchecked.** The tests of [Phonon](../../crates/voco-tts-phonon/tests/real_model.rs) and [WeNet](../../crates/voco-stt-wenet/tests/real_model.rs), and that of [`voco talk` with both](../../crates/voco-cli/tests/real_models.rs), pass in CI without running a model. The row of the pinned real clips is rated in the same way. WeNet is one step lower, at partial, because it is temporary and in no release yet ([ADR 0145](0145-wenet-is-temporary-and-stays-out-of-releases-for-now.md)).
- **The text chunker and the half-duplex engine are under Core and turns.** They work with any speech backend and are not backends themselves.
- **One row for [#154](https://github.com/oakprow-labs/voco-rs/pull/154) and [#157](https://github.com/oakprow-labs/voco-rs/pull/157).** Both are about what interrupts a reply being the next turn. What is said over a reply that fails, from [#161](https://github.com/oakprow-labs/voco-rs/pull/161), is in it too.
- **No row for the Phonon run loop, the microphone test and `Fbank`.** The test of the run loop is in [`src/run/tests.rs`](../../crates/voco-tts-phonon/src/run/tests.rs), and the page counts only tests under `tests/`. The microphone test ([ADR 0146](0146-a-microphone-test-to-run-by-hand-in-its-own-crate.md)) is a tool for testing. `Fbank` is a part of the WeNet backend.
- **One row for [#162](https://github.com/oakprow-labs/voco-rs/pull/162), at unchecked.** It covers refused server addresses, and replies that the model refused (Anthropic) or the content filter stopped (OpenAI-compatible). Those replies come from a scripted server that stands in for the provider. The `refusal` text of OpenAI is not read ([ADR 0162](0162-refuse-server-addresses-that-are-not-used-as-given.md)), so the row does not claim it.

## Rejected

- "Verified" for the real models, as [#142](https://github.com/oakprow-labs/voco-rs/pull/142) and [#144](https://github.com/oakprow-labs/voco-rs/pull/144) proposed: a green CI run would then seem to show something that it did not run.
- The chunker and the engine under Speech backends, as [#138](https://github.com/oakprow-labs/voco-rs/pull/138) and [#139](https://github.com/oakprow-labs/voco-rs/pull/139) proposed: two verified rows would raise the score of an area whose real models CI never runs.
- A row each for #154 and #157: one behaviour would count twice in the score.
- A row for the Phonon run loop, as [#141](https://github.com/oakprow-labs/voco-rs/pull/141) proposed: it would need another rule for which tests count.
- A row for the microphone test or for `Fbank` (author's own): the page has no rows for test helpers, and a part of a backend would count twice.
- Two rows for #162, with the address check at verified (author's own): it would raise the score of Middles for a check of the settings.
- A row for hiding keys and passwords, from [#160](https://github.com/oakprow-labs/voco-rs/pull/160) (author's own): it corrects a leak in five crates and is not a feature of one area.

## Consequences

- The score is 57%, with 77 rows in 13 areas.
- The rows of the real models stay at unchecked or lower, however good their results by hand are.
- Revisit: CI or the nightly job runs a real model against labelled clips; raise the row in [PROGRESS.md](../PROGRESS.md). Cheap to change, but the job itself needs a change to a protected workflow file.
- Revisit: the owner picks the final speech-to-text model, or releases WeNet; change its row in [PROGRESS.md](../PROGRESS.md). Cheap to change.
- Revisit: the run loop of Phonon gets a test under `tests/`; add a row for it then. Cheap to change.
- Revisit: the engines get an area of their own; move their rows in [PROGRESS.md](../PROGRESS.md) and the notes in the README. Cheap to change, but it moves the score, because every area counts the same.

## Sources

- [PROGRESS.md](../PROGRESS.md), "States" and "Score"; [progress_map.rs](../../crates/voco-core/tests/progress_map.rs)
- [ADR 0081](0081-progress-map-from-one-file.md) and [ADR 0118](0118-peer-checked-rates-below-verified.md)
- [stt-wenet.md](../stt-wenet.md) and [tts-phonon.md](../tts-phonon.md)
