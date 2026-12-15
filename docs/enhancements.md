# Possible enhancements

Limits we know about and improvements that no milestone covers yet. An item
becomes work only when [plan.md](plan.md) has a milestone for it. Each entry
gives the limit, when it would matter, the options with the recommended one
first, and where it came from. Remove an entry when a milestone takes it up.

## Turn handling

### Gain ducking instead of pausing

**Limit.** Speech over the agent pauses playback (M8); the spec also allows
ducking, lowering the volume while the overlap is classified.

**When it matters.** When pauses on coughs and backchannels sound choppy in
user tests.

**Options.** Add a gain to `PlaybackBuffer` and a duck action, and decide
whether audio played while ducked counts as heard (recommended only after
user tests); keep pausing (current).

**Source.** [api-m8.md](api-m8.md), "Duck"; spec section 3.6 step 1.

### A short word whose transcript arrives after the speech stops

**Limit.** A wordless sound shorter than `min_speech_ms` is noise as soon as
the VAD reports the stop, and playback resumes. If the STT then delivers a
short word for it ("stop"), `Conversation::overlap` ignores it, because the
pause is over.

**When it matters.** With an STT whose transcript lags the VAD stop by more
than a few tens of milliseconds.

**Options.** Wait a short grace time after the stop for words before calling
a short sound noise (recommended, once STT lag is measured in M6/M9); treat a
late transcript in `AgentSpeaking` as a new overlap; keep the current rule.

**Source.** [api-m8.md](api-m8.md), "Rules".

### Smart Turn backend for the end-of-turn model

**Limit.** M8a part 1 has the `TurnEndModel` trait and the hold logic but no
model backend, so the hybrid endpointer runs on silence and the text cue only.

**When it matters.** For the M8a acceptance check (false cut-offs and recall
against silence-only on a labelled clip set), and whenever the transcript has
no punctuation.

**Options.** A Smart Turn v3.2 backend through `ort`, pinned exactly, behind a
feature, once the owner accepts the pre-release `ort` (open question 8) and the
training-data licence question is closed or recorded (open question 11)
(recommended); a pure-Rust ONNX runtime such as `tract`, if it runs the model
(unchecked); Kyutai STT's semantic VAD as the signal instead (strategy 2,
1B model only).

**Source.** [api-m8a.md](api-m8a.md), "Not in this part"; spec sections 3.3,
6.2 and 6.7.

### End-of-turn hold defaults not yet measured

**Limit.** The hold defaults (200 ms, 600 ms, 3 s, safety 5 s) and the 0.5
thresholds come from Pipecat's documentation and Smart Turn's reference
script, not from our clips. The text cue knows English conjunctions only.

**When it matters.** For the M8a acceptance check, and for non-English
transcripts without punctuation.

**Options.** Tune them on the M8a labelled clip set together with the
endpointer's 320 ms minimum silence (recommended); add conjunction lists per
language when a non-English STT backend lands.

**Source.** [api-m8a.md](api-m8a.md), "Defaults" and "Text cue".

## Voice activity detection

### Silero backend and its licence

**Limit.** Only the pure-Rust `earshot` backend exists. Silero through `ort`
is left out because the Silero licence is unclear (MIT in the repository,
CC BY-NC badge in the README) and `ort` is a pre-release.

