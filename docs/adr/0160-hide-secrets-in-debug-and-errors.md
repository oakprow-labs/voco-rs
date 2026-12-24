# 160. Hide secrets in Debug and errors, and limit the wait for an error body

Status: accepted, 2026-12-24.

## Context

The stress test before the release printed the settings of both Mid crates with `{:?}` and got the API key in full, and the password in the base address. [SECURITY.md](../../SECURITY.md) lists keys that leak into logs, events, errors or files as in scope. Other public types and some errors had the same leak.

It also found that an HTTP error was never reported if its body did not end. The Mid knew the status, but first read the body until it ended or had at least 4096 bytes. `voco talk` then said that the middle took too long, so a wrong key looked like a slow server.

## Decision

- **`Debug` is written by hand for the types that hold a secret:** `OpenAiCompatConfig`, `AnthropicConfig`, `HttpFetcher`, `WebSocketLaunch`, `ChildCommand` and the `Middle` of `voco`. A key or token shows as `None` or `Some("[hidden]")`, so a log still tells whether one was set. Each implementation names every field, so a new field does not compile until someone decides how to show it.
- **In an address, all before the last `@` and all after the first `?` is hidden.** Some servers take a key as `?key=...`, and a signed download address has its signature there. The rule works on the text and not on a parsed address, because a mistyped address must not leak either. If the `@` comes after the `?`, only the scheme is shown.
- **Errors follow the same rule:** those of `HttpFetcher`, of `WebSocketLaunch` and of the command line of `voco`. Of an argument with an `=`, `voco` also hides all that follows the `=`, whatever the name before it, because `voco talk VOCO_LLM_API_KEY=...` is an easy slip. If there is an `@` after the `=`, the argument may be an address with the `=` in its password. Then nothing of it is shown, unless it starts like a flag: with a hyphen, and without a `:` before the `=`. The `:` covers an address that comes right after a flag because the space is missing.
- **`ChildCommand` hides the values of its environment, but not the names or the arguments.** Other users of a machine can often read the arguments of a program anyway.
- **The function that hides is a private file, the same in five crates,** as `sse.rs` and `run.rs` are in the two Mid crates.
- **The body of an HTTP error is read for at most 1 s in all.** Then the error has the status and what has arrived. A part that arrives exactly at 1 s still counts.
- **A Mid run still has no time limit of its own.** Its documentation now says so, and that the caller must cancel it or drop the stream.

## Rejected

- A type for secrets, such as `Secret<String>`, for `api_key` (author's own): it changes the type of a public field.
- Leaving `Debug` out of the settings (author's own): it breaks code that prints them, and a log could no longer tell whether a key was set.
- Hiding only the password and showing the user name (author's own): some services take the key as the user name.
- One shared function in `voco-core`, or a new crate for it (author's own): a new public name for 23 lines. `voco-testdata` does not depend on `voco-core` either.
- Showing the value if the flag exists, as in `--in=q.wav` (author's own): a key may follow `--llm-model=` by mistake too, and one rule for all is easier to explain.
- Hiding the address of a clip in the test data manifest (author's own): the manifest is a published list of public downloads.
- A limit for each part of an error body: a server that sends one byte at a time would never reach it.
- Reporting only the status, without the body (author's own): the body often says why the server refused.
- A time limit for the whole run in the Mid (author's own): how long a model may think is for the caller to say, and the engines already have `EngineOptions::mid_limit`.
- A limit in `voco-mcp` in this change: it needs a new option, so it is in [enhancements.md](../enhancements.md#an-mcp-turn-has-no-time-limit).

## Consequences

- The text of `Debug` and of these errors changed. Neither is a stable format.
- A signature or a query in an address no longer helps to find an error, because it is not shown.
- A key that stands alone on the command line, without a name and an `=` before it, is still repeated in the error, because nothing marks it as a key.
- The name of a file that cannot be used is shown in full, also if it has an `=` in it.
- A part after `#` in an address is shown, if there is no `?` before it.
- An HTTP error with a body that does not end comes up to 1 s later than its status.
- The five copies of `hidden.rs` have to be changed together. A test in `voco-adapter` compares them. In a packaged crate, which is without the others, it checks nothing.
- Revisit: a server needs more than 1 s to send the reason of a refusal; change `ERROR_BODY_WAIT` in `src/run.rs` of both Mid crates. Cheap to change.
- Revisit: another crate needs the hiding function; make it a public item of `voco-core` then. Cheap to change, but it adds a public name.

## Sources

- [RFC 3986, section 3.2.1](https://www.rfc-editor.org/rfc/rfc3986#section-3.2.1): the user information in an address, and why a password in it should not be shown
- [tokio: `time::timeout`](https://docs.rs/tokio/1.54.2/tokio/time/fn.timeout.html)
- [SECURITY.md](../../SECURITY.md), [ADR 0152](0152-build-the-voco-stages-from-flags-and-variables.md), [api-m5.md](../api-m5.md)
