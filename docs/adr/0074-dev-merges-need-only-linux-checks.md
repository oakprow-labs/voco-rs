## PR #74 — 2026-12-16

Gate shape: `dev gate` requires Linux jobs only; macOS and Windows run on every PR but are required only by `main gate`. Rejected: trimming macOS/Windows from PR runs (nothing would catch a platform break before the release); keeping them blocking (Windows ran about 260-270 s against about 104-136 s for `check`, so it would hold the dev queue). GP chose this middle option on 2026-12-16.
Revisit: platform failures on dev PRs go unnoticed until the release PR; make Windows blocking again by adding `windows` to `dev-gate` needs and its expected count in `.github/workflows/ci.yml`.

Main gate tag-gated: `main gate` needs a `nightly-good-*` tag on the PR head sha. Rejected: a green nightly on any recent commit (it would not cover the frozen commit), and no nightly requirement (the mutation and sweep runs would be advisory only).
Revisit: a release PR waits a night after each new dev commit; relax to "tag within N commits" in the `main-gate` script, or add a rerun step to `tag-good` (needs `actions: write`).

Action pinning: every `uses:` is pinned to a commit sha with a version comment. Rejected: version tags (a moved or compromised tag changes what runs); `dtolnay/rust-toolchain` has only a moving `stable` branch, so its pin is the commit of 2026-12-16.
Revisit: manual bumps cost effort; enable Dependabot for github-actions in `.github/dependabot.yml`.

Tags are new dated lightweight tags, never moved (moving a tag is a forced ref update). Rejected: one moved marker tag (own choice; GP's call if fewer tags is wanted).

Sources: https://docs.github.com/en/actions/security-for-github-actions/security-guides/security-hardening-for-github-actions#using-third-party-actions ; https://docs.github.com/en/actions/using-workflows/events-that-trigger-workflows#schedule ; https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/configuring-pull-request-merges/managing-a-merge-queue ; https://mutants.rs/in-diff.html ; /data/rcad/scratch/ci-gate/voco/notes.md

Edit (2026-12-23): macOS now runs only for changes into `main`, not on every PR; Windows is unchanged. This reverses, for macOS, the rejection above of trimming it from PR runs. GP asked for it because macOS runners are in short supply. See the decisions file of the PR that changed [ci.yml](../../.github/workflows/ci.yml) on 2026-12-23.

Edit (2026-12-23): "every `uses:`" above missed [nightly-real-data.yml](../../.github/workflows/nightly-real-data.yml), which kept version tags and a branch name. It is now pinned to the same commits as the other workflows.
