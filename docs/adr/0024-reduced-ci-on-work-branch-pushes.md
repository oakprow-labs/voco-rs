## PR #24 — 2026-12-15

Chose a reduced CI run on pushes to bot branches (`work/**`): Linux nextest and doctests, release, check and deny; skipped when the branch has an open PR, with the push run's required-check jobs named `push check` / `push deny` so a skipped push job never satisfies a PR's required `check` / `deny`. Rejected running the full matrix on every push (doubles macOS/Windows minutes for commits the PR run tests anyway), and rejected a second workflow file for pushes (author's own: two files would drift apart; one file keeps the job definitions shared). Concurrency keeps the PR number for PRs and the sha for `main` and the merge queue, and uses the ref only for bot-branch pushes.

Revisit: if Actions minutes or queue time grow, or a push run is wanted on more branch names; edit the `push.branches` list and the `if:` lines in .github/workflows/ci.yml. Cheap to reverse: one workflow file, no code.

Sources: GitHub docs on skipped jobs and required checks, https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-protected-branches/troubleshooting-required-status-checks#handling-skipped-but-required-checks ; concurrency, https://docs.github.com/en/actions/using-jobs/using-concurrency ; the plan GP approved, step 8 (2026-12-15).

Seen: a push to a branch with an open PR (run 49500188808) ran only `gate`; its skipped jobs show their names unevaluated (the `${{ }}` expression text), never `check` or `deny`. The cost is a few oddly named skipped rows in each PR's checks list.

Edit (2026-12-15): the `c-abi` job that #21 added (ubuntu and macOS) is gated like `windows` and `cpal`: `needs: gate` and it runs only on non-push events or when the gate reports a full run, so pushes to `work/**` branches skip it.
