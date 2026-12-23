# 135. Decisions files move to docs/adr with plain names

Status: accepted, 2026-12-23.

## Context

Decisions files were named `docs/decisions/PR-<number>.md`. The name did not say
what was decided, so finding a decision meant opening files or knowing its pull
request. The project owner decided to give them plain names in `docs/adr/`.

## Decision

- A decisions file is `docs/adr/<number>-<plain-name>.md`. The number is the pull
  request's number, zero-padded to four digits, so files sort in order.
- All 129 existing files moved and kept their numbers. Their text is unchanged
  except for 32 link targets in 22 files, which had to follow the move. Old names
  in plain text and in link texts stay.
- [README.md](README.md) gives the naming rule, the headings for new files, and
  how to find a file from its old name.
- The lines of `AGENTS.md`, `docs/spec.md` and `CHANGELOG.md` that named the old
  folder now name `docs/adr/`.

## Rejected

These alternatives are the author's own; no source gives them.

- Numbering the files 1, 2, 3 without regard to the pull request. Two open
  branches could take the same number, and old mentions of `PR-<number>.md` would
  no longer lead to a file.
- Rewriting the old names in the text of old files. The files are append-only,
  and the number already leads to the new file.
- Leaving a pointer file at each old path. That keeps 129 extra files only for
  old links.

## Consequences

- Links to `docs/decisions/` on a branch stop working. Links to a fixed commit
  still work.
- The file system no longer stops two files from sharing a number, because their
  names can differ.
- Revisit: if a number is ever used twice; add a test that reads `docs/adr/` and
  fails on a repeated number or a name that does not fit the pattern.

Sources: this rests on the project owner's decision; there is no public link for
it.
