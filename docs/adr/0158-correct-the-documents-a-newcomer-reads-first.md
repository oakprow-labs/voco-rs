# 158. Correct the documents a newcomer reads first

Status: proposed, 2026-12-24.

## Context

The documents were read as by somebody who has only this repository. Several pages were wrong, out of date or silent on something a contributor needs. Some records cite working notes that no reader can open.

## Decision

- **Records that cite unpublished working notes say so.** ADRs [20](0020-wire-format-is-hand-written-json-lines.md), [21](0021-c-abi-with-a-hand-written-header.md) and [62](0062-shared-safe-crate-for-bindings.md) got an `Edit` line: the notes are not in the repository.
- **[STATUS.md](../STATUS.md) describes the last release.** The README called it the live view, but only the release step writes it ([ADR 8](0008-docs-layout-follows-rcad-kernel.md)). The live view is the Status section of the README on `gpullela/dev`.
- **[AGENTS.md](../../AGENTS.md) and [CONTRIBUTING.md](../../CONTRIBUTING.md) name the branch to work from, `gpullela/dev`, and say that GitHub refuses unsigned commits.** They also name Python 3 and `cargo-deny`, which the checks need.
- **[CONTRIBUTING.md](../../CONTRIBUTING.md) no longer says that outside pull requests are closed automatically.** The workflow that should close them does not run. The page still says that they will be closed without review.
- **[SECURITY.md](../../SECURITY.md) says that released versions get no separate patches.** [ADR 17](0017-security-policy-scope-and-supported-versions.md) asked for a new text at the first release. What is supported stays the same.
- **CC0 is allowed for data and model weights, not for dependencies.** `AGENTS.md` now gives the list of [deny.toml](../../deny.toml) for dependencies.
- **CC BY 4.0 is called inferred for the converted WeNet files** in [NOTICE](../../NOTICE) and the rustdoc, as in [stt-wenet.md](../stt-wenet.md#licence-and-origin).
- **A merged record that still says `proposed` is in force.** Its status becomes `accepted` once the owner confirms it. The `Status:` line is the only line of a record that may change; all else is added as an `Edit` paragraph. The owner has to confirm this reading.

## Rejected

All of these are the author's own alternatives.

- Bringing STATUS.md up to date now, or with every pull request. Only the release step writes it.
- Adding CC0 to `deny.toml`. The file is protected, and nothing we depend on needs it.
- Promising patches for 0.2.0. Nobody has decided to do that work.
- Writing "the project owner" for GP everywhere. Most of the 66 files are append-only, and one line in two places explains the name.
- Changing the 16 `proposed` records to `accepted`. The owner has not confirmed them.
- Proposing a new day for the hardware check. The owner sets it.

## Consequences

- Two lines of [plan.md](../plan.md) are still wrong, because the file is protected: the link to the README, and the day proposed for the hardware check.
- Revisit: the owner reads `proposed` another way; change the paragraph in [README.md](README.md). Cheap.
- Revisit: a released version is to get patches; change "Supported versions" in SECURITY.md. The text is cheap to change, the patches are not.
- Revisit: the licence of the WeNet files is confirmed; make the words in NOTICE and `crates/voco-stt-wenet/src/files.rs` firm, as the list in stt-wenet.md says.

## Sources

Checked 2026-12-24: the branch rules of this repository, which require signed commits on `gpullela/dev` and `main`; [the runs of close-outside-prs.yml](https://github.com/oakprow-labs/voco-rs/actions/workflows/close-outside-prs.yml), 25 of 25 failed to start; [the 0.2.0 release](https://github.com/oakprow-labs/voco-rs/releases/tag/v0.2.0); [WeNet on the licence of its models](https://github.com/wenet-e2e/wenet/blob/main/docs/pretrained_models.md); [the converted model](https://huggingface.co/csukuangfj/sherpa-onnx-en-wenet-librispeech), with no licence tag and no licence file; [GitHub on signing commits](https://docs.github.com/en/authentication/managing-commit-signature-verification/signing-commits); [cargo-deny](https://github.com/EmbarkStudios/cargo-deny), the install command; the licence rule in section 6.6 of [spec.md](../spec.md).
