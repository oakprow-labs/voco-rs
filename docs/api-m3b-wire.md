# M3b API note: the wire format (voco-wire)

Status: provisional. One wire format for the bindings, the golden logs and the M9a adapter until spec questions 12 and 17 are settled (GP, 2026-12-15). Names are working names; nothing is published.

## Format

One JSON object per event, one per line (JSON Lines), field order fixed so logs compare byte for byte:

`{"v":1,"stage":"stt|mid|tts","turn_id":N,"seq":N,"kind":{"type":"...", ...}}`

- `v` is `WIRE_VERSION`, always first. A change that breaks a reader bumps it.
- `kind.type` is the snake_case variant name; its fields are the variant's fields.
- `u64` values are written as plain integers; non-finite floats as `null`.
- Audio is never inlined. An event carrying samples holds `"audio":{"id":N,"sample_rate":R,"samples":S}`; the samples travel separately as binary, `id` counting up from 0 per encoder or session.
- The text range of a TTS frame is `"covers_text_range":[start,end]`.
- A line is at most `MAX_LINE_BYTES` (1 MiB, 1 048 576 bytes), its newline not counted. Escaping can double a text's size, so the limit is on the encoded line, not the text. `Encoder::encode` returns `WireError::LineTooLong { bytes }` for a longer one and its audio ids do not advance; the caller keeps each event under the limit (a long text delta sent as several deltas, each with its own seq). Readers such as `voco-adapter` accept every line up to the limit.

## Variants (v1)

| Stage | `type` and fields |
|---|---|
| stt | `partial{text,stable_prefix_len}`, `final{text,start_ms,end_ms}`, `revision{replaces_from}`, `speech_started`, `speech_stopped`, `end_of_turn_hint{p}` |
| mid | `text_delta{text}`, `audio{audio}`, `tool_call{id,name,arguments}`, `done{input_tokens,output_tokens}`, `error{message}` |
| tts | `audio{audio,covers_text_range}`, `done` |

Only stage outputs are logged. Inputs to a stage are derived from earlier outputs and are not repeated.

## Golden log

`crates/voco-wire/tests/golden/fake_conversation.jsonl` is the M1 scripted conversation (`ScriptedStt`, `EchoMid`, `ScriptedTts`). It was written by hand from the fakes' documented behaviour in [api-m1.md](api-m1.md) before the encoder existed; `tests/golden.rs` checks the encoder against it byte for byte.
