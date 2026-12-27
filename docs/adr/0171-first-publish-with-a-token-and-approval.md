# 171. A new crate's first publish uses a token and an approval

Status: accepted, 2026-12-26.

## Context

No crate here may be published yet ([0122](0122-crate-metadata-without-publishing.md)). When one may, [trusted publishing](https://crates.io/docs/trusted-publishing) cannot create it: the [crates.io publish code](https://github.com/rust-lang/crates.io/blob/main/src/controllers/krate/publish.rs) refuses a trusted publishing token for a new name, and [RFC 3691](https://rust-lang.github.io/rfcs/3691-trusted-publishing-cratesio.html) leaves first publishes to API tokens. So a new crate needs a token once.

Two facts about GitHub shape the design. A job that names a missing environment [creates it with no protection](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments). And an organisation or repository secret is [readable by workflows of anyone with write access](https://docs.github.com/en/actions/reference/security/secure-use), whatever any environment says.

## Decision

- A separate workflow, `first-publish.yml`, run by hand with one crate name, publishes that crate only if crates.io answers 404 for it. It never adds a version to a crate that exists.
- The upload job runs on the environment `crates-io-first-publish`: the owner as only required reviewer, deployments from the branch `main` only. The owner makes it by hand.
- A job that does not name the environment reads it through the API first and fails unless it is set up that way. The upload job reads it again, because a re-run of failed jobs skips the first job.
- The workflow reads `secrets.CARGO_REGISTRY_TOKEN` in the upload step only. We advise storing it as a secret of that environment, with the `publish-new` scope only ([token scopes](https://rust-lang.github.io/rfcs/2947-crates-io-token-scopes.html)).
- The package is built by [`cargo publish --dry-run --locked`](https://doc.rust-lang.org/cargo/commands/cargo-publish.html) in a job without the secret. The upload uses `--no-verify`, so no build script runs beside the token.
- CI is proved by a successful `ci.yml` run for a push of the commit to `main`.
- The checks are shell steps in the workflow, as this repository has no place for tested scripts.
- The file is self-contained, with nothing called from another repository.
- Later versions are to go out through trusted publishing from a `release.yml`, which is separate work ([RELEASING.md](../RELEASING.md)).

## Rejected

The reasons are the author's own unless a source is linked.

- Publishing the first version from a laptop (the author's own): no check of the commit and no record of the run.
- One reusable workflow called from each repository (the author's own): the token would pass through code held in another repository.
- Relying on the environment being there: GitHub [makes a missing one without protection](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments).
- Building in the upload step (the author's own): build scripts would see the token.
- A tested script for the checks (the author's own): it would bring a new folder and test setup for a few short checks.
- Refusing when administrators may bypass the environment's rules (the author's own): an administrator can change the environment anyway.

## Consequences

- Every crate sets `publish = false`, so the workflow refuses every name until the owner changes that for a crate.
- The approval protects the token only if the token is an environment secret. With an organisation or repository secret it protects only runs of this file as it is on `main`.
- The checks in the file can be removed on another branch. The environment's `main` rule, set on the server, is what stops that branch from using the environment.
- An administrator can change the environment between the check and the approval.
- A newer push to `main` cancels the older commit's CI run, so the workflow runs only on a commit whose run finished.
- The workflow can be started only once it is on `main` ([`workflow_dispatch`](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#workflow_dispatch)).
- The repository has no tests for the workflow's checks.

Revisit: if crates.io lets trusted publishing create a crate (RFC 3691 names this as a possible later step), remove `first-publish.yml`, `docs/RELEASING.md`'s set-up, the environment and the token. Cheap to reverse.
