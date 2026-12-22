## PR #126 — 2026-12-21

Chosen: the heard text of an interrupted reply is sent as AG-UI `CUSTOM` `voco.heard` with `{turnId, text}`, through `AguiMapper::heard(TurnId, &str)`, called before `cancel_turn`; the caller supplies the text (`MidInput::Interrupted`, `Conversation::heard_text()`, `crates/voco-core/src/duplex.rs`). Names are provisional. Rejected: a `MESSAGES_SNAPSHOT` holding only the assistant message, because AG-UI defines it as the complete history (https://docs.ag-ui.com/concepts/events) and the reference client removes messages missing from it (https://github.com/ag-ui-protocol/ag-ui/blob/main/sdks/typescript/packages/client/src/apply/default.ts). Rejected: a full snapshot, which needs user message ids and tool results the mapper never sees.

Chosen: `heard` sends only inside the open run of that turn, and sends empty text. Rejected (the author's own): the `playback` lifecycle, where an unknown turn opens a run and cancels the open one, only to report on a reply that was never streamed. Rejected (the author's own): dropping empty text as `transcript` does, which would leave the client showing a reply the user heard none of.

Known limit: a run closes once Mid `done` and Tts `done` are seen (`crates/voco-agui/src/mapper.rs`, `finish_if_done`), which can be before playback ends, and heard text is then dropped. The caller can hold back Tts `done` until playback ends.
Revisit: if a driver cannot hold back Tts `done`; add an end-of-playback call to `AguiMapper` that keeps the run open until then. It is additive in the API but changes when `RUN_FINISHED` is sent.
