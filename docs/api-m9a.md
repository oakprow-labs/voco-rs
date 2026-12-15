# M9a API note, part 1: the out-of-process adapter over stdio

Status: M9a part 1, in the new crate `voco-adapter`. Spec section 3.7 (deployment form 2) asks for an adapter protocol "over stdio and the same messages over WebSocket": control messages as JSON lines, audio as length-prefixed binary, a handshake with protocol version and capabilities, and cancel as an explicit message, with a dropped connection read only as a backstop that ends the session. Section 3.8 says a cancel is followed by closing the transport. Section 8 row M9a's acceptance check: a sample STT and a sample TTS written in another language run as subprocesses; cancel stops audio within 100 ms; a killed child does not hang the turn. This part covers stdio, STT and TTS. WebSocket and an out-of-process Mid come in later parts.

The wire format is **provisional**, owner question 12 (spec section 9): it extends the M3b wire format of [api-m3b-wire.md](api-m3b-wire.md), which GP approved as the one provisional format for the bindings, the golden logs and this adapter until questions 12 and 17 are settled. voco-rs is unpublished, so each name below is cheap to rename.

## Wire format, version 1

The parent (voco) talks to the child (the backend) over the child's stdin and stdout; the child's stderr is passed through. Every message is one JSON object on one line ending in `\n`, with `"v":1` (`voco_wire::WIRE_VERSION`) as its first field. A message that holds an `"audio":{"id":N,"sample_rate":R,"samples":S}` object is followed directly by `S` samples as 32-bit IEEE floats, little-endian, `4 * S` bytes, with no separator. Audio ids count from 0 in each direction and each connection.

Parent to child:

| Message | When |
|---|---|
| `{"v":1,"type":"hello","role":"stt"}` (or `"tts"`) | first, once |
| `{"v":1,"type":"audio","audio":{"id":N,"sample_rate":R,"samples":S}}` + samples | STT: one per input frame |
| `{"v":1,"type":"text","turn_id":T,"seq":S,"delta":"..."}` | TTS: `TtsInput::Text` |
| `{"v":1,"type":"flush","turn_id":T,"seq":S}` | TTS: `TtsInput::Flush`; the child answers with a `done` event |
| `{"v":1,"type":"cancel","turn_id":T}` | `TtsInput::Cancel`, or the run's `CancelToken`; `turn_id` is the last one the parent sent and is left out if there was none (STT) |
| `{"v":1,"type":"end"}` | the input stream has ended; the child finishes its output and closes stdout |

After a `cancel` the parent closes the child's stdin.

Child to parent:

| Message | When |
|---|---|
| `{"v":1,"type":"hello","role":"stt","capabilities":{...}}` | first, once, in answer to the parent's hello. `capabilities` has the fields of `voco_core::Capabilities`; a missing flag is `false`, a missing `sample_rates` is empty |
| a `voco-wire` event line, `{"v":1,"stage":"stt","turn_id":N,"seq":N,"kind":{...}}`, + samples if it has audio | each output event; `stage` must match the role, and `kind` is one of the v1 variants of [api-m3b-wire.md](api-m3b-wire.md) |
| `{"v":1,"type":"error","message":"..."}` | the backend failed; the run ends with that error |

`end_of_turn_hint`'s `p` may be `null` (a non-finite value, as `voco-wire` writes it); it is read as NaN.

## Behaviour

