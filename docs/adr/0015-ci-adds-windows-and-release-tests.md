## PR #15 — 2026-12-15

Chosen: two new CI jobs, `windows` (`cargo test --workspace --all-features` on `windows-latest`) and `test-release` (the same on Ubuntu with `--release`), approved by GP on 2026-12-15. Rejected: adding Windows to the `cpal` matrix only, since that runs voco-audio alone and leaves the rest of the workspace untested on Windows; a release step inside `check`, since it would double that required job's time on every PR. Modelled on rcad-kernel's `test-split` (Windows) and `test-release` jobs in its `.github/workflows/ci.yml`.

Revisit: if the Windows job is slow or flaky on audio, narrow it to the crates without device code; making either job a required check is a ruleset change for GP. Cheap to reverse: one job block each in `.github/workflows/ci.yml`.
