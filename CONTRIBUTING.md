# Contributing

Thank you for your interest in voco-rs.

For now, pull requests are only accepted from repository collaborators. Pull
requests from anyone else will be closed without review.

Every contributor other than the project owner must agree to the
[Contributor License Agreement](CLA.md) before a contribution can be merged.

The design is in [docs/spec.md](docs/spec.md). Work is picked from the
milestone checklist in [docs/plan.md](docs/plan.md), and progress is in
[docs/STATUS.md](docs/STATUS.md). Tick a milestone's box in the PR that
finishes it. Design choices go in `docs/adr/<number>-<plain-name>.md`, one file
per pull request (its number, four digits), with the alternative you rejected;
a changed existing test is explained in
[docs/test-changes.md](docs/test-changes.md); a known limit that no milestone
covers goes in [docs/enhancements.md](docs/enhancements.md).

Before you open a pull request, run the checks CI runs:

```bash
cargo fmt --all --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo deny check licenses bans sources
```

On Linux, `--all-features` needs the ALSA development package for the optional
`cpal` feature: `libasound2-dev` on Debian and Ubuntu, `alsa-lib-devel` on
Fedora, `alsa-lib` on Arch. Without it, leave out `--all-features`; only the
code for real microphones and speakers is then not checked.

Dependencies must be under a licence that `deny.toml` allows (MIT, Apache-2.0,
BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0), and should be few.

Outside contributions are not open yet: pull requests from anyone who is not a member of the organisation are closed automatically.

## Nightly checks

Each night the [nightly workflow](.github/workflows/nightly.yml) runs the
randomised tests of `gpullela/dev` with many more cases, and
[cargo-mutants](https://mutants.rs) on the code changed since its last complete
run. On Linux, [.cargo/mutants.toml](.cargo/mutants.toml) limits each test
program of a mutation run to 1 GiB of memory: a mutant that allocates without
end then fails its test and does not take the machine down. A plain `cargo test`
has no such limit. If a new test needs more, the nightly fails in "Unmutated
baseline" with `memory allocation of ... bytes failed`. Raise the limit then,
but keep room for two test programs at once in 16 GB.
