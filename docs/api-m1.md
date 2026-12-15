# M1 API note: core traits, fakes, harness

Status: M1, test-author draft. Spec sections 3.7, 7 and 8 name the roles, the events and `Capabilities` but leave exact signatures to M1. Everything marked "chosen in M1" is a name or shape the spec did not give. voco-rs is unpublished, so each is cheap to rename.

## Named by the spec

`Stt`, `Mid`, `Tts`, `Capabilities` (fields `takes_text`, `takes_audio`, `emits_text`, `emits_audio`, `can_speculate`, `native_turn_taking`, `sample_rates`, `needs_gpu`), `SttEvent`, `MidInput`, `MidOutput`, `TtsInput`, `TtsOutput` and their variants (3.7), `turn_id`, `spec_id`, `seq`. All enums and option structs are `#[non_exhaustive]`; option structs get `Default` plus setters (section 7).

## Chosen in M1

| Item | Choice | Rejected alternative, and why |
|---|---|---|
| IDs | `TurnId(u64)`, `SpecId(u64)` newtypes; `seq: u64` | Bare `u64`: a turn id passes for a spec id. |
| Envelope | `Event<T> { turn_id, seq, kind: T }` with `Event::new` | `turn_id` and `seq` inside every variant: repeated 20 times, easy to forget one. |
| Audio | `AudioFrame { samples: Vec<f32>, sample_rate: u32 }` | `Arc<[f32]>`: cheaper clones but premature before M3 measures. |
| Text range | `TextRange = Range<usize>`, byte offsets into the turn's cumulative TTS text | Char offsets: need a scan to index. |
| Text kind | `TextKind { Partial, Final }` | `bool is_final`: unreadable at call sites. |
| Cancel target | `CancelTarget { Turn(TurnId), Spec(SpecId) }` inside `MidInput::Cancel` | Two variants: duplicates the Cancel meaning. |
| Tool and usage | `ToolCall { id, name, arguments: String }`, `ToolResult { id, output: String }`, `Usage { input_tokens, output_tokens: u64 }` | Typed JSON arguments: needs `serde_json`; strings keep the core dependency-free. |
| Stream alias | `EventStream<T> = BoxStream<'static, Result<Event<T>, Error>>` | Writing the type out at each trait: noisy. |
| Traits | `fn capabilities(&self) -> Capabilities` and `fn run(&self, input: BoxStream<'static, X>, cancel: CancelToken) -> BoxStream<'static, Result<Event<Y>, Error>>` | `async_trait` or a `Sink` argument: extra crate or two-sided plumbing; `BoxStream` keeps traits object-safe and tokio-free (spec section 5). `&self` so one backend serves many turns. |
| Cancellation | `CancelToken`: cloneable, `Arc<AtomicBool>`, `cancel()`, `is_cancelled()`; a backend stops yielding once it is set | `tokio_util::CancellationToken`: forces tokio on every backend. Spec names no token type. |
| Errors | One `#[non_exhaustive] enum Error { Cancelled, Unsupported(String), Backend(String) }` | One error per role: more public names and no gain yet. |
| Fakes | `ScriptedStt::new(turn_id, Vec<SttEvent>)`, `EchoMid::new()` (text in, text out), `LoopbackAudioMid::new()` (audio in, audio out), `ScriptedTts::new()` | One configurable fake: hides which capability set a test uses. |
| Harness | `async fn run_conversation(stt, mid, tts, input: Vec<AudioFrame>) -> Result<ConversationReport, Error>`; the wiring is read from `mid.capabilities()` | A pipeline builder type: no state to hold yet; M2 adds the turn manager. |
| Report | `ConversationReport { stages: Vec<Stage>, user_text: Vec<String>, agent_text: String, audio: Vec<AudioFrame> }`, `Stage { Stt, Mid, Tts }` | Counting calls on the fakes: tests would reach into fake internals. |

## Wiring rules (from section 3.7)

- Mid takes text and emits text: run STT, then Mid, then TTS (`stages == [Stt, Mid, Tts]`).
- Mid takes audio and emits audio: skip STT and TTS (`stages == [Mid]`).
- Any other combination, or no input or output at all: `Error::Unsupported`. Text-in with audio-out and the reverse are not an M1 case.
- `native_turn_taking` and side-tap transcripts are not exercised in M1.

## Fake behaviour (what the tests pin down)

- `ScriptedStt` yields its script in order with `seq` 0, 1, 2, and stops, without error, once the token is cancelled.
- `EchoMid` answers a `Final` text with `TextDelta("echo: " + text)` then `Done`; it ignores `Partial` text (speculation is M8b).
- `LoopbackAudioMid` returns each `UserAudio` frame as an `AudioFrame`, then `Done` when the input ends.
- `ScriptedTts` returns one `Audio` frame per `Text` delta (16 samples per byte, 16000 Hz), its `covers_text_range` the bytes of that delta in the running text, `Done` on `Flush`, and nothing after `Cancel`.
- `ScriptedTts` numbers its `seq` per output event (0, 1, 2 ...), not per input event.

## Dependencies

`futures` 0.3.34, MIT OR Apache-2.0, https://crates.io/crates/futures (stream types and `executor::block_on` for tests; no tokio). `futures-core` is pulled in by it.

`AudioFrame`, `ToolCall`, `ToolResult` and `Usage` are `#[non_exhaustive]` with a `new` constructor, so fields can be added later (channels, cache tokens). Rejected: plain structs, which break every caller that builds one with literal syntax when a field is added.
