# Decisions

One file per pull request, named `PR-<number>.md`, from now on. Each entry
starts `## PR #N — YYYY-MM-DD` and gives, in a line or two, what was chosen and
what was rejected, with links to the sources it rests on. Where a choice could
go the other way later, add `Revisit: <what would change it>; <where the change
would be made>`. Entries are append-only: correct an earlier one by adding an
`Edit (YYYY-MM-DD):` paragraph, never by rewriting it.

Add the file in the same pull request, once the number exists.

The merged pull requests before this directory existed, #1 to #6, have their
files here too, written afterwards from each PR's body and its API note. The
API notes' "Chosen in M<n>" tables give every choice with the rejected
alternative: [M1](../api-m1.md), [M2](../api-m2.md), [M4](../api-m4.md). The
entries link those tables rather than copy them.
