# 177. The README shows the OpenSSF Best Practices badge

Status: accepted, 2026-12-27.

## Context

voco-rs reached the passing level of the OpenSSF Best Practices badge on 2026-12-27. The answers are the project's own statements, given by the owner, and are public on the badge site.

## Decision

- The README header shows the badge after the CI badge, and it links to the public answers. The image comes from the badge site, so it shows the current level.
- The Scorecard result stays unpublished and has no badge, as before.

## Rejected

- A fixed image that says "passing": it would stay if the level were lost (the author's own).

## Consequences

- If a practice named in the answers changes, the answers on the badge site need an update too.

Revisit: if the badge is lost or the project leaves the programme; remove one line of README.md and the word in docs/readme-guide.md. Cheap.

## Sources

- [Project 18861](https://www.bestpractices.dev/projects/18861); [the passing criteria](https://www.bestpractices.dev/en/criteria/0).