- `AdapterStt::start` and `AdapterTts::start` launch the backend once, read its capabilities from the handshake and close it. Each `run` then launches a fresh child, does the handshake again and streams.
- The run's stream ends cleanly when the child closes stdout after the parent's `end`. The child is then given `exit_grace` to exit and is killed after it; the stream ends only once the child has been reaped.
- Cancel: the writer task checks the `CancelToken` every 5 ms, even while nobody polls the stream, and sends `cancel`; the stream itself returns `None` at its next poll, so no audio is yielded after the cancel. A `TtsInput::Cancel` ends the run the same way. The child then gets `exit_grace` to exit after its stdin is closed and is killed after that, in a background task, so the stream does not wait for it.
- Cancel during a blocked write: if the token fires while a write to the child has not finished (the child stopped reading and the pipe is full), the write is cut off and stdin closed with no `cancel` line, as a half-written frame would make it unreadable. The child is killed at once instead of after `exit_grace`; closing the transport is the spec's backstop for a cancel. A TTS run keeps reading its input while a write is in flight, so a `TtsInput::Cancel` that arrives while a write is still in flight cuts it off the same way, whether the child has stopped reading or is only slow: the stream ends at once and the child is killed without waiting for `exit_grace`. Other input read during the write is queued and sent in order once the write finishes; this read-ahead is unbounded, but TTS input is text ([enhancements.md](enhancements.md)). An STT run does not read ahead, as its input carries no cancel and audio would pile up.
- Buffering: the child's messages go through a bounded channel of 4 (`READ_AHEAD` in `run.rs`), which with the reader's one sender slot and the message in its hand holds at most six. When it is full the reader stops reading the child's stdout, the pipe fills, and a child that writes faster than the stream is polled blocks on its next write until the caller polls again; nothing is dropped, and every message then arrives in order. The writer's notes (flush sent, end sent, cancel) go to the stream on a separate unbounded channel that is read first, so a cancel ends the run at the next poll without waiting behind queued audio. The bound counts messages, not bytes ([enhancements.md](enhancements.md)). A caller that feeds the input and reads the stream from one task must keep polling the stream while it waits to send input: otherwise a child blocked on its full stdout stops reading stdin, the writer blocks on the full stdin pipe, and the run stays stuck until the cancel token fires or the stream is dropped.
- Errors are `voco_core::Error::Backend` with an `adapter: ` prefix: the child closed its output before the parent's `end` (a crash or a kill), malformed JSON, a line over 1 MiB, an unsupported or missing `v`, an unknown message type or event kind, an event for the other stage, an audio id out of order, a frame over 2^24 samples, an error message from the child, and a timeout. After an error the child is stopped (stdin closed, `exit_grace`, kill) and reaped before the stream returns the error.
- Timeout: `reply_timeout` applies while the parent waits on the child: for the hello, and, once the parent has sent `end` or a `flush` not yet answered by `done`, to each gap between the child's messages. A reply that arrives exactly at the timeout counts as a timeout (`now >= deadline`, in one private function that unit tests pin just under, exactly at and just over the deadline). While input is still flowing and no flush is open, a quiet child is not timed out: an STT that hears silence says nothing.
- Dropping the stream aborts both tasks and kills the child (`kill_on_drop`); no `cancel` is sent, as the spec reads a dropped connection only as the end of the session.

## Chosen in M9a part 1

