# Agent instructions

voco-rs is a full-duplex voice pipeline for AI, written in Rust: streaming
speech-to-text, a language-model "middle", and streaming text-to-speech, with
barge-in and turn handling. These rules apply to every contributor, human or
coding agent.

## Read first

1. [docs/spec.md](docs/spec.md): the design, component choices and milestones.
2. [docs/plan.md](docs/plan.md): the milestone checklist.
3. The Status section of [README.md](README.md): what works now.
   [docs/STATUS.md](docs/STATUS.md) describes the last release only.
4. The `docs/api-m*.md` notes: names and shapes already chosen.

## Working

- Branch from `gpullela/dev`, not from `main`, and open the pull request into
  `gpullela/dev`. `main` is GitHub's default branch, but it changes only with a
  release.
- [Sign every commit](https://docs.github.com/en/authentication/managing-commit-signature-verification/signing-commits).
  Both branches refuse a commit without a verified signature.
- Leave `docs/STATUS.md` and `CHANGELOG.md` alone: only the release step changes
  them.
- One milestone per pull request, and keep pull requests small enough to
  review properly. If a milestone grows, split it.
- Tick the milestone's box in `docs/plan.md` in the PR that finishes it.
- If the spec is ambiguous or contradicts itself, say so rather than guess.
- Never commit secrets or tokens.

## Tests

- Write the failing tests first. Behavioural tests go in the crate's `tests/`
  directory and use the public API; inline test modules only for internals the
  public API cannot reach.
- Test the boundary: exactly at a threshold, just under and just over, and say
  whether the comparison is `<` or `<=`.
- Fix the code when a test fails. Changing a test to match the code needs a
  reason, logged in [docs/test-changes.md](docs/test-changes.md).

## Checks that must pass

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

The tests also need Python 3 on `PATH` as `python3`. Without it some
`voco-adapter` tests fail, and the tests that check against a Python program
skip themselves but still count as passed. `cargo deny` is a separate tool:
`cargo install --locked cargo-deny` installs it.

## Code

- Library code returns `Result`. No `unwrap`, `expect` or `panic!` outside
  tests, and no `unsafe` without a safety comment and a reason.
- New public enums and structs that may grow are `#[non_exhaustive]`; option
  structs have `Default` plus setters, so adding a field breaks nobody.
- Keep dependencies few. Ten lines of our own code beat a crate for anything
  small.
- Clean, readable code; comments only where the code cannot say it.

## Licences

Everything we depend on must allow commercial use with no royalty and must not
force source availability or share-alike on voco-rs. This holds for code, model
weights and training data alike.

- Allowed for dependencies: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC,
  Zlib and Unicode-3.0, the list in `deny.toml`.
- Also allowed for data and model weights: CC0, public domain and CC BY
  (attribution goes in `NOTICE`).
- Not allowed: GPL, LGPL, AGPL, MPL, non-commercial (NC), share-alike (SA) and
  custom field-of-use terms.
- Check the licence before adding anything, and record the licence and its URL.
- Do not copy code or prose from another project whose licence does not allow
  it. Reading other projects' design rationale is fine; restate it in your own
  words with attribution.

## Protected files

Do not create, modify or delete these without asking the maintainer first. They
govern how work is reviewed, so changing them changes the rules rather than the
code. The maintainer is the project owner, the GitHub user `gpullela`; many
documents write GP for short.

- `docs/spec.md`
- `docs/plan.md`, except ticking the box of a milestone your PR completes, which
  is part of the normal loop. Adding, removing, reordering or rewording
  milestones needs asking.
- `deny.toml`
- anything under `.github/workflows/`
- `[workspace.lints]` and `[profile.*]` in the root `Cargo.toml`

Never bypass a check: no skipping CI, no disabling a workflow, no weakening a
lint or licence config to make something pass. If a task seems to need one of
these files, stop and say so.

## Decisions

Record each non-obvious choice, rejected approach or dead end in
`docs/adr/<number>-<plain-name>.md`: what was chosen, what was rejected and why,
with links to the sources. The number is the pull request's number, zero-padded
to four digits; the name is a few plain words, for example
`docs/adr/0127-move-to-polyform-shield-licence.md`. See
[docs/adr/README.md](docs/adr/README.md).
Add a `Revisit:` line when the choice could reasonably go the other way. A
known limit that no milestone covers goes in
[docs/enhancements.md](docs/enhancements.md).
