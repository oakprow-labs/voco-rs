# 136. Pin the actions in the nightly real-data workflow

Status: accepted, 2026-12-23.

## Context

[nightly-real-data.yml](../../.github/workflows/nightly-real-data.yml) used two version tags and a branch name for its three actions. [ADR 74](0074-dev-merges-need-only-linux-checks.md) set the rule that every `uses:` is pinned to a commit SHA, but missed this file. A tag or branch can be moved to other code; [GitHub advises a full commit SHA](https://docs.github.com/en/actions/reference/security/secure-use#using-third-party-actions) where a repository has no lockfile.

## Decision

The three actions are pinned to the commits that `ci.yml` and `nightly.yml` already use, with the version in a comment. ADR 74 gets a dated note. Nothing changes in what runs: [the run of 2026-12-22](https://github.com/oakprow-labs/voco-rs/actions/runs/51115064073) resolved the old names to these same commits. Stable Rust is still selected, because the pinned `dtolnay/rust-toolchain` commit has [`default: stable`](https://github.com/dtolnay/rust-toolchain/blob/e3de266d830a87de7ef0d2a8fd0427848d6e58f1/action.yml).

## Rejected

These alternatives are the author's own; the links give the facts they rest on.

- `dtolnay/rust-toolchain` at a `master` commit with `toolchain: stable`, in this file only. Its README [asks for a commit in `master`'s history](https://github.com/dtolnay/rust-toolchain/blob/master/README.md#choice-of-full-length-commit-sha), because others are garbage-collected in time and the workflow then fails. The commit we pin is only on the `stable` branch, [one commit ahead of `master`](https://github.com/dtolnay/rust-toolchain/compare/master...e3de266d830a87de7ef0d2a8fd0427848d6e58f1). But `ci.yml` and `nightly.yml` have the same pin, so all three should move together.
- For now, a [workflow lockfile](https://docs.github.com/en/actions/concepts/security/workflow-dependency-lockfiles), which GitHub now prefers to SHA pins. It needs the `gh actions-lock` extension and a new file under `.github/workflows/`, which is more than this fix.

## Consequences

- The scheduled run uses the file on the default branch, so the pins take effect at night only once they reach `main`.
- Revisit: the pinned `dtolnay/rust-toolchain` commit goes away, or the project owner approves the move; then use a `master` commit with `toolchain: stable` for every use in `.github/workflows/`. Cheap to reverse.
- Revisit: the project owner wants a lockfile; it replaces the SHA pins in `.github/workflows/`. Cheap to reverse.

## Sources

Checked 2026-12-23: [checkout v4.4.0](https://github.com/actions/checkout/releases/tag/v4.4.0), [rust-toolchain `stable`](https://github.com/dtolnay/rust-toolchain/tree/stable), [rust-cache v2.9.3](https://github.com/Swatinem/rust-cache/releases/tag/v2.9.3), and the pages linked above.