| Item | Choice | Rejected alternative, and why |
|---|---|---|
| Crate | `voco-adapter`, the name spec section 7 gives | `voco-proc`: the spec already names the crate, and it covers WebSocket too |
| Types | `AdapterStt`, `AdapterTts` (each `start(launcher, options).await`), `AdapterOptions { reply_timeout, exit_grace }` (`#[non_exhaustive]`, `Default` 5 s and 1 s, setters), `Launch` (`launch() -> BoxFuture<Result<Channel, Error>>`), `Channel::new(reader, writer)`, `ChildCommand { program, args, envs }` (`new`, `arg`, `env`; implements `Launch`) | `ProcessStt` and `ProcessTts`: names the transport, so WebSocket would need a second pair; with `Launch`, a WebSocket connector is one more `Launch` implementation. A `std::process::Command` parameter: cannot be cloned for the run-per-child model, and hides nothing the three fields do not cover |
| Event lines | The child writes the `voco-wire` event lines unchanged | A separate envelope (`{"type":"event",...}`): two formats for one event, and the golden logs could not be replayed as child output |
| Audio framing | The JSON line that announces the frame gives its length (`samples`), and the bytes follow it, as Wyoming does with its header's payload length | A separate binary length prefix before each frame: the line already carries the count, and a reader would have to handle two kinds of framing |
| Sample encoding | `f32` little-endian, the `voco-core` frame type as is | `i16` PCM: halves the bytes but loses range and needs a conversion on both sides; revisit with WebSocket if bandwidth matters |
| Parent messages | `type`-tagged control lines (`hello`, `audio`, `text`, `flush`, `cancel`, `end`) | Writing parent inputs as `voco-wire` events: `voco-wire` encodes stage outputs only, and STT input has no turn id or seq |
| Decoder | In `voco-adapter`, on `serde_json` (already in the workspace) | A decoder in `voco-wire`: only the adapter reads the format today; it can move there when a second reader (a binding) needs it, without a format change |
| Child per run | Each `run` launches a fresh child; `start` launches one more to read the capabilities | One long-lived child per adapter with runs multiplexed on it: needs session ids in the format and restart logic, and a crash would end every run. Revisit when a backend's model load makes a start per run too slow; it would add a session id field and change `crates/voco-adapter/src/run.rs` |
| Unknown input | An unknown message type or event kind ends the run with an error | Skipping it: `voco-wire` bumps `v` for a change that breaks a reader, so an unknown kind in v1 is a broken child |
| Exit status | Not checked after a clean end | Failing a run whose child exits non-zero after it has closed its output: every event was already delivered |
| Errors | `Error::Backend("adapter: ...")` | A new `voco_core::Error` variant: changes the core crate's public enum for one crate; revisit if callers need to match on the kind of adapter failure |
| Samples | `samples/stt.py`, `samples/tts.py` and their shared `samples/voco_proto.py`, Python 3 standard library only. The tests find the interpreter as `python3`, then `python`, checking that it reports major version 3, and fail if neither does | Node or a shell script: not on every runner image in the same way; Python 3 is on the Ubuntu, macOS and Windows images (actions/runner-images) |

## Tests

`tests/protocol.rs` drives the adapter against an in-memory peer on a paused tokio clock: handshake and post-`end` timeouts at 1 ms under, exactly at, and 1 ms over `reply_timeout`; a quiet child with input still flowing; every STT event kind through `voco_wire::Encoder` and back; a 480 000-sample frame in each direction, bit for bit; the parent's TTS messages; cancel by token and by `TtsInput::Cancel` (no audio after it, `cancel` sent under 100 ms, also with the stream unpolled); malformed JSON, `v` 2, a missing `v`, an unknown kind, the wrong stage, a child error, an audio id out of order, output closed before `end`, a hello for the wrong role. `tests/process.rs` runs the Python samples and `tests/fixtures/faulty.py` as real children: the samples end to end, a 10 s frame, cancel by token and by input under 100 ms measured in real time, a child that kills itself mid-turn (STT and TTS), one that exits at start, one with `v` 2, one that writes malformed JSON, one that never answers, one that hangs after `end`, one that closes stdout and keeps stdin open, one that ignores the cancel, one that stops reading while a 16 MB frame is being written, one TTS child that stops reading while 1 MiB of text is being written and is then cancelled by input or by token (run ended under 100 ms, child reaped within 1 s with a 2 s `exit_grace`), one that reads slowly while 256 KiB of text is queued and must get it all, in order, and one TTS child that floods 1000 audio frames of 2400 samples, logging each frame it has written to `VOCO_TEST_TRACE`: while the stream is not polled it must stall after at most 64 frames (about 11 on Linux), then deliver all 1000 in order and bit for bit once polled; with the channel full, a cancel by token or by input reaches the child within 100 ms and the run ends within 100 ms of the next poll with no further event. The cancel tests check that the sample TTS itself received the `cancel` within 100 ms (it appends to the file named by `VOCO_SAMPLE_TRACE`) and exited by itself, and a test runs each sample directly to check that it exits with status 0 after `end` and after `cancel` with stdin still open. The tests check that each child was reaped: through `/proc` on Linux, `kill -0` on other Unix systems, and `tasklist` on Windows. Every protocol test runs under an overall timeout, so a lost cancel fails rather than hangs.

## Open points

- WebSocket transport (M9a part 2) and an out-of-process Mid.
- Owner question 12: whether this format becomes a documented, versioned public API in v1.
