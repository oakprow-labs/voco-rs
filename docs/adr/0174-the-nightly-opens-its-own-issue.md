# 174. The nightly report makes and finds its own issue

Status: accepted, 2026-12-26.

## Context

The `report` job of the nightly workflow posted to the issue whose number was in the repository variable `NIGHTLY_ISSUE`, and stopped with an error without it. The variable was never set, so the job failed also on [a night where every other job passed](https://github.com/oakprow-labs/voco-rs/actions/runs/51935589310).

## Decision

- The job looks for its issue: written by `github-actions[bot]`, with `<!-- nightly-issue -->` in the body, open or closed, not a pull request. The oldest one counts. It reads the [list of repository issues](https://docs.github.com/en/rest/issues/issues#list-repository-issues), filtered by creator.
- A bad night, or surviving mutants, creates the issue ("Nightly CI") if there is none. A green night never creates one.
- A failed lookup is an error, so it cannot lead to a second issue.

## Rejected

- Setting `NIGHTLY_ISSUE` by hand: an administrator has to create an issue and the variable, and the job fails until both exist.
- Finding the issue by its title: anyone can open an issue with that title in a public repository.
- A label to mark the issue (the author's own alternative): it needs a label to be made and kept.
- The search API (the author's own alternative): its index can lag behind, which could give a second issue.

## Consequences

- No setup. The first bad night opens the issue.
- If the marker is removed from the body, the next bad night opens a new issue.
- Scheduled runs use the workflow on `main`, so they change with the next release.

Revisit: when the report should go to an issue that people opened; read its number from a variable in the `report` step of `.github/workflows/nightly.yml`, and keep the lookup as the fallback.

## Sources

- [The nightly workflow](https://github.com/oakprow-labs/voco-rs/blob/gpullela/dev/.github/workflows/nightly.yml)
- [List repository issues](https://docs.github.com/en/rest/issues/issues#list-repository-issues)
- [Events that trigger workflows: schedule](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#schedule)
