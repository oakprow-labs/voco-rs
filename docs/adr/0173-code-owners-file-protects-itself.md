# 173. The code owners file protects itself

Status: accepted, 2026-12-26.

## Context

`.github/CODEOWNERS` had one line, `* @gpullela`. [The last matching line wins](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/customizing-your-repository/about-code-owners), so any line added below it could give the workflows or the file itself to somebody else.

## Decision

The lines for `.github/`, the workflows and the file itself stand last and name `@gpullela`. A new owner's line goes above them.

## Rejected

- Keeping the one line, the author's own alternative: it is enough while there is one owner, but the next owner's line would then come last.
- A push ruleset that refuses pushes to these paths: GitHub offers it for [private and internal repositories](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/creating-rulesets-for-a-repository) only, and this one is public.

## Consequences

- Nothing changes today, because `*` already names the same owner.
- On `main` the ruleset asks for a code owner's approval; on `gpullela/dev` it does not. Rulesets are not in the repository, and only an administrator can change them.

Revisit: when another person should own a part of the code; add a line above the last block.
