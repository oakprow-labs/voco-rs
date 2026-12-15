## PR #3 — 2026-12-15

Chosen: the M1 core traits, `Capabilities` and the scripted fakes. The traits `Stt`, `Mid` and `Tts` take a boxed input stream and a `CancelToken` and return a boxed event stream, so they stay object-safe and tokio-free (spec section 5). A text-in, text-out `Mid` runs `[Stt, Mid, Tts]`; an audio-in, audio-out one runs `[Mid]`; any other mix is `Error::Unsupported` for now (a wiring rule the spec does not state). Payload structs that may grow are `#[non_exhaustive]` with constructors. New dependency: `futures` 0.3.34 (MIT OR Apache-2.0). Rejected, among others: `async_trait` or a sink argument (extra crate or two-sided plumbing), `tokio_util::CancellationToken` (forces tokio on every backend), typed JSON tool arguments (needs `serde_json`), one error type per role (more public names, no gain yet).

Every item's rejected alternative is in the [M1 "Chosen in M1" table](../api-m1.md#chosen-in-m1).

Sources: [PR #3](https://github.com/oakprow-labs/voco-rs/pull/3); [api-m1.md](../api-m1.md); [spec.md](../spec.md) sections 3.7, 5, 7 and 8 (M1).

Revisit: the public names are cheap to change until a release; the text-to-audio mixes become supported when a case needs them.
