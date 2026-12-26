# 169. Shorten the Windows CI job and save no caches from the merge queue

Status: proposed, 2026-12-24.

## Context

The Windows job is usually the slowest in CI: it was in 59 of the 71 green runs of 23 and 24 December. It took 434 s in the merge queue and 424 s on PRs (medians), against 290 s and 232 s for `check`. The project owner asked for it to be looked at. The repository is public and uses GitHub's standard runners, so this is about waiting time and runner use, not money.

Two causes were found that can be fixed in the workflow file:

- **Queue runs saved caches that no other run can read.** A run can restore caches [only from its own branch, the default branch and, for a PR, the base branch](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching#restrictions-for-accessing-a-cache). Each queue run has a branch of its own. Of 25 queue runs, 19 saved. Saving took 16 s on Windows (median, worst 66 s) and 39 s over all jobs of a run. The caches took 4.6 GiB of a store that was over its 10 GB limit.
- **The Windows tests were built with full debug info,** which nothing in CI uses.

A third cause is recorded here but not fixed: old or missing caches on `main`, under Rejected.

No test may be dropped or run less often.

## Decision

- **All eight `Swatinem/rust-cache` steps in [ci.yml](../../.github/workflows/ci.yml) get `save-if: ${{ github.event_name != 'merge_group' }}`.** Queue runs still restore. The input is not part of the cache key, so the caches on `main` and `gpullela/dev` stay valid.
- **The `windows` job sets `CARGO_PROFILE_DEV_DEBUG: line-tables-only`.** Cargo describes this level as the least debug info that still gives backtraces with file and line. The `test` profile inherits it from `dev`.
- **The variable is set on the job.** rust-cache puts the job's `CARGO*` variables in its key. It reads neither a variable set on a later step nor the root `Cargo.toml` of this workspace. Set there, the old cache would still count as an exact match, its dependencies would be rebuilt in every run, and the result would never be saved.
- **The setting stays only if Windows confirms it,** against runs that build the same outside crates. Over at least three warm runs, build time divided by test time should average at least 12% below that of old-setting runs that built the same number of outside crates.
  - The rule first written was: at least three warm runs with an exactly matching cache average 0.95 or less, against 1.08 (standard deviation 0.05) for the 8 such runs of 24 and 25 December. It is not met. It compared unlike runs: those 8 built no outside crate, while a warm run on this PR restores a cache saved by a cold run and builds six again (`aws-lc-sys`, `aws-lc-rs` and four `rustls` crates). A reviewer raised this before the warm runs finished; the text was changed after.
  - Result: the setting stays. New setting, three runs on 4ee3a04: [160396827917](https://github.com/oakprow-labs/voco-rs/actions/runs/51878914392/job/160396827917) (1.05), [160399130438](https://github.com/oakprow-labs/voco-rs/actions/runs/51878914392/job/160399130438) (1.12), [160401669748](https://github.com/oakprow-labs/voco-rs/actions/runs/51878914392/job/160401669748) (1.00); average 1.06.
  - Old setting, the Windows runs since 24 December that built the same six crates: [159525505004](https://github.com/oakprow-labs/voco-rs/actions/runs/51611662424/job/159525505004) (1.40), [159534823556](https://github.com/oakprow-labs/voco-rs/actions/runs/51614503413/job/159534823556) (1.41), [159537335605](https://github.com/oakprow-labs/voco-rs/actions/runs/51615217575/job/159537335605) (1.34), [160381677735](https://github.com/oakprow-labs/voco-rs/actions/runs/51875264967/job/160381677735) (1.44), [160388364376](https://github.com/oakprow-labs/voco-rs/actions/runs/51877345509/job/160388364376) (1.40), [160390482254](https://github.com/oakprow-labs/voco-rs/actions/runs/51877998814/job/160390482254) (1.26); average 1.38 (standard deviation 0.06), so the bar is about 1.21. The first five average 1.40. The new average is about 23% lower.
  - The direction is fairly sure and the size is not: the ranges do not overlap, but there are three new runs, all of one commit and one cache, and six old ones on other commits. The old six restored a cache that did not match exactly; none with an exact match built these crates.
  - The cold run with the new setting, [160393527328](https://github.com/oakprow-labs/voco-rs/actions/runs/51878914392/job/160393527328), took 304 s to build and 172 s to test. It is not judged by the rule. Its ratio is 1.77, against a median of 1.87 (1.70 to 2.17) for 11 cold runs with the old setting on Rust 1.101, 24 to 26 December: little gain, from one run. All four runs had 205 result lines, 2,138 tests passed and 1 ignored.

The file is protected, so this waits for the project owner.

## Rejected

These alternatives are the author's own, except where a link is given.

- `cache-mode: read` for queue runs, [GitHub's own setting](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax). [The list of keys that can read the event](https://docs.github.com/en/actions/reference/workflows-and-actions/contexts#context-availability) does not name it, so it could not depend on the event. The cache library also packs the files before it asks to save, so part of the time would still be spent.
- `rust-lld` as the Windows linker. The only evidence is one pair of rcad-kernel runs ([before](https://github.com/oakprow-labs/rcad-kernel/actions/runs/49184678844), [after](https://github.com/oakprow-labs/rcad-kernel/actions/runs/49185146291)). The build fell from 152 to 134 s, but the same tests also ran faster, from 22.2 to 19.1 s. The ratio went from 6.8 to 7.0, so there was no gain. The tests would also use a linker that most Windows users do not have.
- One test program per crate. In [rcad-kernel's PR 196](https://github.com/oakprow-labs/rcad-kernel/pull/196) the five Windows jobs' median build times fell from about 200 to 175 s in total, or 13%. These figures are our own, summed from the Windows job logs of that PR and of the branch below it. Here it means changing 18 crates.
- `cargo-nextest`. It might save more, but it is a new tool in CI. It runs tests side by side in separate processes, which could upset tests that measure time.
- Splitting the Windows job. Each part would build the dependencies or hold a cache of its own, which costs more runner time and space.
- The debug setting on the Linux jobs too. A new cache key there would slow the dev gate until the next merge into `main` that has it.
- Setting `CARGO_PROFILE_TEST_DEBUG` as well. The `test` profile already inherits the value.
- Refreshing `main`'s caches every night, as part of this change. An old cache on `main` does hold up merges. The table shows how much later the queue run finished than the push run of the same commit (medians, from pairs where only the push run had a usable cache):

  | | 18 to 22 Dec, 7 pairs | 23 Dec 22:54 to 24 Dec 11:26 UTC, 14 pairs |
  |---|---|---|
  | `windows` | 54 s | 145 s |
  | `check` | none (5 s faster) | 114 s |
  | `test-release` | 15 s | 201 s |
  | Dev gate | 0 s | about 200 s |
  | Outside crates built on Windows in the queue run | 34 | 247 |

  - The first cause is age. When a cache does not match exactly, for example after almost any change to a crate's `Cargo.toml` or to the outside packages in `Cargo.lock`, rust-cache deletes build files older than a week. The release of 23 December did not reset the age: [its push](https://github.com/oakprow-labs/voco-rs/actions/runs/51217495995) restored [the cache of 16 December](https://github.com/oakprow-labs/voco-rs/actions/runs/49729231381), built 34 outside crates on Windows and saved the rest with their old dates. That evening a merge that added only one of our own crates, and no outside package, made [the queue run](https://github.com/oakprow-labs/voco-rs/actions/runs/51456831035) build 149 outside crates, all of which `main`'s cache had held.
  - The second cause is new dependencies. Two later merges brought crates that `main` does not use yet. The push runs had to build 135 outside crates for them on Windows. A nightly refresh would have spared the queue at most the other 112 of 247.
  - The third cause is a new stable Rust, about every six weeks. rust-cache puts the Rust version in the key and in the prefix it restores by, so `main` has no usable cache until its next CI run. That happened on 24 December: [a run at 13:29 UTC](https://github.com/oakprow-labs/voco-rs/actions/runs/51594965122) used Rust 1.100.1 and restored its cache, [one at 14:29](https://github.com/oakprow-labs/voco-rs/actions/runs/51604903263) used 1.101.0 and found none, and [later queue runs](https://github.com/oakprow-labs/voco-rs/actions/runs/51698376512) found none either.
  - GitHub may also remove caches when the store is over its 10 GB limit. That is a risk; no slow run has been traced to it.
  - It is left out because the merge into `main` of 26 December (#165) cured this for now: [its push](https://github.com/oakprow-labs/voco-rs/actions/runs/51873200506) found no cache, built everything and saved new caches. The next stable Rust brings the slow queue back until something is merged into `main`. A refresh is also a change of its own. [A saved cache cannot be changed](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching), so to cure age it needs a permission to delete the old one, or a new cache key. The project owner is offered it as a follow-up.

## Consequences

- The same tests run. Cargo's build plan for `x86_64-pc-windows-msvc` has the same 561 units with both settings, at 4d8eb65: 186 test programs, 19 doctest crates, 2 examples and what they need. They differ only in `debuginfo`.
- The dev gate is expected about 6 s earlier in the queue, and queue caches no longer take space from the ones that PRs use.
- A warm Windows build is about 23% shorter for the same test time, about 50 s, going by the three runs above. On Linux, building three of our crates and their tests took 25% less CPU time.
- Windows starts a new cache, and `main` has none under the new key until the CI run of the next merge into `main` that has this change saves one.
  - Until then Windows queue runs build everything, which is estimated to take about 70 s more than a warm run with today's setting, and may be up to about 2 min. That comes from the 14 pairs above: a queue run built for 281 s and a push run for 158 s (medians), the new setting should take 25% off the 281 s, and the median difference per pair is then 68 s. Single pairs differ widely. The 25% comes from Linux, and the one cold Windows run here showed about 5% by the ratio (see Decision). With no gain on cold builds, the difference between the two medians is 123 s.
  - Since the merge into `main` of 26 December (#165), `main` has a Windows cache under the old key, so this is a step back for Windows in the queue until then. While `main` has no cache at all, both settings build everything.
  - There are about 6 queue runs a day, unevenly spread. About 15 PR and push runs a day that finish should each be about 40 to 50 s faster. Windows does not hold up merges into `gpullela/dev`.
  - The PR for that next merge into `main` starts its first Windows run without a cache, and `main gate` waits for it. The first push to `main` after it starts without one too.
- Old or missing caches on `main`, after a new stable Rust for example, can hold up merges into `gpullela/dev` again. [docs/enhancements.md](../enhancements.md) records the limit.
- A debugger on a test program built by the Windows job shows no variables. Local builds are unchanged.
- The Windows job now differs from the Linux jobs in one build setting.
- Revisit: a crash on Windows needs more than file and line; remove the `env` block of `windows` in `.github/workflows/ci.yml`. Cheap to reverse, at the price of one more new cache.
- Revisit: a week or more after a merge into `main`, or after a new stable Rust, the dev gate in the queue is again over a minute slower than in the push run of the same commit; then rebuild `main`'s caches on a schedule, without restoring the old ones. This concerns `check` and `test-release`, which the dev gate needs, as well as `windows`. It would be a scheduled workflow on `main`, with a permission to delete caches or a new cache key, so it needs the project owner's approval. Cheap to reverse.
- Revisit: Windows becomes required for `gpullela/dev`; then the slower queue runs hold up merges, so weigh nextest or fewer test programs again.

## Sources

Checked 2026-12-24, and the runs of 25 and 26 December on 2026-12-26:

- [GitHub: dependency caching reference](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching) (who can restore a cache, that a saved cache cannot be changed, the 10 GB limit, removal after 7 days)
- [GitHub: workflow syntax](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax) and [contexts](https://docs.github.com/en/actions/reference/workflows-and-actions/contexts)
- rust-cache 2.9.3 at the pinned commit: [config.ts](https://github.com/Swatinem/rust-cache/blob/d1527c8f67ef9af357290475d4af4b0fab8f12e0/src/config.ts) (the key, which holds the Rust version), [save.ts](https://github.com/Swatinem/rust-cache/blob/d1527c8f67ef9af357290475d4af4b0fab8f12e0/src/save.ts) (`save-if`), [restore.ts](https://github.com/Swatinem/rust-cache/blob/d1527c8f67ef9af357290475d4af4b0fab8f12e0/src/restore.ts) and [cleanup.ts](https://github.com/Swatinem/rust-cache/blob/d1527c8f67ef9af357290475d4af4b0fab8f12e0/src/cleanup.ts) (files older than a week)
- [The cache library](https://github.com/actions/toolkit/blob/main/packages/cache/src/cache.ts) (it packs the files before it asks to save)
- [Rust: release trains](https://doc.rust-lang.org/book/appendix-07-nightly-rust.html) (a new stable every six weeks)
- [Cargo: profiles](https://doc.rust-lang.org/cargo/reference/profiles.html) (`debug`, and what `test` inherits)
- [ADR 0015](0015-ci-adds-windows-and-release-tests.md) (why there is a Windows job) and [ADR 0074](0074-dev-merges-need-only-linux-checks.md) (why the dev gate does not need it)
- The times are our own measurements, from the logs of this repository's CI runs of 16 to 26 December 2026. The job medians and save times are from the 71 green runs since 23 December. The runs per day are counted from 18 to 24 December.
- The 25% is our own measurement on a Linux machine: 36.4 s of CPU time with full debug info and 27.2 s with line tables, for three crates and their test programs. Two rounds agreed.
