## PR #59 — 2026-12-16

Chosen: for 0.1.0, document the `earshot` behaviour on non-finite samples as observed, in [docs/api-m4.md](../api-m4.md) ("Known limitation: non-finite samples") and [docs/known-limits.md](../known-limits.md): `EarshotVad::process` returns `Ok` with a score in 0.0 to 1.0, because earshot's conversion to 16-bit reads NaN as a zero sample and clamps ±infinity to full scale.

Rejected (author's own): a `VadError::NonFiniteSample` returned by `process` now. It is a new error shape, which is GP's call, and is planned for 0.2.0. Mapping a non-finite frame to the existing `VadError::Backend`: it would hide the cause behind a backend failure.

Chosen: credit LibriSpeech and MUSAN in NOTICE, in the form of the LibriTTS entry; both are CC BY 4.0 and fetched by the real-data tests. The reasons and the licence pages are in the `Edit (2026-12-16)` paragraph of [PR-52.md](0052-credit-datasets-in-notice.md).

Chosen: a Mid event over `voco_wire::MAX_LINE_BYTES` at seq `u64::MAX`, which ends the turn with no replacement error event because no seq above `u64::MAX` exists (`checked_add` in `record`, `crates/voco-mcp/src/session.rs`), is a documented limit ([docs/api-m5a.md](../api-m5a.md), [docs/enhancements.md](../enhancements.md)), not a code change during the freeze. It is unreachable in practice: a producer would have to emit 2^64 - 1 events in one turn. Found by the 0.1.0 freeze stress rerun on 26498d3.

Rejected (author's own): a checked add in `drive_mid` as a freeze fix. It is the recommended fix, but a code change reopens the stress run for a case no producer can reach.

Chosen: earshot's white-noise false start (amplitude 0.1 scored as speech for about 144 ms, https://github.com/pykeio/earshot/issues/9) is listed in docs/known-limits.md for 0.1.0, as [PR-23.md](0023-vad-test-allows-a-later-stop.md) recorded when the hiss test was ignored.

Revisit: when `VadError` gains `NonFiniteSample` (0.2.0, after GP's decision on the error shape), check samples in `EarshotVad::process` and drop the known-limits entry; additive, since `VadError` is `#[non_exhaustive]`. When the voco-mcp seq handling is next touched, take the checked add in `drive_mid` from the enhancements entry; cheap, internal. If earshot is replaced or fixed, remove the hiss known limit with the `#[ignore]`.

Chosen: leave the conflict-team merge commit 1ae6278 without the release `Co-Authored-By: Claude` line, and flag it in the PR body. Rejected: amending it, which would rewrite pushed history and need a force-push, which the rules forbid. Not reversible without that rewrite; the cost is one commit whose trailer differs.

Edit (2026-12-17): the planned `VadError::NonFiniteSample` is built in PR #82, provisionally until GP approves the error's shape. The non-finite known limit is removed there.
