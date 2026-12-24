# 156. Test on Linux on Arm in CI

Status: proposed, 2026-12-24.

## Context

CI ran on x86-64 Linux and Windows, and on macOS only for changes into `main`. Nobody had tried voco-rs on Linux on Arm, and the project owner asked for it.

GitHub's `ubuntu-24.04-arm` runner is [listed for public repositories, where standard runners are free and unlimited](https://docs.github.com/en/actions/reference/runners/github-hosted-runners). It has been [generally available since 2025-08-07](https://github.blog/changelog/2025-08-07-arm64-hosted-runners-for-public-repositories-are-now-generally-available/).

Reading the dependencies for aarch64 Linux showed one sure build error. `xn-gemm-common` 0.20.2 has four half-precision helpers (`vmulq_f16`, `vaddq_f16`, `vfmaq_f16`, `vfmaq_laneq_f16`) without `#[target_feature(enable = "fp16")]`. In an unoptimised build, `xn-gemm-f16` compiles them as separate functions for the basic Arm CPU, and the assembler refuses them. It reaches us through `voco-tts-phonon`, `ptts` and `xn`. Apple's target has `fp16` on by default, so a Mac does not show it.

## Decision

- A job `linux-arm` in [ci.yml](../../.github/workflows/ci.yml) runs clippy, all workspace tests and the C interface script on `ubuntu-24.04-arm`. It runs when the `windows` job runs.
- No gate needs it yet.
- `[profile.dev.package.xn-gemm-f16] opt-level = 1` in the root `Cargo.toml`. At this level the compiler inlines the helpers into functions that have the feature, and no separate copy is left for the assembler to refuse.

Both files are protected, so this waits for the project owner.

Level 1 was checked in three ways, with rustc 1.100.1:

- A small copy of the helpers, compiled for aarch64 Linux, gives 11 errors at level 0. At level 1 it compiles with 1, 16 and 256 codegen units, and with debug info, debug assertions and overflow checks on or off. In that copy the compiler rates inlining each helper at -30, against a normal limit of 225, so the margin is wide.
- The real source of `xn-gemm-common` and `xn-gemm-f16` was adapted to build on x86-64 with stand-in instructions. At level 0, 11 helpers stand alone without the feature, all in `xn-gemm-f16`. At level 1 there are none.
- The reviewer compiled the real source with the real Arm instructions, through the compiler's own Arm code generator: the same 11 errors at level 0 and none at level 1.

The other crates in our aarch64 Linux build that contain inline assembly either mark it with the right feature, use only what every 64-bit Arm CPU has, or leave it out of a normal build.

## Rejected

These alternatives are the author's own, except where a link is given.

- `-C target-feature=+fp16` on the job only. The job could pass, but a developer on Arm Linux would still meet the error.
- The same flag for the whole repository in `.cargo/config.toml`, [the workaround in the upstream report](https://github.com/sarah-quinones/gemm/issues/31). The programs built would then need a CPU with `fp16`, which not every 64-bit Arm CPU has.
- A higher level for `xn-gemm-f16`. It fixes nothing more than level 1 does.
- Testing only with `--release` on Arm. It avoids the error and leaves debug builds broken.
- Adding the job with no workaround. It would be red until upstream releases a fix, and a job that is always red gets ignored.
- Making the job required at once. It has no history yet, and a fault in the runner or in a dependency would stop every merge.
- `ubuntu-26.04-arm`, which would match what `ubuntu-latest` means today. The older image was asked for, and it also covers an older system library.

## Consequences

- A failure on Arm shows on the PR but does not stop a merge. The CI run as a whole still counts as failed.
- The profile applies only inside this repository. A project that depends on `voco-tts-phonon` needs the same lines for debug builds on Arm Linux. [docs/enhancements.md](../enhancements.md) records it.
- The workaround rests on inlining, which the compiler chooses and does not promise. If a later compiler changes this, `linux-arm` fails with the same error.
- The bit-exact resampler test ([ADR 91](0091-bit-exact-resampler-test-is-linux-only.md)) has hashes recorded on x86-64 and now also runs on Arm. If it fails there, limit it to x86-64.
- The job does not run the real speech models.
- Revisit: about two weeks pass with no failure except real faults; then add `linux-arm` to the `needs`, the `expected` list and the allowed skips of `dev-gate` in `.github/workflows/ci.yml`. Cheap to reverse.
- Revisit: a release of `xn-gemm-common` has the attribute; then remove the profile lines from the root `Cargo.toml`. Cheap to reverse.

## Sources

Checked 2026-12-24: [GitHub-hosted runners reference](https://docs.github.com/en/actions/reference/runners/github-hosted-runners); [general availability of the arm64 runners](https://github.blog/changelog/2025-08-07-arm64-hosted-runners-for-public-repositories-are-now-generally-available/); [the image's software list](https://github.com/actions/runner-images/blob/main/images/ubuntu/Ubuntu2404-Arm64-Readme.md); [gemm issue 31, open](https://github.com/sarah-quinones/gemm/issues/31); [gemm PR 47, a draft](https://github.com/sarah-quinones/gemm/pull/47); [the fork we use](https://github.com/gradium-ai/gemm/), whose main branch still lacks the attribute and whose newest release is 0.20.2; `src/simd.rs` of `xn-gemm-common` 0.20.2 and `src/microkernel.rs` of `xn-gemm-f16` 0.20.2.