# M5 API note: streaming Mid compatibility crates

Status: M5, test-author draft. Spec 3.7 item 3 names two compatibility crates, each "only mapping to the traits": OpenAI-compatible chat completions streaming (SSE, `data: [DONE]`), and Anthropic Messages SSE through our own thin client. Section 7 names the crates `voco-mid-openai-compat` and `voco-mid-anthropic`. M5's acceptance (section 8): cancelling mid-stream closes the connection within 100 ms, measured. Everything marked "chosen in M5" is a name or shape the spec did not give. voco-rs is unpublished, so each is cheap to rename. M1 names are reused unchanged.

## Named by the spec

Crates `voco-mid-openai-compat`, `voco-mid-anthropic`; `Mid`, `MidInput`, `MidOutput::{TextDelta, Done{usage}, Error}`, `seq` monotonic per turn, cancel as a message followed by closing the transport (3.8).

## Chosen in M5

| Item | Choice | Rejected alternative, and why |
|---|---|---|
| Types | `OpenAiCompatMid` + `OpenAiCompatConfig`; `AnthropicMid` + `AnthropicConfig` | One generic `HttpMid<Provider>`: the two wire formats share only the SSE framing, and a provider trait would add public names for two users. |
| Config | `Config::new(base_url, model)`, setters `api_key(..)`, `system(..)`, and for Anthropic `max_tokens(u32)` (default 1024) and `api_version(..)`; `#[non_exhaustive]`, `Default` not offered because base URL and model are required | `Default` with empty model: a request that always fails. |
| Constructor | `Mid::new(config) -> Result<Self, Error>` (client construction can fail) | Infallible `new` that panics: library code returns `Result`. |
| Base URL | OpenAI-compat: `base_url` ends before `/chat/completions` (for example `http://127.0.0.1:8080/v1`); Anthropic: ends before `/v1/messages` (for example `https://api.anthropic.com`) | Full endpoint URL: llama.cpp, vLLM and OpenAI document the `/v1` base, so users paste that. |
| Request | One request per `UserText{kind: Final}` event: `messages = [system?, user]`; `Partial` text, `UserAudio`, `Interrupted` and `ToolResult` are ignored in M5 (no request is made for a `Partial`) | Keeping history inside the Mid: history truncation by played text is M7, and a second owner of history would disagree with it. Tools: later. |
| Output | `TextDelta` per non-empty text delta, then `Done{usage}`; `seq` counts output events from 0 per run | Emitting empty deltas: nothing downstream can use them. |
| Errors | Provider-reported errors, non-2xx status, malformed `data:` JSON and a connection lost before the terminator all become `MidOutput::Error{message}` as the last event; `Err(Error::..)` stays for `Cancelled`/`Unsupported`. A cancel ends the stream with no event | `Err(Error::Backend)` for transport faults: the spec lists `Error` as a `MidOutput` variant, and one in-band path is simpler for the turn manager. |
| Usage | OpenAI: request `stream_options.include_usage = true`, take the last chunk's `usage`; missing usage gives `Usage::default()`. Anthropic: `input_tokens` from `message_start`, cumulative `output_tokens` from `message_delta` | Counting tokens ourselves: wrong for every model. |
| Cancel | The stream polls the `CancelToken` on a 10 ms tick alongside the socket read, and also obeys `MidInput::Cancel`; on cancel it drops the response, which closes the connection, and ends | Adding a wake-up (`Notify`) to `CancelToken`: changes M1's tokio-free core type for a 10 ms gain. Revisit if the 100 ms budget is measured too tight. |
| SSE | Own parser (about 60 lines): `data:` lines, comment lines (`:`) and unknown fields ignored, CRLF or LF, events split across chunks and inside UTF-8 sequences | `eventsource-stream` / `reqwest-eventsource`: extra crates for a small format. |
| HTTP | `reqwest` 0.13.5, `default-features = false`, `rustls`, no `stream` feature (`Response::chunk`) | `native-tls`/openssl: spec bans it here; `hyper` direct: more code for TLS and redirects. |
| Test server | New unpublished `voco-test-sse` crate (dev-dependency of both): a raw-TCP fake on `127.0.0.1:0` that scripts bytes and delays, captures the request, and records when the client closes | Duplicated server code in each crate's `tests/`. |

## Request shape and sources

- OpenAI-compatible: `POST {base}/chat/completions`, `Authorization: Bearer <key>` when a key is set, body `{"model", "messages":[{"role","content"}], "stream": true, "stream_options": {"include_usage": true}}`. Chunks carry text in `choices[].delta.content`; a usage chunk with empty `choices` precedes `data: [DONE]`. Source: https://developers.openai.com/api/reference/resources/chat (read 2026-12-15; the older https://platform.openai.com/docs/api-reference/chat-streaming redirects there). llama.cpp server documents the same endpoint: https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md.
- Anthropic: `POST {base}/v1/messages`, headers `x-api-key`, `anthropic-version`, `content-type: application/json`; body `{"model", "max_tokens", "stream": true, "messages":[{"role":"user","content"}], "system"?}`. Events `message_start`, `content_block_start`, `content_block_delta` (`text_delta`), `content_block_stop`, `message_delta` (cumulative `usage.output_tokens`), `message_stop`, `ping`, `error` (`{"type":"error","error":{"type","message"}}`). Source: https://platform.claude.com/docs/en/build-with-claude/streaming (read 2026-12-15). The page's examples use `anthropic-version: 2026-10-21`; that is the default, set through `api_version(..)`. Non-text content blocks (tool use, thinking) are ignored in M5.

## Dependencies

reqwest 0.13.5 (MIT OR Apache-2.0, https://crates.io/crates/reqwest); serde_json 1.0.157 (MIT OR Apache-2.0); tokio 1.54.2 (MIT, `time` for the cancel tick; tests add the runtime, `net`, `io-util`), futures 0.3.34 as in core. voco-core stays tokio-free (spec 5). Open: reqwest's `rustls` feature brings `aws-lc-sys` and `webpki-root-certs` (CDLA-Permissive-2.0, not in deny.toml's allow list); see the report.
