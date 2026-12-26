# Decisions (ADRs)

One file per pull request, named `<number>-<plain-name>.md`. The number is the
pull request's number, zero-padded to four digits. The name is a few plain
words in lower case, joined by hyphens, that say what was decided. No two files
share a number. Add the file in the same pull request, once the number exists.

A new file has these parts:

    # <number>. Title in plain words

    Status: accepted, YYYY-MM-DD.

    ## Context
    ## Decision
    ## Rejected
    ## Consequences

`Status:` is `proposed`, `accepted` or `superseded by ADR <number>`. Under
`## Rejected`, give each alternative and why it lost, with links to the sources
it rests on. Where a choice could go the other way later, add `Revisit: <what
would change it>; <where the change would be made>` under `## Consequences`.
Files are append-only: correct an earlier one by adding an
`Edit (YYYY-MM-DD):` paragraph, never by rewriting it. Only the `Status:` line
may change.

A merged file that still says `proposed` is in force, but the project owner has
not confirmed it yet. Once the owner does, its status becomes `accepted`.

GP in these files is the project owner, the GitHub user `gpullela`.

Files up to 0134 were first written as `docs/decisions/PR-<number>.md` and keep
their text: a `## PR #N — YYYY-MM-DD` heading, then what was chosen and what was
rejected. Where older text names `PR-<number>.md`, look for the file here that
starts with the same number, zero-padded: `PR-7.md` is now `0007-` and a name.

The merged pull requests before this record existed, #1 to #6, have their
files here too, written afterwards from each PR's body and its API note. The
API notes' "Chosen in M<n>" tables give every choice with the rejected
alternative: [M1](../api-m1.md), [M2](../api-m2.md), [M4](../api-m4.md). The
entries link those tables rather than copy them.
