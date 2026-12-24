# 145. WeNet is temporary and stays out of releases for now

Status: accepted, 2026-12-23.

## Context

`voco-stt-wenet` ([ADR 0143](0143-wenet-for-first-speech-to-text.md), [ADR 0144](0144-run-wenet-with-rten.md)) was called provisional, without saying what that means for a release. Two things are open. The model files state no licence, so CC BY 4.0 is inferred, and nobody has tried the model with a real microphone.

A release is one pull request that takes all of `gpullela/dev` into `main` ([plan.md](../plan.md), [#132](https://github.com/oakprow-labs/voco-rs/pull/132)), and nothing is published. So a crate on `gpullela/dev`, as this one is, is in the next release unless someone acts.

## Decision

- **WeNet is the temporary speech-to-text model, not the final pick.** The project owner decided this on 2026-12-23.
- **It stays out of releases until two checks are done:** the licence of the model files is confirmed, and the owner's own test with a real microphone looks good.
- **For a release that means one of two things, before `gpullela/dev` is frozen.** Either a pull request ticks both checks and says how each was settled, or a pull request into `gpullela/dev` takes the crate out. It has to be before the freeze, so that the commit that is stress-tested is the one that is released.
- **One full statement,** in [stt-wenet.md](../stt-wenet.md#temporary-and-held-back-from-releases). The rustdoc, the README, [enhancements.md](../enhancements.md) and [known-limits.md](../known-limits.md) give it in short and lead there.
- **The note in known-limits.md stands above the lists of limits.** The release step reads that page and copies a version's list into the release notes. The hold is not a limit of a release, so it must not be copied ([ADR 0131](0131-known-limits-are-user-facing-only.md)).

## Rejected

All of these are the author's own alternatives.

- Releasing the crate with the open points as known limits, as was done for the `earshot` training data ([ADR 0025](0025-hardware-check-deferred-past-first-release.md)). The owner's decision rules it out.
- Keeping the crate off `gpullela/dev` until both checks are done, which now means taking it out at once. The branches that build on it, the microphone test among them, would drift from `gpullela/dev`.
- An off-by-default feature. A release is the source tree, so the crate would still be in it.
- A release branch without the crate. Releases go from `gpullela/dev` to `main`, and what was tested there would not be what is released.
- Writing the hold into `docs/plan.md` or `docs/STATUS.md`. The first is protected, and only the release step changes the second.

## Consequences

- Taking the crate out is cheap: the workspace takes in `crates/*`, no other crate depends on it today, and `Cargo.lock` loses 11 outside packages. The links from ADR 0143, ADR 0144 and this record into the crate and to `stt-wenet.md` would be dead until it comes back.
- So far the hold rests on people reading it. **Proposed, not built:** one test in `crates/voco-stt-wenet/tests/` that fails when the environment variable `GITHUB_BASE_REF` is `main`. GitHub sets it for pull requests, and the `check` job, which `main` requires, runs all tests ([ci.yml](../../.github/workflows/ci.yml)). A release pull request would then be red while the crate is held, with no change to a workflow. It is about ten lines, goes away with the crate, and is deleted by the pull request that ticks the second check. It is worth adding before the next freeze, because one missed note would put a model without a confirmed licence into a release. Its weak point is that it speaks up only once the release pull request is open, after the freeze.
- Revisit: both checks are done; tick them in [stt-wenet.md](../stt-wenet.md), and remove the hold there, in the rustdoc, the README, enhancements.md and known-limits.md. Docs only.
- Revisit: a check fails, or the final model is picked; replace the model in `crates/voco-stt-wenet`, or add a crate for the new one and remove this one.

## Sources

[plan.md](../plan.md), "Releases go from `gpullela/dev` to `main`"; [#132](https://github.com/oakprow-labs/voco-rs/pull/132), the 0.2.0 release; [ADR 0017](0017-security-policy-scope-and-supported-versions.md), the steps of a release; [#144](https://github.com/oakprow-labs/voco-rs/pull/144), the comment with the owner's decision; [the model export](https://huggingface.co/csukuangfj/sherpa-onnx-en-wenet-librispeech), read 2026-12-23: no licence tag and no licence file; [GitHub's default variables](https://docs.github.com/en/actions/reference/workflows-and-actions/variables), `GITHUB_BASE_REF`; [ci.yml](../../.github/workflows/ci.yml).

Edit (2026-12-24): other crates now depend on this one, so taking it out is no longer as cheap as the first point under Consequences says. `voco-cli` always builds it in: `crates/voco-cli/src/backends.rs` loads the model for the `voco` command. `voco-mic-test` uses it with its `microphone` feature. A pull request that takes the crate out for a release has to take these two out as well, or remove WeNet from them, so the `voco` command is under the same hold. [stt-wenet.md](../stt-wenet.md#temporary-and-held-back-from-releases) lists what goes.
