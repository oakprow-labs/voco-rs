# README guide

How README.md is laid out and written, so changes keep it consistent. Change
this guide in the same PR as any change to that layout. Adapted from
rcad-kernel's guide.

## Purpose

The README is the front page. A reader should learn three things in under a
minute: what voco-rs is, what works today, and how it is built. Detail belongs
in docs/: [spec.md](spec.md) for the design and milestones,
[STATUS.md](STATUS.md) for progress, [plan.md](plan.md) for the checklist.
Link to them rather than copy them.

## Sections, in order

1. **Header.** Centred block: the name, a one-line description, badges (CI,
   licence, Rust edition, status) and a row of doc links.
2. **Warning callout** (`> [!WARNING]`) saying the project is pre-alpha. Remove
   it only when the owner says voco-rs is ready for use.
3. **Pitch.** One paragraph on what voco-rs is, then a short bold-led list of
   what exists. Each item must be true of merged code today.
4. **At a glance.** A feature table with these markers:
   - ✅ done: merged, acceptance check met;
   - 🚧 in progress: part merged or a branch under way;
   - 🔜 planned, none started;
   - 💤 later.

   Third column: the milestone. It mirrors [plan.md](plan.md).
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
  feature table and, if needed, the diagram, and ticks plan.md. A milestone
  that starts gets 🚧; when its acceptance check passes, ✅.
- **Claims only from merged code.** A branch that is not merged is described as
  in flight, never as done.
- **No numbers that go stale.** Test counts live in STATUS.md, not here.
- **Renders on GitHub.** GitHub-flavoured Markdown only: tables, callouts,
  Mermaid, and plain HTML for centring.
- **Prose style.** Plain and short. Present tense for what exists, future for
  what is planned.
