# Security policy

## Reporting a vulnerability

Please report vulnerabilities privately through GitHub's private vulnerability
reporting:
[open a private advisory](https://github.com/oakprow-labs/voco-rs/security/advisories/new)
(Security tab, "Report a vulnerability"). Do not open a public issue, pull
request or discussion for a security problem.

Include what you found, how to trigger it (input, configuration or call
sequence), and the commit you tested. A small failing test or audio clip is the
most useful thing you can send.

## Supported versions

voco-rs is pre-1.0. Only the latest commit of the development branch,
`gpullela/dev`, is supported; fixes reach `main` with the next release.
Released versions, 0.2.0 included, get no separate patches.

## What is in scope

voco-rs is a streaming voice pipeline that talks to model servers and is meant
to be embedded through its C interface and language bindings, so we care most
about:

- API keys or other credentials leaking into logs, events, errors or files.
- Hostile or malformed responses from a model server or other network peer
  (streaming events, headers, JSON) that cause a panic, a hang, unbounded
  memory use or a request to an unintended host.
- Downloaded test data or model files accepted without their pinned checksum.
- Memory safety at the C interface and in the bindings: invalid pointers,
  lengths or handles that can corrupt memory instead of returning an error.
- Any `unsafe` code that is unsound.
- Audio or transcripts sent anywhere the caller did not configure.

Wrong transcripts, latency, audio quality and missing features are not
security issues. Report those as public issues on this repository.

## What to expect

We aim to acknowledge reports and to tell you what we decide, but this is a
small project and we make no promise about response or fix times. We will
credit you in the fix if you want that.
