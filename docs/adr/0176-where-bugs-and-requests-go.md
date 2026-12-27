# 176. The README says where bugs and requests go

Status: accepted, 2026-12-27.

## Context

The README linked CONTRIBUTING.md, CLA.md and SECURITY.md, but did not say where to report a bug or ask for a feature. Only SECURITY.md mentioned public issues.

## Decision

- The README sends bugs and feature requests to the GitHub issues, and security problems to the private form described in SECURITY.md. The owner asked for the line.

## Rejected

- Relying on the Issues tab alone: a reader of the README, or of a copy of it elsewhere, is not told that reports are welcome there (the author's own).

## Consequences

- If reports move somewhere else, this sentence and the one in SECURITY.md change together.

## Sources

- [SECURITY.md](../../SECURITY.md); [OpenSSF Best Practices criteria](https://www.bestpractices.dev/en/criteria/0), "interact".
