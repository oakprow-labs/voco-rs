# Releasing

This page covers one thing: a new crate's first publish to [crates.io](https://crates.io/). Every crate here sets `publish = false` today, so none can be published. When and under what names to publish is the owner's choice. A publish cannot be undone: a yanked version is only hidden.

crates.io only takes [trusted publishing](https://crates.io/docs/trusted-publishing) for a crate it already has. The `First publish` workflow creates a crate, once, with a token. It never adds a version to a crate that is already there.

## Set up once

Do this before the first run.

1. In the repository settings, under Environments, make `crates-io-first-publish`:
   - Required reviewers: `gpullela` and nobody else. Leave "Prevent self-review" off.
   - Deployment branches and tags: "Selected branches and tags", with one branch rule, `main`.
   - Turn off "Allow administrators to bypass configured protection rules".
2. Make a crates.io token with the `publish-new` scope only, a short expiry and, if you can, the crate name pattern `voco-*`.
3. Save it as the secret `CARGO_REGISTRY_TOKEN` of that environment. An organisation or repository secret of the same name also works, but the environment does not hold it back: any workflow on any branch can read it without an approval ([GitHub on secrets](https://docs.github.com/en/actions/reference/security/secure-use)).

The workflow refuses to go on if the environment is missing or set up otherwise, because GitHub [creates a missing environment without any protection](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments). It does not check the bypass setting.

## For each new crate

1. In a PR, let the crate be published: its `publish` setting in its `Cargo.toml`. Get that into `main`, with `Cargo.lock` up to date and CI green.
2. Every crate of ours that it depends on, also for development with a version, must already be on crates.io at that version. So publish in dependency order. For example, `voco-core` needs `voco-audio` first.
3. Run `First publish` by hand on `main` and give the crate's name. It checks everything, does a dry run and then waits for approval. Approve it.
4. If the run fails at or after the upload, look on crates.io before you run it again: the crate may be there.

crates.io lets one user create five new crates at once, then [one every ten minutes](https://github.com/rust-lang/crates.io/blob/main/src/rate_limiter.rs).

## Later versions

There is no `release.yml` here yet; adding one is separate work. Later versions are to go out from it through trusted publishing. Once it exists, for each crate:

1. On crates.io, in the crate's settings, add a trusted publisher: owner `oakprow-labs`, repository `voco-rs`, workflow `release.yml`, and the environment that `release.yml` uses.
2. Then turn on the setting that allows trusted publishing only.
3. Add the crate to the list of crates that `release.yml` publishes.
