## PR #75 — 2026-12-16

- Remove any apt source file naming `packages.microsoft.com` before `apt-get update` in the three Linux jobs that install `libasound2-dev`. Rejected: retrying `apt-get update` (the 403 is from an unsigned repository, not a transient fault; a retry would only delay the failure), and `apt-get update || true` (it would hide a real Ubuntu archive failure until the install step) (both author's own).
- Match by content, not by a file name such as `microsoft-prod.list`, so a renamed or deb822 `.sources` file is also caught. Rejected: deleting one hard-coded file name (author's own).
  Revisit: if a job ever needs a package from packages.microsoft.com, or when the runner image fixes or drops the source; the change is three `run:` blocks in .github/workflows/ci.yml and is cheap to reverse.

Sources: failing job logs on 2026-12-16 (run 49793519423, job 153406973720; run 49794512925, job 153410431483: "E: Failed to fetch https://packages.microsoft.com/ubuntu/26.04/prod/dists/resolute/InRelease 403 Forbidden", exit code 100); .github/workflows/ci.yml lines 59, 82 and 100 on 4118205; GitHub Actions default shell for `run:` (https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#jobsjob_idstepsshell).

Edit (2026-12-16): after #74 merged (cdf145d) the same removal also goes before `apt-get update` in the two `Install ALSA headers` steps of .github/workflows/nightly.yml, added by #74, in a separate commit on this PR. Rejected: a third workflow PR for the two nightly lines (author's own): it would need its own approval for the same fix. The Revisit line now also covers those two blocks.
