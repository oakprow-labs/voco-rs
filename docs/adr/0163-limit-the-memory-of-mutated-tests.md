# 163. Limit the memory of mutated tests

Status: accepted, 2026-12-24.

## Context

The nightly of 2026-12-24 lost all three mutation jobs. GitHub's runner got a shutdown signal after 11, 39 and 50 minutes. Without a complete run there is no `nightly-good-*` tag, and `main gate` needs one.

Some mutants make a test allocate without end, or many GB at once. cargo-mutants stops a test only by time, here after 60 to 136 seconds. A [standard runner for public repositories](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) has 16 GB, and two mutants run at once.

In each job, such a mutant comes shortly after the last one in the log:

- `voco-core/src/chunk.rs:186`, `>` replaced with `<`
- `voco-mic-test/src/session.rs:411`, `record` replaced with `Ok(None)`
- `voco-stt-wenet/src/chunker.rs:48`, `+` replaced with `*`

Applied by hand, each passed 2 GiB of resident memory within 9 seconds. The runner's own memory use was not recorded, so this is the likely cause and not an observed one. The build folders in `/tmp` are not the cause: the runner image keeps `/tmp` on disk.

## Decision

`.cargo/mutants.toml` sets `additional_cargo_args` so that, on Linux, cargo starts every test program through `prlimit --data=1073741824`.

- cargo-mutants 27.1.0 adds these arguments to each `cargo test` it runs, for the unmutated baseline too. Apart from the test below, nothing else reads the file, so a plain `cargo test` has no limit.
- Cargo passes the same runner to rustdoc, so doctests have the limit too.
- The limit is RLIMIT_DATA. Since Linux 4.7 it counts all private writable memory of a process, including thread stacks. It does not count address space that is only reserved.
- An allocation over the limit fails, the test program aborts, and the mutant counts as caught.
- The value is 1 GiB. The largest normal test program of the workspace needs 0.27 GiB (`line_limit` of `voco-mcp`), and the largest in the crates mutated now needs 0.26 GiB (`http_fetch` of `voco-testdata`). Two test programs at the limit use 2 GiB of the 16.
- A test in `voco-core` checks that cargo accepts the setting and that `prlimit` applies it.

With the limit, 1,134 of the 1,464 mutants that were waiting before PR 159 was merged were run by hand. Twelve hit it, each within about 5 seconds.

## Rejected

These alternatives are the author's own.

- Leaving out the runaway mutants with `exclude_re`. It hides code from the check, and new code brings new ones.
- RLIMIT_AS, the whole address space. It also counts memory that is only reserved, such as the 64 MiB arenas of the C library, so a normal test with many threads could fail.
- A limit of 2 GiB. A runaway can also sit in a child process, and several tests start children at the same time. Two jobs with four such children each could then fill the machine.
- A runner in `.cargo/config.toml`. It would limit every `cargo test` of every developer.
- A shorter time limit for tests. A runaway passes 3 GiB in seconds, and slow but healthy tests would fail.
- One mutant at a time, or `ulimit` in the workflow. The first is slower, and one runaway still fills the machine. The second would also limit the compiler. Both need a change to a protected file.

## Consequences

- A mutant stopped by the limit is reported as caught, although no assertion failed. Before, it would have been listed as a timeout at best.
- The limit holds for each process, not for all of them together.
- A mutant that hangs without allocating still runs until the time limit. By our count there are 46 of these among the 1,464.
- Outside Linux there is no limit, and on Linux `cargo mutants` now needs `prlimit`, which is part of util-linux.
- A normal test that needs more than 1 GiB fails the baseline of the mutation run.
- The three jobs should take about 80, 55 and 65 to 90 minutes for those 1,464 mutants, against a limit of 120. PRs 159, 160 and 161 add about 8% more changed source lines, which the estimate leaves out. [docs/enhancements.md](../enhancements.md) records how large a change still fits.
- Revisit: a normal test needs more than about 0.5 GiB, or a job is shut down again; then change the value in `.cargo/mutants.toml`. Cheap to reverse.

## Sources

Checked 2026-12-24:

- cargo-mutants 27.1.0: [how the cargo command is built](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/cargo.rs), [the configuration file](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/config.rs), [passing options to cargo](https://mutants.rs/cargo-args.html)
- Cargo: [`target.<cfg>.runner` and `--config`](https://doc.rust-lang.org/cargo/reference/config.html)
- rustdoc: [`--test-runtool`](https://doc.rust-lang.org/rustdoc/command-line-arguments.html)
- Linux: [getrlimit(2)](https://man7.org/linux/man-pages/man2/prlimit.2.html); `may_expand_vm` in [mm/mmap.c](https://github.com/torvalds/linux/blob/v7.0/mm/mmap.c) and `is_data_mapping` in [mm/vma.h](https://github.com/torvalds/linux/blob/v7.0/mm/vma.h), both at v7.0
- Runner image 20261214.36: [`/tmp` stays on disk](https://github.com/actions/runner-images/blob/ubuntu26/20261214.36/images/ubuntu/scripts/build/configure-environment.sh)
