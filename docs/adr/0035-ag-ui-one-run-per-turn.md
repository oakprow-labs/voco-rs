## PR #35 — 2026-12-15

Chosen: M5a part 2 as a new crate `voco-agui` (depends on `voco-core` and `serde` only) with a push mapper, `AguiMapper`, that turns voco's Mid and Tts events and turn start, finish and cancel into AG-UI 1.0 events (`AguiEvent`, `#[non_exhaustive]`, JSON tag `type`, camelCase fields). Rejected: a module of `voco-mcp` (an AG-UI consumer, usually HTTP with server-sent events, would pull in rmcp and tokio), and placing it in `voco-wire` (that crate is voco's own versioned format, not a third-party protocol). Every choice and its rejected alternative is in the "Chosen in M5a part 2" table of [api-m5a.md](../api-m5a.md).

Run and cancel: one voco turn is one AG-UI run (`runId` `turn-<n>`). Rejected: one run per session, because a run cannot be cancelled and continued, so an interruption would end the whole session's run. The run finishes as `success` only after both Mid `done` and Tts `done`, so a barge-in during playback is still reported as a cancelled run. A cancel closes any open message and sends `RUN_FINISHED` with the cancelled outcome. Rejected: `RUN_ERROR` for a cancel, because AG-UI reserves it for failures. An event from a new turn cancels the open run, because AG-UI forbids a nested `RUN_STARTED`. Rejected (the author's own option): buffering the new turn until the old run ends.

Mid error: `RUN_ERROR` with code `mid_error`, sent with any open message still open. AG-UI 1.0's lifecycle page says `RUN_ERROR` "ends whatever was still open along with the run". Rejected: closing the message first, which a review asked for. `TEXT_MESSAGE_END` would mark cut-off text complete, and unlike cancel the spec does not require the close. A test checks that a stream with an error mid-message still validates.

Usage: Mid `done` usage goes on `RUN_FINISHED` as one `{inputTokens, outputTokens, totalTokens}` entry. All-zero usage is left out, because voco's `Usage::default()` means "not reported" and AG-UI forbids a zero for a count it has no data for. Rejected (the author's own option): always sending usage, because the fakes would then report zeros as real counts.

Not mapped: Mid and Tts audio (AG-UI has no audio event), Stt events (AG-UI user input arrives with the run request), and turn signals other than cancel. Rejected for now: `CUSTOM` events for these. They can be added later without breaking anything.

Revisit: if an AG-UI consumer needs every message closed before `RUN_ERROR`, call `close_text` in the `MidOutput::Error` branch of `AguiMapper::mid` (`crates/voco-agui/src/mapper.rs`). If consumers need audio or transcripts, add `CUSTOM` events. Both are cheap. The type names, ids and mapping are a provisional public interface. voco-rs is unpublished, so renames are cheap until a release.

Sources: [spec.md](../spec.md) section 8 row M5a; AG-UI 1.0 specification, https://docs.ag-ui.com, repository https://github.com/ag-ui-protocol/ag-ui at commit e1a053f (`docs/spec/1.0/events/lifecycle.mdx`, `docs/spec/1.0/events/text-messages.mdx`, `sdks/typescript/packages/core/src/generated/schemas.ts`), MIT licence, read as reference only and nothing copied; [api-m5a.md](../api-m5a.md).

Edit (2026-12-15): PR #47 maps a non-empty final Stt transcript to the `CUSTOM` event `voco.transcript`; partials and the other Stt events stay unmapped. See [PR-47.md](0047-ag-ui-final-transcript-as-custom-event.md).
