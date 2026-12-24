# 137. Run OpenSSF Scorecard weekly without publishing

Status: accepted, 2026-12-23.

## Context

[OpenSSF Scorecard](https://github.com/ossf/scorecard) runs supply-chain checks on how a repository is set up, such as pinned dependencies, token permissions and branch rules. On 2026-12-23 the project owner approved a new workflow file for it, with publishing and the badge off, and asked for the work to stop if it needed a token.

## Decision

- The [OpenSSF Scorecard action](https://github.com/ossf/scorecard-action/releases/tag/v2.6.0) (v2.6.0, [Apache-2.0](https://github.com/ossf/scorecard-action/blob/23f22cd43608bae7a1f1fa2603d7314dee9538a5/LICENSE)) runs in its own workflow, [scorecard.yml](../../.github/workflows/scorecard.yml), weekly on `main` and by hand. It is not a required check.
- `publish_results` is off, so nothing goes to the public Scorecard API and there is no badge. The job has only its `GITHUB_TOKEN`, with `security-events: write`; a public repository can be read without a permission. The results are still readable: the action [prints them in the job log](https://github.com/ossf/scorecard-action/blob/23f22cd43608bae7a1f1fa2603d7314dee9538a5/internal/scorecard/format.go) of a public repository.
- The results are kept as an artifact for 30 days and also sent to code scanning. The upload needs no repository setting, because GitHub Code Security is [on by default for public repositories](https://docs.github.com/en/code-security/reference/code-scanning/sarif-files/troubleshoot-sarif-uploads/ghas-required). We upload one file, so the step never runs the CodeQL command-line tool, which has [separate terms](https://github.com/github/codeql-action/blob/536ab0cf61cdc964bbc218ac93b5274e7c297b2c/README.md#license) and is [used only to merge several files](https://github.com/github/codeql-action/blob/536ab0cf61cdc964bbc218ac93b5274e7c297b2c/src/upload-lib.ts#L623).
- `cache-mode: none`. The job uses no cache, and without the key a scheduled or manual run on `main` [may write the caches](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching) that `ci.yml` and `nightly.yml` restore.

## Rejected

- Leaving out `cache-mode` (the author's own) because [actionlint 1.7.12 and older report the key as unknown](https://github.com/ossf/scorecard-action/blob/23f22cd43608bae7a1f1fa2603d7314dee9538a5/README.md#workflow-linters).
- Publishing the results, which [signs them into a public transparency log and sends them to the Scorecard API](https://github.com/ossf/scorecard-action/blob/23f22cd43608bae7a1f1fa2603d7314dee9538a5/signing/signing.go), and [needs `id-token: write`](https://github.com/ossf/scorecard-action/blob/23f22cd43608bae7a1f1fa2603d7314dee9538a5/README.md).
- A [personal access token](https://github.com/ossf/scorecard-action/blob/23f22cd43608bae7a1f1fa2603d7314dee9538a5/docs/authentication/fine-grained-auth-token.md). It adds only the admin settings of classic branch protection, which `main` does not use, and the experimental Webhooks check; rulesets are [readable without it](https://github.com/ossf/scorecard/blob/v5.7.0/docs/checks.md#branch-protection).
- A run on every push to `main` (the author's own). The action can run on `schedule` alone, and `main` moves only at a release.
- The `branch_protection_rule` trigger of the [upstream example](https://github.com/ossf/scorecard-action/blob/df56f2da613afd0cc697279be0dc6885df9bce34/examples/scorecard.yml) (the author's own). `main` is protected by rulesets, not by a branch protection rule.

## Consequences

- The workflow starts only once it is on `main`: [`schedule` and `workflow_dispatch`](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows) need the file on the default branch, and the action [refuses other branches](https://github.com/ossf/scorecard-action/blob/23f22cd43608bae7a1f1fa2603d7314dee9538a5/options/options.go).
- Upstream calls `workflow_dispatch` [experimental](https://github.com/ossf/scorecard-action/blob/23f22cd43608bae7a1f1fa2603d7314dee9538a5/README.md); if it breaks, the weekly run still works.
- The SHA does not fix the container, which the action [names by tag](https://github.com/ossf/scorecard-action/blob/23f22cd43608bae7a1f1fa2603d7314dee9538a5/action.yaml); on 2026-12-23 that tag was `sha256:7f092e5a4a363af001cca6cdb04f111e212173ba602336104394e7febc2c6e48` ([enhancements.md](../enhancements.md)).
- Revisit: the project owner wants a public badge; set `publish_results: true` and add `id-token: write` in `.github/workflows/scorecard.yml`. Cheap to reverse, except that published results stay in the public log.
- Revisit: the project owner does not want the results readable in the job log; delete `.github/workflows/scorecard.yml`. Cheap to reverse.

## Sources

Checked 2026-12-23: the [v2.6.0 release](https://github.com/ossf/scorecard-action/releases/tag/v2.6.0), its files at commit `23f22cd43608bae7a1f1fa2603d7314dee9538a5`, and the other pages linked above.
