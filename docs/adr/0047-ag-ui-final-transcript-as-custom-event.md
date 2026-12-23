## PR #47 — 2026-12-15

Chosen: a final Stt transcript maps to an AG-UI `CUSTOM` event named `voco.transcript` with `value` `{text, final: true, turnId}`, through a new `AguiMapper::stt(&Event<SttEvent>)` beside `mid` and `tts`, under the existing lifecycle rules (opens the run if first, sent inside the open run without closing an open message, dropped for a closed turn or after a run error). Rejected: a user message (`TEXT_MESSAGE_START` with `role` `user`), because AG-UI user input arrives with the run request and a consumer would see a second conversation message. Rejected (the author's own option): `value` as `serde_json::Value`, which gives no type to match on and would make `serde_json` a dependency of the library; the typed `CustomEvent::Transcript(Transcript)` is used instead, and an unknown `CUSTOM` name does not deserialise.

`turnId` is the voco turn id as a number, as `turn_id` on the M3b wire. Rejected (the author's own option): the string `turn-<n>`, which repeats `runId`.

Empty final: emits nothing and opens no run, so it never cancels the open run; one space is text and is sent. Rejected: sending it (an empty user transcript is no input, and a run opened for it would have no reply to end it) and opening the run as an empty `text_delta` does (an empty final is not the start of a reply).

Partials, revisions and the other Stt events stay unmapped. Rejected for now: `voco.transcript` with `final: false`, because partials are revised rather than appended, so a consumer would need the revision rules too. The enhancements entry is narrowed to partials, `voco.playback`, the heard text and `MESSAGES_SNAPSHOT`.

Revisit: if consumers need live partials, emit `final: false` from the `SttEvent::Partial` arm of `AguiMapper::stt` (`crates/voco-agui/src/mapper.rs`) once a revision rule is written; cheap and additive. The event name `voco.transcript`, the method `stt` and the types `CustomEvent` and `Transcript` are provisional public names; voco-rs is unpublished, so renames are cheap until a release, after which they break consumers.

Sources: [enhancements.md](../enhancements.md) "AG-UI carries no audio, partial-transcript or heard-text events"; [api-m5a.md](../api-m5a.md) rows marked "M5a follow-up"; [PR-35.md](0035-ag-ui-one-run-per-turn.md); AG-UI 1.0 specification, https://docs.ag-ui.com (events: https://docs.ag-ui.com/concepts/events, `CUSTOM` with `name` and `value`), repository https://github.com/ag-ui-protocol/ag-ui (`docs/spec/1.0/events/lifecycle.mdx`), MIT licence, read as reference only and nothing copied.
