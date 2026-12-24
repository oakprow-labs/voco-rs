# 162. Refuse server addresses that are not used as given, and report a refused reply

Status: proposed, 2026-12-24.

## Context

The stress test before the release after 0.2.0 found cases in which `voco-mid-openai-compat` and `voco-mid-anthropic` said nothing, although the user has to know:

- `AnthropicMid::new` did not look at its address. With a port above 65535 the HTTP library used port 80 or 443 instead, and sent the key there. `OpenAiCompatMid::new` has refused such an address since [ADR 0152](0152-build-the-voco-stages-from-flags-and-variables.md).
- Both crates left out a user name and a password in the address, and the HTTP library wrote them to its debug log.
- Both put their path behind a query (`?`) or a fragment (`#`), so the request went to a wrong path, unless the address was already the whole one. Both accepted `http://[]`, which names no server.
- Both left out text between the host and the port: `http://[::1].example.com:8080` went to `[::1]:8080`.
- A reply that was refused, or cut off at a length limit, ended in a plain `MidOutput::Done`, like a whole one. Anthropic sends a refusal as a normal reply with HTTP 200, and says to check `stop_reason` and to discard the partial output.

## Decision

- **One check for both crates,** in `src/address.rs`, private and the same in both. `new` runs it on the whole address, with the path added, and returns `Error::Unsupported`.
- **It also refuses** a user name or password, a query, a fragment, and brackets that hold no IPv6 address. The reason does not repeat the address, which may hold a password.
- **What follows the host is the port and nothing else:** nothing, `:`, or `:` and digits up to 65535. `:+8080` is refused too, although the HTTP library reads it as 8080.
- **An IPv6 address with the name of an interface is accepted,** as in `[fe80::1%eth0]`. That form reached a local server when tried. Any text after the `%` is accepted. One that names no interface fails at the first request, with nothing sent. An address that needs no interface, such as `::1`, also worked with any number there when tried on Linux.
- **A refused reply ends in `MidOutput::Error`, which names the reason:** `stop_reason` `refusal`, with the category and the explanation if they are given, and `finish_reason` `content_filter`. The error is sent as soon as the reason arrives. Text in the same chunk as `content_filter` is dropped.
- **A reply cut off by a length limit still ends in `Done`:** `max_tokens`, `model_context_window_exceeded` and `length`. The docs of `Done`, of both crates, of `talk` and `bench`, and of exit code 0 say so now, and [enhancements.md](../enhancements.md#a-reply-that-reached-its-length-limit-ends-like-a-whole-one) has the options.

## Rejected

- Sending the user name and password as Basic authentication: it needs the same `authorization` header as the key.
- Only documenting that they are left out (author's own): the server then answers 401 with no hint why, and the password still reaches the debug log. RFC 9110 deprecates `user:password` in such an address too.
- Putting the path in front of the query, for servers that want `?api-version=`: a new feature that nobody has asked for. It can come later without breaking anyone, as such an address is refused now.
- Accepting only a plain IPv6 address in brackets (proposed in the review of the finding): it would refuse `[fe80::1%eth0]`, which works.
- A shared crate for the check (author's own): a new name for 56 lines. The two crates already keep equal copies of `run.rs`, `sse.rs` and `hidden.rs`.
- Reporting a refusal only at the end of the stream (proposed in the review of the finding): if the connection closes before that, the error is about the connection and the reason is lost. The voice would also go on until then.
- An error for a reply cut off by a length limit: the engines drop speech that has not been played, so the user would hear less than now.
- A sign beside `Done` for such a reply in this change: it needs new public API, which is the owner's decision.

## Consequences

- An address with a user name or password, which worked where the server did not need them, has to be written without them.
- A server behind Basic authentication cannot be used, as before.
- A server that needs a query cannot be used. Before, there was a workaround: to give the whole address with a `?` or a `#` at its end, so that the added path went into the part behind it. `http://HOST/full/path?a=1&x=` and `http://HOST/full/path#` reached `/full/path`. Whoever did that can no longer.
- After a refusal an engine stops the voice and the turn fails. `voco` shows the reason and ends with exit code 1.
- The refused question stays in the history that the engines send. Anthropic says that later requests to the same model then keep getting refused. This was so before; the engines cannot tell a refusal from another error. [enhancements.md](../enhancements.md#a-refused-question-stays-in-the-history) has the options.
- The `refusal` text that OpenAI's reference lists beside `content` is not read. A reply that has only that text is an empty one, as before.
- Only scripted servers that send the documented events were tried, no real provider.
- Revisit: a server is found that needs a query; put the path in front of it, in `endpoint` of each crate and `src/address.rs`. Cheap to change.
- Revisit: refusals follow each other in real talks; leave the refused question out of the history, in `voco-engine`. That needs a way to tell a refusal from another error, which is new public API.
- Revisit: the owner accepts a sign for a cut-off reply; add it to `Usage` in `crates/voco-core/src/types.rs` and to the wire format. It breaks no caller, but its name is costly to change once released.

## Sources

- [Anthropic: stop reasons](https://platform.claude.com/docs/en/build-with-claude/handling-stop-reasons)
- [Anthropic: refusals and fallback](https://platform.claude.com/docs/en/build-with-claude/refusals-and-fallback)
- [Anthropic: refusal responses, with the fields of `stop_details`](https://platform.claude.com/docs/en/build-with-claude/refusals-and-fallback/reference/responses)
- [Anthropic: streaming refusals, with the events](https://platform.claude.com/docs/en/test-and-evaluate/strengthen-guardrails/handle-streaming-refusals)
- [OpenAI: `finish_reason` in a streamed chunk](https://developers.openai.com/api/reference/resources/chat/subresources/completions/streaming-events)
- [OpenAI: chat completions, `finish_reason` and `refusal`](https://developers.openai.com/api/reference/resources/chat)
- [RFC 9110, section 4.2.4: user information in http(s) addresses](https://www.rfc-editor.org/rfc/rfc9110#section-4.2.4)
- [http: `Uri`](https://docs.rs/http/1.6.0/http/uri/struct.Uri.html)
- [`std::net::Ipv6Addr`](https://doc.rust-lang.org/std/net/struct.Ipv6Addr.html)
- [api-m5.md](../api-m5.md), [cli.md](../cli.md), [test-changes.md](../test-changes.md)
