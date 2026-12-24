# 155. Turn a crate's feature on for its own tests

Status: proposed, 2026-12-24.

## Context

`voco-testdata` and `voco-aec` keep code with heavy dependencies behind a feature: the download client behind `fetch`, the echo canceller behind `sonora`. The tests of that code are behind the same feature. A plain `cargo test -p voco-testdata` therefore ran 108 of 242 tests, and a plain `cargo test -p voco-aec` ran 32 of 43. Both reported success and said nothing about the rest. CI uses `--all-features` and always ran them all.

## Decision

- **Each of the two crates has a dev-dependency on itself, by path, with the feature on.** Cargo turns on the features of dev-dependencies only when it builds something that needs them, such as tests and examples. A normal build of the crate or of its dependents stays as it was.
- **The dev-dependency has no version,** unlike the other path dependencies of the workspace. Cargo then leaves it out of the packaged crate. With a version, `cargo package` fails, because it looks for the crate on crates.io.
- **One test in each crate checks that the feature is on.** It does so at compile time, as clippy asks for a constant condition. If somebody removes the dev-dependency, a plain test run fails instead of skipping tests.
- **`cpal` in `voco-audio` stays as it is.** On Linux it needs a system package, so a plain test run would fail on a machine without it.
- **The setup docs say to leave out `--all-features` where the ALSA package is missing.** With this change, that form still covers `fetch` and `sonora`. Only the code behind `cpal` is left out: the device backend in `voco-audio` and the program of `voco-mic-test`.

## Rejected

- Making the feature a default one (the author's own): every dependent would pull in the HTTP and TLS crates, or `sonora`, unless it turns default features off.
- `required-features` on the test targets (the author's own): cargo skips such a target too, and the unit tests inside the library cannot have it.
- Only the check that the feature is on, without the dev-dependency (the author's own): a plain test run would always fail instead of running the tests.
- Moving the tests into a crate of their own (the author's own): the 36 unit tests of `voco-testdata` use private code and cannot move.
- Only writing down the right command (the author's own): the plain command would still report success with tests missing.
- The dev-dependency with a version: see above.

## Consequences

- A plain run now has 243 tests for `voco-testdata` and 44 for `voco-aec`, with the new one in each. All pass.
- It takes longer. A first build of the tests took 13.2 s instead of 3.7 s for `voco-testdata`, and 3.3 s instead of 0.2 s for `voco-aec`. Running them took 22.7 s instead of 0.5 s, and 5.6 s instead of 0.1 s. This is one run each, with 4 build jobs and no debug info.
- `cargo tree -e normal` is the same before and after for the whole workspace. `Cargo.lock` gains one line for each crate and no package.
- The debug, release and Windows jobs build what they built before, plus the two new test files.
- The tests can no longer run with the feature off.
- A plain test run of the two crates no longer proves that they compile without the feature. `cargo check -p voco-testdata` and `cargo check -p voco-aec` do. So does building `voco-cli`, which uses both, on its own. CI runs none of these, and did not before.
- Revisit: a change breaks the build without the feature and nobody notices; add `cargo check -p voco-testdata -p voco-aec` to the `check` job in `.github/workflows/ci.yml`. Cheap to add.
- Revisit: the longer test run gets in the way of work on `voco-testdata`; remove the line from its `Cargo.toml` and its `tests/features.rs`. Cheap to change.

## Sources

- [Cargo: feature resolver version 2](https://doc.rust-lang.org/cargo/reference/features.html#feature-resolver-version-2) (dev-dependencies do not activate features unless a target needs them)
- [Cargo: path dependencies](https://doc.rust-lang.org/cargo/reference/specifying-dependencies.html#specifying-path-dependencies)
- [Cargo: `required-features`](https://doc.rust-lang.org/cargo/reference/cargo-targets.html#the-required-features-field) (the target is skipped)
- [cargo-deny 0.19.9, PR #871](https://github.com/EmbarkStudios/cargo-deny/pull/871) (the wildcard check ignores a crate that depends on itself; the action pinned in CI runs 0.22.2)
- The ALSA package: [Debian](https://packages.debian.org/stable/libasound2-dev), [Fedora](https://packages.fedoraproject.org/pkgs/alsa-lib/alsa-lib-devel/), [Arch](https://archlinux.org/packages/extra/x86_64/alsa-lib/)
- [ADR 0013](0013-cpal-device-support-off-by-default.md) (`cpal` is off by default)
- The counts, the times and the failure of `cargo package` with a version are our own measurements.
