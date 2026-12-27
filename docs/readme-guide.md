# README guide

How README.md is laid out and written, so changes keep it consistent. Change
this guide in the same PR as any change to that layout. Adapted from
rcad-kernel's guide.

## Purpose

The README is the front page. A reader should learn three things in under a
minute: what voco-rs is, what works today, and how it is built. Detail belongs
in docs/: [spec.md](spec.md) for the design and milestones,
[PROGRESS.md](PROGRESS.md) for what works, [STATUS.md](STATUS.md) for the last
release, [plan.md](plan.md) for the checklist.
Link to them rather than copy them.

## Sections, in order

1. **Header.** Centred block: the name, a one-line description, badges (CI,
   OpenSSF Best Practices, licence, Rust edition, status) and a row of doc
   links.
2. **Warning callout** (`> [!WARNING]`) saying the project is pre-alpha. Remove
   it only when the owner says voco-rs is ready for use.
3. **Pitch.** One paragraph on what voco-rs is, then a short bold-led list of
   what exists. Each item must be true of merged code today.
4. **Status.** What works today, what is checked only against fakes and what
   is not there yet, in a few lines, then the current focus. Then, centred:
   - the score badge (`docs/progress/score.svg`);
   - the treemap, one tile per feature, in light and dark
     (`docs/progress/map-light.svg` and `map-dark.svg` in a `<picture>`),
     both linking to [PROGRESS.md](PROGRESS.md);
   - a short key to the colours.

   Below them, a table of areas with a state word and a short note. The word
   comes from the area's score in PROGRESS.md: Works from 85%, Mostly works
   from 60%, Partial below that, Missing at 0. Then a link to PROGRESS.md for
   the evidence and the score, and the links to STATUS.md, plan.md and
   known-limits.md.
5. **How it fits together.** The crate table, and a pointer to the planned
   crates in the spec. Add a Mermaid diagram once there are enough crates to
   need one.
6. **Roadmap.** A Mermaid diagram of milestones, with arrows for real
   dependencies only.
7. **Building and testing.** The exact commands CI runs, each in its own
   `bash` block.
8. **Contributing and licence.**

A "first conversation" Rust example and a "Try it" section are added once a
usable public API and a runnable example exist. Until then the README has no
Rust block: an example that is not compiled would drift.

## Rules

- **Code that runs.** Every Rust block in the README must be a doctest, hooked
  in with `#[doc = include_str!(...)]` in a crate's `lib.rs`. Mark anything that
  is not Rust (`bash`, `text`, `mermaid`). After changing an example, break one
  assertion and check that the doctest fails.
- **Output is real.** Paste output from an actual run. If it is shortened, say
  so.
- **Update with the work.** When a PR changes what works, it updates the
  feature table in PROGRESS.md and, if needed, the roadmap, and ticks plan.md.
- **Claims only from merged code.** A branch that is not merged is described as
  in flight, never as done.
- **No numbers that go stale.** Test counts live in STATUS.md, not here.
- **Renders on GitHub.** GitHub-flavoured Markdown only: tables, callouts,
  Mermaid, and plain HTML for centring.
- **Prose style.** Plain and short. Present tense for what exists, future for
  what is planned.
- **Progress comes from PROGRESS.md.** A feature's state is written only in
  the table in [PROGRESS.md](PROGRESS.md), and each row cites the test it
  rests on or says why there is none. Do not edit the pictures by hand: they
  are generated. `crates/voco-core/tests/progress_map.rs` works the treemaps,
  the badge, the overall score and the area words in the README table out of
  that file, and fails if any is out of date. After changing PROGRESS.md, run
  `VOCO_UPDATE_PROGRESS=1 cargo test -p voco-core --test progress_map` and
  commit the pictures. Fix the README table's words by hand; the test tells
  you which are wrong.
