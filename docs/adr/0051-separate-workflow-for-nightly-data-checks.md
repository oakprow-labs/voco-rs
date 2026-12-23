## PR #51 — 2026-12-16

Chosen: the nightly real-data checks as their own workflow, `.github/workflows/nightly-real-data.yml`, on a schedule (09:17 UTC) and manual dispatch, Linux only, checking out `gpullela/dev`; GP approved adding it on 2026-12-16 (Q1). Rejected: a scheduled job inside `ci.yml` (it would share `ci.yml`'s concurrency group and `gate` logic, and GP's earlier CI approval named only the Windows and release-build jobs for that file). Rejected: running on macOS and Windows too (the checks download and hash files, which does not depend on the platform; it would add runner time on the runners that are least available).

It cannot run until it is on `main`: GitHub reads `schedule` and `workflow_dispatch` from the default branch only. Revisit: if the job should also run on pull requests that touch `crates/voco-testdata` (a path filter in the same file; cheap), or if its failures should open an issue.

Sources: docs/spec.md rows M4a and M4b (nightly job, not gating); GitHub Docs, "Events that trigger workflows", schedule and workflow_dispatch run from the default branch, https://docs.github.com/en/actions/writing-workflows/choosing-when-your-workflow-runs/events-that-trigger-workflows#schedule .