**When it matters.** For the M4 acceptance check ("Silero licence question
closed") and for better VAD quality.

**Options.** Close the licence question with the maintainers first; ship
Silero only after that (recommended). Putting it behind a feature flag was
rejected, because a flag does not settle the weights' licence.

**Source.** [api-m4.md](api-m4.md), "Scope of this PR"; spec section 6.2 and
open question 9.

### Endpointer defaults not yet measured

**Limit.** The silence endpointer's threshold (0.5), minimum speech (96 ms) and
minimum silence (320 ms) are starting points.

**When it matters.** When the M4 clip set exists (M4a).

**Options.** Tune them against the clip set (recommended).

**Source.** [api-m4.md](api-m4.md), "Config".

### The input callback may still allocate

**Limit.** The capture path takes no lock, but `Resampler::process_into` extends `Vec`s (the output and the filter's pending input). If a callback delivers more samples than the reserved capacity, the allocator runs inside the real-time callback, and some allocators take a lock.

**When it matters.** On devices whose callback size varies or exceeds `buffer_frames`, and under memory pressure.

**Options.** Preallocate the pending and output buffers for the largest callback the device can report, and refuse or split larger ones (recommended). Alternatively, resample outside the callback, on the reader's side.

**Source.** [PR #11](https://github.com/oakprow-labs/voco-rs/pull/11); `crates/voco-audio/src/engine.rs`, `resample.rs`.

### An underrun right after a flush may go uncounted

**Limit.** If a flush overlaps a render, `starving` can stay set, so the next short render is not counted as a new underrun episode. The played and dropped counts stay exact.

**When it matters.** Only for underrun statistics around a barge-in.

**Options.** Accept it (recommended). Alternatively, have `flush` reset the episode flag with a generation counter the consumer checks.

**Source.** [PR #11](https://github.com/oakprow-labs/voco-rs/pull/11); [api-m3.md](api-m3.md).

### 4B: an open VAD model trained on data we disclose

**Limit.** The `earshot` backend's weights don't say what data they were trained on. The research found no ready-made detector that passes the licence rule with permissive code, permissive weights, and training data that is both documented and permissively licensed. Silero, MarbleNet, pyannote and SpeechBrain each use, or may use, non-commercial, share-alike, research-only or paid data, or name none. FireRedVAD and earshot don't name theirs.

**When it matters.** When anyone needs to know what the detector learned from, for commercial use, audits or reproducibility. It is also the open question in M4's acceptance check.

**Options.**
1. Train our own small open model, made in the USA, on datasets we fully disclose and have licence-checked (recommended). The data would be LibriSpeech, MUSAN and AMI (CC BY 4.0) and LJSpeech (public domain). The model would be a MarbleNet-style network written in PyTorch (BSD-3) and trained from scratch, with NeMo's config (Apache-2.0) as the reference recipe and no NVIDIA checkpoints. Labels would come from our own forced alignment: the Montreal Forced Aligner is MIT, and its English model and dictionary are CC BY 4.0. Its acoustic model's own training corpora are not yet checked, and energy-based labels are the fallback. The model would run in `tract` or `ort`. The weights would be released under Apache-2.0, with a model card naming every dataset and a NOTICE for attribution. The owner would do the training.
2. Use FireRedVAD (Apache-2.0 code and weights), whose training data is undocumented.
3. Keep earshot.

Not a milestone yet: it waits on the owner's decision.

**Source.** Licence checks of 2026-12-15: https://huggingface.co/FireRedTeam/FireRedVAD, https://huggingface.co/nvidia/Frame_VAD_Multilingual_MarbleNet_v2.0, https://github.com/snakers4/silero-vad/wiki/FAQ, https://raw.githubusercontent.com/NVIDIA/NeMo/main/LICENSE, https://raw.githubusercontent.com/MontrealCorpusTools/Montreal-Forced-Aligner/main/LICENSE, https://mfa-models.readthedocs.io/en/latest/acoustic/English/English%20MFA%20acoustic%20model%20v3_0_0.html, https://github.com/sonos/tract.

## Test data

### Bundled real-data clips

**Limit.** The bundled manifest of `voco-testdata` (`Manifest::bundled()`)
lists no datasets and no clips. Only generated clips (tone bursts and hiss)
exist, so nothing checks a VAD or STT backend against real speech. The two
tests that require real clips, `lists_the_datasets_the_spec_names_for_use` and
`clips_carry_labelled_speech_for_the_vad_sets`, sit in
`tests/bundled_real_data.rs` and skip unless `VOCO_REAL_DATA` is set.

**When it matters.** For the M4 acceptance check on real speech and for every
later milestone that measures accuracy or latency on real audio (M6, M7, M9).

**Options.**

- Download tool: our own small HTTPS client on the hyper and rustls crates
  that M5 already uses, fetching pinned `resolve/<revision>/<path>` files
  (decided by GP, 2026-12-15: "Go with own client"). `hf-hub` 1.0.0 was
  rejected: it pulls in `colored` and `option-ext` (MPL-2.0) and
  `webpki-root-certs` (CDLA-Permissive-2.0), which the licence rule refuses,
  and it has no feature that drops them.
- Clip source, open for GP: parquet range reads plus a FLAC decoder from the
  Hugging Face shards (recommended if the Hub is to be the pinned source), or
  the OpenSLR archives, which must be downloaded whole (hundreds of MB to
  11 GB) to take a few clips.
- AMI, open for GP: its contract text and consent form, linked from
  https://groups.inf.ed.ac.uk/ami/corpus/ethicsandconsent.shtml, are unread;
  AMI stays out until they are read and show nothing beyond CC BY 4.0.

Taken up by M4b in [plan.md](plan.md); remove this entry when M4b lands.

**Source.** [api-m4a.md](api-m4a.md), "hf-hub is blocked" and "The bundled
manifest has no data yet"; M4a pull request.

## Latency benchmark: no hardware or speculation label, text Mids only

**Limit.** `run_benchmark` replays scripted turns through the fake backends
with scripted stage delays. Its report has no label for the hardware or for
speculation on or off, and it refuses speech-to-speech Mids.

**When it matters.** For the M9 acceptance check, which reports p50 and p90 on
named hardware, with and without speculation, over the same recorded
conversations.

**Options.**

- Add the labels to `LatencyReport` (or a wrapper) when the real backends and
  M8b's speculation land, and run the same `BenchTurn` list both ways
  (recommended).
- Keep the report bare and let the CLI print the labels.

**Source.** [api-m9.md](api-m9.md), "Open points"; M9 part 1 pull request.

## Latency tracer: the first speech end of a turn is kept

**Limit.** `TurnTrace` keeps the first time of each mark. If the user pauses,
the endpointer starts speculating, and the user resumes within the same turn
(spec section 3.5, Speculating back to UserSpeaking), the second speech end is
ignored, so the Endpointing and Total rows count the pause as latency.

**When it matters.** Once the engine records marks from a live conversation
with speculation (M8b and the later M9 parts). The replay benchmark cannot
produce a second speech end.

**Options.**

- Make `SpeechEnd` last-wins (and clear the marks that follow it) while the
  turn has not reached its endpoint decision (recommended).
- Have the turn manager start a new turn id on resume, so each speech end
  belongs to its own turn.

**Source.** [api-m9.md](api-m9.md), "Repeated mark"; M9 part 1 pull request.

## Full duplex

### Truncation is chunk level

**Limit.** After an interruption the history keeps the text of the TTS chunks
whose last sample has played; a chunk cut off part way is dropped whole, so
the agent may have said a few words more than the history shows.

**When it matters.** With long TTS chunks (a whole sentence per chunk) and
Mids that rely on the exact last words heard.

**Options.** Use word timestamps where a TTS engine reports them, splitting
each chunk's `covers_text_range` per word before it reaches
`HeardTextTracker` (recommended; open question 4 asks which engines do);
keep chunks short in the chunker; interpolate characters across a chunk
(rejected: a guess, and it can count a word the user never heard).

**Source.** [api-m7.md](api-m7.md), "Heard rule"; spec section 3.6 step 4.

### PlayedUpTo carries no turn id

**Limit.** `Conversation::played_up_to` ignores reports outside the agent's
turn, but a report from a flushed turn that arrives after the next agent turn
has started is taken as a position in the new turn.

**When it matters.** When the host reads `played_frames()` on one thread and
reports it on another with enough delay to straddle a user turn and the next
agent reply, typically only under heavy load.

**Options.** Add the turn id to the report (`played_up_to(TurnId,
PlayedUpTo)`) and drop reports for other turns (recommended, when M7 part 2
wires `Conversation` to the engine); clamp each report to the frames queued
in the turn (rejected for now: a report taken before the turn's audio arrives
would be lost).

**Source.** M7 part 1 review; [api-m7.md](api-m7.md), "Positions".

## Speculative generation

### Speculative TTS is not built

**Limit.** `speculative_tts` (spec section 3.4 item 3) is not implemented: a
promoted speculation starts TTS only at the end of the turn.

**When it matters.** When TTS first audio dominates the latency after a hit.

**Options.** Add `speculative_tts` to `SpeculationConfig` (off by default)
with a private audio buffer released on promotion and dropped on discard, and
count its wasted audio (recommended, once a real TTS backend exists); leave
speculation text-only.

**Source.** [api-m8b.md](api-m8b.md), "Not in M8b"; M8b pull request.

### The Mid crates do not answer speculative partials

**Limit.** `voco-mid-anthropic` makes no request for a `Partial` and does not
declare `can_speculate`, so with it speculation does not run.
`voco-mid-openai-compat` answers `UserText{speculative: true}` when its config
sets `can_speculate(true)` (off by default). Neither crate sends history or
tools, so the prefix-cache-friendly order of section 3.4 item 7 has nothing to
order yet.

**When it matters.** For speculation with Anthropic models, and for the M9 run
with speculation on them.

**Options.** Make `voco-mid-anthropic` answer `UserText{speculative: true}`
behind the same opt-in `can_speculate` setter as `voco-mid-openai-compat`, and
when either crate takes history and tools, build each request as tools,
system, history, then the user text, with the cache breakpoint before the user
text (recommended); keep speculation to in-process Mids and the
OpenAI-compatible crate.

**Source.** [api-m8b.md](api-m8b.md), "Prefix-cache-friendly prompt" and
"Mid crates"; M8b pull request; the OpenAI-compatible follow-up pull request.

### The Anthropic Mid emits buffered output after a cancel

**Limit.** `voco-mid-anthropic` parses every SSE event in a network frame
before it emits the first, and checks for a cancel only while it waits on the
network. After its `CancelToken` fires, or a `Cancel` arrives on its input, the
run still emits the deltas, and possibly the `Done`, already read from that
frame. `voco-mid-openai-compat` had the same limit and fixed it in PR #40.

**When it matters.** When a provider or proxy packs several events into one
frame and the caller cancels between them, for example a barge-in or a
speculation discard: up to a frame of text from a cancelled run reaches the
caller, which then has to drop it itself.

**Options.** Check the token, and a `Cancel` waiting on the input, at the top
of the run's `next()` before emitting buffered output, as the
OpenAI-compatible crate now does (recommended, with the same one-frame tests);
share one run loop between the two Mid crates, which would need a crate or
module both depend on; leave it to callers to ignore output after they cancel.

**Source.** PR #40 review; `crates/voco-mid-anthropic/src/run.rs`, `next()`.

### The speculator is not wired into the conversation

**Limit.** `Speculator` sits beside `TurnManager`; the caller turns its
actions into turn signals (a discard is signalled as `SpeechStarted`) and runs
one Mid request per speculation. `Conversation` does not hold one, and the
benchmark has no speculation option.

**When it matters.** When the engine drives a live conversation, and for M9's
with-and-without-speculation report.

**Options.** Give `Conversation` an optional `Speculator` and route STT events
and Mid output through it, and give `run_benchmark` a `SpeculationConfig`
that records `SpeculationStart` (recommended, after M8 lands); keep the
wiring in the engine only.

**Source.** [api-m8b.md](api-m8b.md); M8b pull request.

### Matching ignores sentence punctuation, including a question mark

**Limit.** Matching drops case and the sentence punctuation and quotes at the
edges of each word, so a speculation on "you are leaving" is promoted for the
final "You are leaving?", though the question may want another answer.
Symbols inside a word or before it (`3.5`, `1,000`, `-5`, `C++`, `$5`) are
kept and do count.

**When it matters.** For STTs whose partials carry no punctuation but whose
finals do, on short turns whose meaning rests on intonation.

**Options.** Keep it, and measure how often promoted answers are wrong
(recommended until there is data); treat a final ending in "?" as a mismatch
unless the speculated text ends in "?"; send the final's punctuation to the
Mid with the promotion.

**Source.** [api-m8b.md](api-m8b.md), "Match"; M8b pull request.

## Agent integrations

### MCP events are polled

**Limit.** `stream_events` returns what is recorded and does not wait, so a
client polls it until the state is `idle`.

**When it matters.** With a real model and long turns, where polling wastes
requests or adds up to one poll interval of delay.

**Options.** An optional `wait_ms` argument that holds the call until a new
event or the timeout (recommended: additive, works with every client); MCP
progress notifications on the `send_text` call; a resource per session with
subscriptions. The last two depend on client support.

**Source.** M5a part 1, [api-m5a.md](api-m5a.md), "Streaming".

### Cancelled MCP sessions are kept

**Limit.** A cancelled session stays in the server with its events so a
client can still read them; nothing removes it until the server exits.

**When it matters.** A long-running server that starts and cancels many
sessions.

**Options.** Drop a cancelled session once its events are read to the end, or
after a timeout (recommended); a cap on retained sessions, oldest first.

**Source.** M5a part 1, [api-m5a.md](api-m5a.md), "Limit".

### TTS errors are not recorded in MCP sessions

**Limit.** An `Err` from the TTS stream ends the turn without an event: the
M3b wire format has no TTS error variant.

**When it matters.** With a real TTS backend that can fail.

**Options.** Add `tts` `error{message}` to the wire format in its next version
(recommended); record it as a Mid error (rejected: wrong stage).

**Source.** M5a part 1.

### AG-UI carries no audio, transcript or heard-text events

**Limit.** `voco-agui` maps text, tool calls and the run lifecycle only. Audio
frames, Stt transcripts and the heard text after an interruption are not
mapped; an interrupted turn's message keeps the full generated text, not what
was played.

**When it matters.** A UI that shows the user's transcript, a speaking
indicator, or the reply cut at the point the user interrupted (M7, M8).

**Options.** Namespaced `CUSTOM` events (`voco.transcript`, `voco.playback`)
beside the standard ones, and a `MESSAGES_SNAPSHOT` restating the assistant
message as heard after a cancel (recommended: both are additive); user
messages as `TEXT_MESSAGE_START` with `role` `user` from Stt finals.

**Source.** M5a part 2, [api-m5a.md](api-m5a.md), "Not mapped".

### AG-UI mapper remembers every closed turn

**Limit.** `AguiMapper` keeps the id of every closed turn so late events of a
turn are dropped; the set grows by one id per turn.

**When it matters.** A session with very many turns (8 bytes per turn).

**Options.** Keep only the highest closed id, if turn ids become strictly
increasing per session (recommended once the engine guarantees it); cap the
set, oldest first.

**Source.** M5a part 2.

### AG-UI is not yet served

**Limit.** `voco-agui` is a library mapping; neither `voco-mcp` nor any other
crate serves AG-UI events to a client yet.

**When it matters.** For a UI to consume a voco session over AG-UI.

**Options.** An HTTP endpoint with server-sent events, AG-UI's common
transport (recommended, with the framework adapters); an `agui` format option
on the MCP `stream_events` tool.

**Source.** M5a part 2.

### Out-of-process adapter: a fresh child per run

**Limit.** `AdapterStt` and `AdapterTts` launch a new child for every `run`,
plus one at `start` to read the capabilities. A backend that loads a model at
start pays that load on every run.

**When it matters.** For real STT and TTS backends behind the adapter whose
model load takes longer than a turn can wait, especially a TTS run per turn.

**Options.**

- Keep one child per adapter and run turns on it, with a session id in the
  wire format and a restart when the child dies (recommended, with M9a's
  WebSocket part, which needs sessions too).
- Keep a pool of warm children that have done the handshake, started ahead of
  each run.

**Source.** [api-m9a.md](api-m9a.md), "Child per run"; M9a part 1.

### Out-of-process adapter: events from the child are buffered without limit

**Limit.** The adapter's reader task parses each message from the child into
an unbounded channel. A child that writes events faster than the caller polls
the run's stream grows memory without a bound, up to 2^24 samples (64 MiB) per
audio frame, and the child never feels backpressure.

**When it matters.** For a backend that produces audio much faster than real
time while the pipeline is slow to consume it, or a caller that stops polling
without cancelling or dropping the stream.

**Options.**

- A bounded channel for the child's messages only, kept apart from the
  writer's notes so that a cancel still goes out while the stream is not
  polled (recommended).
- A cap on buffered samples that ends the run with an error when it is passed.

**Source.** [api-m9a.md](api-m9a.md), "Behaviour"; M9a part 1 review.

### Out-of-process adapter: a `TtsInput::Cancel` waits behind a blocked write

**Limit.** The writer reads the next input only after the previous write has
finished. If the child stops reading stdin and the pipe is full, a
`TtsInput::Cancel` that follows in the input stream is not seen until the
write ends, so neither the cancel line nor the end of the run happens. A
`CancelToken` is not affected: it cuts the write off at once.

**When it matters.** For a TTS child that stops reading while the parent has
more text queued than the pipe holds (64 KiB on Linux), and a caller that
cancels through the input rather than the token.

**Options.**

- Read the input while a write is in flight and treat a `TtsInput::Cancel`
  like the token (recommended).
- Document that callers should cancel through the token.

**Source.** [api-m9a.md](api-m9a.md), "Behaviour"; M9a part 1 review.

### No test pins a reply exactly at the adapter's timeout

**Limit.** `voco-adapter` treats a reply that arrives exactly at
`reply_timeout` as a timeout (`Instant::now() >= deadline` in `run.rs`), but
no test tells `>=` from `>`: under tokio's paused clock the timeout timer wins
the tie at the deadline either way.

**When it matters.** Only if the check is later changed: the rule would then
hold by scheduling order rather than by the code.

**Options.** A unit test that calls the deadline check directly with an
injected clock (recommended: small, pins the rule); accept the gap, since the
timer already enforces it.

**Source.** M9a part 1 (PR #37).
