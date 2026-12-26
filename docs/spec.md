# voco-rs specification (draft)

Status: draft for owner review. Date: 2026-12-15.
Sources: every fact below comes from the research notes of the same date (crates.io API, GitHub API, Hugging Face model cards, vendor docs, one peer-reviewed paper). Anything marked **[ours]** is a proposal of this spec, not a sourced fact. Anything marked **[unverified]** is listed again in section 10.

## 1. Goals and non-goals

### Goals

1. A Rust library that turns a microphone-to-speaker (or network) audio stream into a spoken conversation with an LLM: STT, LLM and TTS in a streaming cascade.
2. Pluggable ends: the owner's README asks to "connect STT, LLM, and TTS models of your choice in what could hopefully be any combination", and the owner's PR comment asks that users can bring their own STT and TTS with the middle (an LLM, or any model including speech-to-speech) swappable, in-process or out-of-process. Each role is a streaming trait with declared capabilities (section 3.7); backends are separate crates or separate processes.
3. Natural full duplex: models start working while the user is still talking (partial transcripts into the middle early, turn-end prediction, section 3.4) and keep listening while the agent speaks (backchannels, barge-in, interruption handling, section 3.6); TTS takes streaming text. The history is limited to what the user actually heard.
4. Low perceived latency: a target budget (section 4), measured by a built-in benchmark rather than assumed.
5. Free for commercial use: every default dependency and every default model has a licence that permits commercial use, ranked as the brief says: most capable first, then cost, then open source, then permissive licence.
6. Runs fully local with no paid service; hosted backends are optional adapters.

### Non-goals (first releases)

- Training or fine-tuning models.
- A speech-to-speech model as the default core. The contract allows one as a middle component (section 3.7), but no backend ships in the first milestones, and none of the candidates read so far has a confirmed commercial licence (section 6.6).
- Agent-generated backchannels ("mm-hm" spoken by the agent while the user talks): deferred, no permissive generator found (section 3.6).
- Telephony, SIP, or a full WebRTC stack. A WebSocket transport is a later milestone.
- A conversation framework (tools, RAG, agents). The LLM trait streams text in and out; function calling is out of scope until the owner asks.
- Shipping model weights in the repository.

## 2. Reference designs (rationale only)

We read the public documentation of these projects and restate the lessons in our own words. No code or prose is copied.

- **Pipecat** (BSD-2-Clause): frames flow through a chain of processors (STT, context, LLM, TTS), mostly downstream with some upstream frames, all running concurrently so playback can start while later text is still being generated; its docs say typical voice interactions complete in 500-800 ms.
- **LiveKit Agents** (Apache-2.0): offers several turn-detection modes (a turn-detector model, realtime-model server side, VAD only, STT endpointing, manual) with configurable minimum and maximum endpointing delay; interruptions are filtered by minimum duration and minimum words; a false interruption (no words transcribed) resumes speech after a timeout; adaptive interruption tells backchannels ("mm-hmm") from real interruptions. Its turn-detector model licence allows use only with LiveKit Agents, so voco-rs cannot use it.
- **Kyutai Unmute** (MIT): a cascade like ours over WebSocket; the STT model itself signals end of turn (semantic VAD); any OpenAI-compatible LLM.
- **Kyutai Moshi** (code MIT/Apache-2.0, weights CC-BY-4.0): models the user's and its own audio as two simultaneous streams; theoretical latency 160 ms, about 200 ms in practice on an L4 GPU. Lowest latency, but tied to one model.
- **OpenAI Realtime-style APIs**: `server_vad` (silence threshold, prefix padding, silence duration) versus `semantic_vad` (a classifier on the words, with an eagerness setting), plus flags that decide whether speech start interrupts and whether the end of speech triggers a response.

Added from the second round of research (restated; abstracts only for the 2026 arXiv items, so figures are the authors' claims):

- **Wyoming** (MIT, Home Assistant): a peer protocol with a JSON header line plus an optional binary payload, with chunked transcript output and streamed text input for TTS. Shows that incremental text in and out is normal at the protocol level.
- **MCP stdio transport**: newline-delimited JSON-RPC to a child process; a dropped connection is not a cancel, a cancel is an explicit message.
- **LiveKit preemptive generation** and its interruption layer (false-interruption resume, minimum words and duration); **Pipecat** turn start and stop strategies (a minimum word count that applies only while the bot speaks, fixed silence 0.6 s, Smart Turn, safety timeout 5 s).
- **Voice-Light** (arXiv 2609.20995, a case study of 36 turns): speculative text and audio stay private until final ASR checks promote them; playback control is reversible; a hybrid of timing and a learned checkpoint.
- **Moshi and NemotronLabs VoiceChat**: duplex models that also stream text on the side (section 3.7). VoiceChat's licence is unresolved (section 6.6).

### Why not build on an existing framework

Sources: research notes of 2026-12-15 (prior art), GitHub and crates.io pages read the same day.

- **Pipecat** (BSD-2-Clause, 17.8k stars) and **LiveKit Agents** (Apache-2.0, 15.6k stars) are Python and run on a server. Their Swift, Kotlin and JavaScript SDKs are transport clients that talk to that server, not on-device pipelines.
- **TEN Framework**: its LICENSE forbids hosting on end-user devices and competing with Agora (read at https://raw.githubusercontent.com/TEN-framework/ten-framework/main/LICENSE), so it fails the licence rule (section 6.6) and the on-device goal.
- Others read: Vocode (last push 2024-11), Ultravox (a model, not a pipeline), Bolna (phone agents), OpenBot (CopilotKit, MIT: an app, and CopilotKit's voice support is a transcribe endpoint only; the AG-UI protocol it uses is MIT and is an agent-to-UI event protocol, see the agent integration milestone).
- **Rust**: only small early crates (skadoosh, rustvani, voicepipe; licences unverified). Useful building blocks, not pipelines: sherpa-onnx (Apache-2.0), sherpa-rs (MIT), whisper-rs (Unlicense), the LiveKit Rust SDKs (Apache-2.0).
- **The open slot** **[ours]**: a permissive, embeddable core that runs in-process (C ABI, Python, Node, WASM, Swift/Kotlin) with full duplex, AEC, turn detection and cancellation. The pipeline comes first; front ends matter less (owner, 2026-12-15). voco-rs does not wrap a framework. The design-reference-only rule above stands: we read their designs, we copy no code or prose.

Lessons we adopt:

1. One event bus with an explicit upstream interrupt signal that flushes TTS and cancels the LLM stream.
2. Track how much audio was actually played, so the LLM context contains only what the user heard.
3. Keep "speech started" (cheap, fast VAD) separate from "turn ended" (endpointing, semantic or silence based).
4. Recover from false interruptions instead of treating every noise as a barge-in.
5. Speculate on stable partials but keep the output private until the final transcript confirms it.
6. Cancel with an explicit message carrying a turn id; never infer it from a closed connection.
7. One contract serves a text LLM and a speech-to-speech model, via declared capabilities.

## 3. Architecture

### 3.1 Component and channel diagram

```mermaid
flowchart LR
  subgraph Device["Audio device (cpal)"]
    MIC[mic callback]
    SPK[speaker callback]
  end

  MIC -->|ringbuf SPSC, device rate| RS_IN[resample to 16 kHz mono]
  RS_IN --> AEC[AEC stage, optional]
  PB[playback buffer + played-frame counter] -->|far-end reference tap| AEC
  AEC --> VAD[VAD: speech start / stop]
  AEC --> STT[streaming STT, always on]
  AEC -. audio, if Mid takes audio .-> MID
  AEC --> EOT[end-of-turn model, optional]
  VAD -->|SpeechStarted, SpeechStopped| TURN[turn manager]
  EOT -->|EndOfTurnHint| TURN
  STT -->|Partial, Final, Revision| TURN
  TURN -->|MidInput: partial or final text, turn events| MID[Mid: LLM or speech-to-speech]
  MID -->|text deltas, optional audio| SEG[chunker]
  SEG -->|text chunks or raw deltas| TTS[streaming TTS]
  TTS -->|PCM frames + covered text range| PB
  MID -. audio out, if emits_audio .-> PB
  PB --> RS_OUT[resample to device rate]
  RS_OUT -->|ringbuf SPSC| SPK

  TURN -. Cancel turn_id .-> MID
  TURN -. Cancel turn_id .-> TTS
  TURN -. Pause, Resume, Flush .-> PB
  PB -. PlayedUpTo and heard_text .-> TURN
```

Solid arrows are data channels (bounded, single producer, single consumer where possible). Dotted arrows are control events on the bus. The audio callbacks never allocate, lock or block; they only touch the ring buffers. When the middle component is speech-to-speech, the dotted audio paths are used and the chunker and TTS stages are skipped or run only as taps (section 3.7). **[ours]** for the wiring.

### 3.2 Audio in and out

- Device I/O with `cpal`, resampling with `rubato`, lock-free hand-off with `ringbuf` (all permissive).
- Internal format: 16 kHz mono f32 for the input side (the rate the VAD and most STT models use); TTS output at the model's native rate, resampled to the device rate at the very end.
- The playback buffer counts frames handed to the speaker. This counter is the far-end reference for AEC and the source of `PlayedUpTo`, which is how the LLM context is truncated after an interruption.
- Backpressure **[ours]**: capture-edge audio frames are dropped, never blocked; text and event channels are bounded and report lag as a metric.

### 3.3 AEC, VAD and end-of-turn detection

- **AEC** is an optional stage that takes the playback signal as its far-end reference (the exact audio sent to the speaker). With speakers it is required for barge-in and for listening while speaking (otherwise the assistant hears itself); with headphones it can be switched off. Preferred: WebRTC AEC3 through `webrtc-audio-processing` (BSD-3, needs a C++ build); fallback: `sonora-aec3` (pure Rust, BSD-3, young). AEC quality comparison is **[unverified]**.
- **VAD** produces `SpeechStarted` and `SpeechStopped` from 30+ ms chunks. Preferred: Silero VAD through `voice_activity_detector` or `ort` (licence caveat in section 6.2); fallback `earshot` (pure Rust). VAD answers "is someone making speech sound now"; it does not answer "has the user finished their turn".
- **End-of-turn** is a separate decision from VAD stop. The turn manager supports pluggable endpointing strategies:
  1. silence endpointing: VAD stop plus a configurable hold time (Pipecat's default is a fixed 0.6 s silence);
  2. STT-signalled: a streaming STT with semantic VAD (Kyutai STT 1B only) declares the turn over;
  3. text heuristic: silence hold shortened when the transcript ends in terminal punctuation and lengthened when it ends mid-clause **[ours]**;
  4. audio end-of-turn model: **Pipecat Smart Turn v3.2** (BSD-2-Clause code; Hugging Face card tag bsd-2-clause). It reads the last up to 8 s of 16 kHz mono audio and outputs a completion probability; about 8M parameters, 8 MB int8 or 32 MB fp32 ONNX; its card claims as little as 10 ms on some CPUs and under 100 ms on most cloud instances, 23 languages (vendor claims, not measured by us). **Flag**: the card does not state the licence of its training data and does not give a separate weights licence, so commercial use is probable but not confirmed (open question 11).
- **Hybrid default** **[ours]**: strategy 1 is the floor and the portable default. When the end-of-turn model is enabled, its probability shortens the hold when high and extends it when low, bounded by a safety timeout (Pipecat uses 5 s). Reason: in the Voice-Light case study a learned completion checkpoint cut off users falsely only 2.70% of the time but caught only 12.53% of true turn ends, against 95.60% for a plain silence policy, so the authors kept a hybrid (authors' figures, instrumented case study, not a controlled evaluation).
- Excluded or unusable: LiveKit's turn detector (use tied to LiveKit Agents); VAP-Realtime weights (academic use only); Krisp's model in Pipecat (proprietary SDK). VAP (Ekstedt and Skantze, Interspeech 2022) is a useful design reference for predicting turn shifts, but its pretrained weights have no stated licence.

### 3.4 Streaming STT to Mid to streaming TTS, and speculative generation

Data flow:

- STT emits partial and final transcripts continuously, including while the agent speaks. The turn manager decides what reaches the middle component and when (below).
- The middle component streams text deltas (and audio, if it can). A chunker cuts the text stream at sentence or clause boundaries, with the first chunk allowed to be short because first-audio latency dominates **[ours]**. TTS engines that accept incremental text get the raw delta stream instead (section 6.5).

**Speculative generation policy [ours]**, replacing the earlier "not in scope" note. Principle taken from the research: speculate on a partial transcript, gate on the final transcript or endpoint, discard on mismatch, and keep speculative output invisible until promoted. LiveKit documents such a mode ("preemptive generation": start the LLM once a final transcript arrives, cancel if the transcript changes, skip for long turns, retry cap, optional preemptive TTS off by default). The 2023-2026 papers read (abstracts only; authors' figures) report latency gains with wasted compute: endpoint anticipation, 505 ms mean reduction for 28.4% more speculative computation (arXiv 2606.13450); partial-ASR tool prefetch, median time to first audio 5.79 s to 4.60 s (arXiv 2610.07641); a periodic "thinker" on the partial transcript, mean 6.90 s to 4.39 s (arXiv 2610.26233). The incremental-units idea (output that may be revised or revoked by later input) comes from Schlangen and Skantze 2011 (Dialogue & Discourse 2(1)); we cite it for the idea only, details **[unverified]** here.

1. **Stable partials.** STT reports `Partial{text, stable_prefix_len}`. A partial is eligible when at least N words are stable and either VAD silence passes a short threshold or the end-of-turn probability passes a low threshold. N and the thresholds are **[ours]** and need measurement (open question 9).
2. **One speculation in flight per turn.** It receives the stable text as `UserText{kind: Partial}` with a `speculative` flag and a `turn_id` and `spec_id`.
3. **Private output.** Text deltas go to a private buffer. Nothing reaches TTS or the speaker. `speculative_tts` (off by default, as in LiveKit) may let TTS synthesise into a private audio buffer, not to the speaker, at the price of wasted compute on every cancel.
4. **Promote on match.** At confirmed end of turn, if the final transcript equals the speculated text, or lies within a configured normalised edit distance, the buffer is promoted: buffered deltas go to TTS at once and the live stream continues. Tool calls from a speculation run only if the tool is declared idempotent and read-only.
5. **Cancel and restart on mismatch.** Otherwise `Cancel{spec_id}` is sent, the buffer is dropped, and a normal request starts on the final text. If the user keeps speaking, the speculation is cancelled and the turn manager waits for a new stable partial.
6. **Caps.** Skip speculation when the turn is longer than `max_speech_duration` (reference only: LiveKit default 10 s); at most `max_retries` speculations per turn (reference: 3); a global switch and a per-Mid `can_speculate` capability. Numbers are **[ours]** until measured.
7. **Prefix-cache-friendly prompt layout.** The prompt is ordered stable first, volatile last: tools, system prompt, then history, then the changing partial transcript. A request fired during user speech then warms the cache for the final request. Facts behind this (sources in section 6.4 notes): Anthropic caches the prefix up to a breakpoint, requires an identical prefix, does not share an entry between concurrent requests (it becomes available after the first response starts), and has a minimum cacheable length of 512 tokens for the current models; vLLM automatic prefix caching reuses KV for the longest identical run of leading blocks and saves prefill only; llama.cpp server has `cache_prompt` (default on) and `--cache-reuse`. Only the first speculation of a turn is guaranteed to write the cache. A trivial "prewarm" request when speech starts is possible but costs tokens; it is an option, off by default **[ours]**.
8. **Per-turn metrics** (section 3.8) count speculation hits, discards, retries, wasted tokens and milliseconds saved, from the first release of the feature.

Cancel billing on hosted streams is **[unverified]** (the Anthropic streaming page read has no text on cancel or abort), so wasted-token counts come from our own counters.

### 3.5 Turn state machine

Owned by the turn manager only **[ours]**. States: `Listening` (idle, agent silent), `UserSpeaking`, `Speculating` (user may still be talking or has paused; a speculation is in flight), `AgentSpeaking`, `AgentPaused` (playback ducked or paused because speech was heard over the agent; reversible).

```mermaid
stateDiagram-v2
  [*] --> Listening
  Listening --> UserSpeaking: SpeechStarted
  UserSpeaking --> Speculating: stable partial eligible
  Speculating --> UserSpeaking: user continues, speculation cancelled
  UserSpeaking --> AgentSpeaking: end of turn, no speculation
  Speculating --> AgentSpeaking: end of turn, final matches, promote
  Speculating --> AgentSpeaking: end of turn, mismatch, restart on final
  AgentSpeaking --> AgentPaused: speech heard over agent
  AgentPaused --> AgentSpeaking: noise or backchannel, resume
  AgentPaused --> UserSpeaking: interruption confirmed, cancel
  AgentSpeaking --> Listening: agent finished
```

`UserSpeaking` is also entered from `AgentSpeaking` and `AgentPaused` on a confirmed interruption. The earlier draft's `Idle`, `Thinking` and `AssistantSpeaking` map to `Listening`, `Speculating` (or the wait after end of turn) and `AgentSpeaking`.

### 3.6 Listening while speaking, barge-in and false-interruption recovery

A muted microphone during playback is not acceptable. STT, AEC and VAD keep running during playback (full-duplex models such as Moshi show the expected behaviour: overlap is handled continuously, and benchmarks such as Full-Duplex-Bench now test it; benchmark details **[unverified]**, found by search only).

1. While `AgentSpeaking`, `SpeechStarted` (after AEC) moves the manager to `AgentPaused`. Playback is ducked or paused, a reversible action. The Mid and TTS keep generating into a bounded buffer for a short window **[ours]**.
2. Classification, after a minimum duration or minimum number of transcribed words (the two knobs LiveKit and Pipecat both document; Pipecat applies a minimum word count only while the bot speaks):
   - **noise or echo residue**: no words: resume;
   - **backchannel**: short, in a configurable list (for example "yeah", "mm-hm"), under the word threshold: resume, log it as a user acknowledgement;
   - **interruption**: above thresholds: stop, cancel and truncate.
   The first classifier is rules based **[ours]**. LiveKit's adaptive mode (audio analysis to separate intentional interruptions) and Pipecat's Krisp strategy exist, but neither is usable here (licence not stated; proprietary SDK). A learned classifier is possible later from our own data (open question 6).
3. **Interruption**: playback flushed with a short fade, `Cancel{turn_id}` to Mid and TTS, queued chunks discarded, `Interrupted{heard_text}` sent to Mid, and the manager moves to `UserSpeaking`.
4. **Context rewritten to the heard text.** The conversation history keeps only the assistant text that corresponds to audio played up to `PlayedUpTo`, marked as interrupted. OpenAI's Realtime API does the same with `conversation.item.truncate` at an audio end time. Exactness depends on TTS reporting which text each audio chunk covers; chunk level is the floor, word level needs timestamps, and whether each engine provides them is **[unverified]** (open question 4).
5. **Resume**: after a backchannel or noise, playback resumes from the paused position. If an interruption was confirmed but STT returns no words within a timeout, the manager resumes from the unplayed text (LiveKit documents resume after a timeout, 2.0 s in its example). This needs the chunker to keep unplayed text until confirmed **[ours]**.

**Backchannels, two directions.** User backchannels (the user says "mm-hm" while the agent talks) are handled by step 2. **Agent-generated backchannels** (the agent says "mm-hm" while the user talks) are **deferred**: no permissively licensed trained generator was found. VAP-Realtime (MIT code) has academic-only weights; RESPOND (arXiv 2603.21682) is a preprint whose code release is not confirmed. Not in v1.

Cancellation is first-class: every stage owns a cancellation handle, and a test asserts that after a cancel no audio of the cancelled generation is produced.

### 3.7 Plug-in boundaries: bring your own STT, TTS and middle

The owner asked for pluggable ends with the middle swappable (text LLM or any model, including speech-to-speech), usable in-process or out-of-process. Three roles share one streaming contract **[ours]**: `Stt`, `Mid`, `Tts`. Shape only; exact signatures are milestone M1 work.

```text
Stt: audio frames in    -> stream of SttEvent out
Mid: stream of MidInput -> stream of MidOutput        (LLM, speech-to-speech, rules, RAG router)
Tts: stream of TtsInput -> stream of TtsOutput
```

Events are `#[non_exhaustive]`, and each carries a `turn_id` and a monotonic `seq`:

- `SttEvent`: `Partial{text, stable_prefix_len}`, `Final{text, start_ms, end_ms}`, `Revision{replaces_from}`, `SpeechStarted`, `SpeechStopped`, optional `EndOfTurnHint{p}`.
- `MidInput`: `UserText{kind: Partial or Final, text, speculative}`, `UserAudio{frame}` (only if `takes_audio`), `Interrupted{heard_text}`, `ToolResult`, `Cancel{turn_id or spec_id}`.
- `MidOutput`: `TextDelta{text}`, `AudioFrame` (if `emits_audio`), `ToolCall`, `Done{usage}`, `Error`.
- `TtsInput`: `Text{delta}`, `Flush`, `Cancel{turn_id}`. `TtsOutput`: `Audio{frame, covers_text_range}`, `Done`.

`Capabilities`, declared at registration: `takes_text`, `takes_audio`, `emits_text`, `emits_audio`, `can_speculate`, `native_turn_taking`, `sample_rates`, `needs_gpu` (informational). The pipeline wires itself from it:

- text in, text out (a text LLM or any text component): STT before it and TTS after it are inserted;
- audio in, audio out (speech-to-speech): STT and TTS are skipped or run as side taps for transcript and context; with `native_turn_taking` the model owns turn-taking and the pipeline keeps AEC, playback tracking, cancellation and metrics. Some such models also stream a text side channel (Moshi predicts aligned text tokens; NemotronLabs VoiceChat adds an incremental transcription branch), which the contract allows through `emits_text`.

Three deployment forms for the same traits, in priority order:

1. **In-process Rust crates**, feature-gated adapters: default and fastest; nothing extra in the core.
2. **Out-of-process adapter protocol** **[ours], provisional, owner question 12**: a subprocess over stdio and the same messages over WebSocket. Control messages are JSON lines, audio is length-prefixed binary (the framing lessons come from Wyoming, MIT, which pairs a JSON header with a binary payload, and from MCP, whose stdio transport uses newline-delimited JSON-RPC). A handshake carries protocol version and capabilities. **Cancel is an explicit message**; a dropped connection is not read as a cancel (MCP's HTTP transport states the same for its streams) but is a backstop that ends the session. gRPC (tonic 0.14.10, MIT) is deferred until someone needs it. This wire format would be a public, versioned API; it stays provisional until the owner decides.
3. **Compatibility crates**, each only mapping to the traits: OpenAI-compatible chat completions streaming (SSE, `data: [DONE]` terminator; llama.cpp server, vLLM, mistral.rs, hosted); Anthropic Messages SSE through our own thin client; an OpenAI-Realtime-style WebSocket client for speech-to-speech middles (client events to append and commit audio, create and cancel a response, truncate an item; server events for speech start and stop and text and audio deltas).

WASM plug-ins (wasmtime, extism) are possible later; audio hot paths and GPU models fit them poorly **[unverified]**. `abi_stable` is stale (last release 2023-10-12) and not recommended.

### 3.8 Events, cancellation semantics and metrics

- Every request to Mid and TTS carries `turn_id` (and `spec_id` for speculations). Events carry a `seq` that is monotonic per turn.
- **Cancel** is delivered to Mid and TTS as a message and is followed by closing the transport as a backstop. Late events with a cancelled `turn_id` or `spec_id` are ignored by the pipeline, so a race cannot produce audio. After a cancel, TTS drops its queue and playback flushes.
- **Per-turn metrics** (timestamps and counters): speech end, endpoint decision, speculation start, first Mid token, first TTS audio, first sample at the speaker; speculation hits, discards, retries, wasted tokens, saved milliseconds; interruption counts by class; cancel-to-silence time; channel lag. Targets are in section 4 and are **[ours]**.
- Barge-in budget and cancel timings are measured with the tracer, not assumed.

## 4. Latency targets

Sourced figures:

- Human turn-taking, 10 languages: mean response offset about +208 ms, median +100 ms, mode 0 ms; language means within about 250 ms of that (Danish +469 ms, Japanese +7 ms). Stivers et al. 2009, PNAS 106(26), https://pmc.ncbi.nlm.nih.gov/articles/PMC2705608.
- Pipecat documentation: typical voice interactions complete in 500-800 ms.
- Moshi: about 200 ms in practice by being speech-to-speech (not our architecture).
- Kyutai STT 1B has a fixed 0.5 s delay. Unmute reports TTS first audio of about 450-750 ms depending on GPU layout.

No source was found for a "standard" 800 ms or 1 s budget; we do not quote one.

Proposed budget, **[ours], unsourced, to be measured, not assumed**, measured from the moment the user stops speaking to the first assistant audio at the speaker:

| Stage | Budget |
|---|---|
| VAD and endpointing | 200-400 ms |
| STT final after endpoint | under 100 ms |
| LLM time to first token | 200-400 ms |
| TTS first audio | 100-250 ms |
| Total | p50 under 800 ms, p90 under 1.2 s |

Barge-in budget **[ours]**: playback silent within 150 ms of the user starting to speak (VAD latency plus confirmation window), and LLM and TTS cancelled within 100 ms of the `Interrupt` event.

The sum of the stage minimums exceeds the human median by a wide margin; the budget is "acceptable for a voice agent", not "human-like". A built-in latency tracer records each stage timestamp per turn so the table is checked against measurements.

## 5. Async runtime

`tokio`, multi-threaded. Reasons **[ours]**: the stages are I/O-bound streams (HTTP SSE, WebSocket, child processes) where cancellation by dropping futures is the natural model; the Rust HTTP ecosystem used for LLM clients (`reqwest`, `async-openai`) is tokio-based; `ort`, `cpal` and AEC work happens on dedicated OS threads and talks to tokio through bounded channels, so the real-time audio path never depends on the scheduler. Alternative considered: runtime-agnostic traits over `futures::Stream`; the traits use `Stream`/`Sink` types so a backend is not forced to expose tokio types, but the engine itself is tokio. tokio 1.54.2 is MIT (crates.io API, 2026-12-15).

## 6. Component choices

Ranking rule: most capable first, then cost, then open source, then permissive licence. All entries below allow commercial use unless flagged. "Code" is the crate or repo licence; "weights" is the model licence. Versions are as read on 2026-12-15.

### 6.1 Audio I/O, resampling, buffers

| Component | Version | Code | Weights | Note |
|---|---|---|---|---|
| cpal | 0.18.2 | Apache-2.0 | n/a | device I/O |
| rubato | 5.1.1 | MIT OR Apache-2.0 | n/a | resampler (alternative: libsamplerate-rs 0.1.0, BSD-2-Clause, C binding) |
| ringbuf | 0.6.0 | MIT OR Apache-2.0 | n/a | SPSC buffer at the callback boundary |
| opus binding | 0.4.0 | MIT/Apache-2.0 | n/a | only for a network transport; links libopus, whose licence was not checked |

### 6.2 AEC and VAD

| Rank | Component | Version | Code | Weights | Note |
|---|---|---|---|---|---|
| AEC 1 | webrtc-audio-processing | 2.1.0 | BSD-3-Clause (licence file; crates.io shows "non-standard") | n/a | WebRTC AEC3, noise suppression, AGC; C++ build |
| AEC 2 | sonora-aec3 | 0.3.0 | BSD-3-Clause | n/a | pure Rust; young |
| AEC 3 | aec-rs | 1.0.0 | MIT | n/a | Speex based; older |
| VAD 1 | Silero VAD v6.3 via voice_activity_detector 0.2.1 (Silero v5) or silero-vad-rust 6.2.2 | MIT | MIT per repo | **Flag**: repo LICENSE and GitHub API say MIT, README badge says CC BY-NC 4.0. Verify before shipping |
| VAD 2 | earshot | 2.0.0 | MIT OR Apache-2.0 | n/a | pure Rust; accuracy vs Silero unknown |
| VAD 3 | webrtc-vad | 0.4.0 | MIT | n/a | unmaintained since 2019 |
| Runtime | ort | 2.0.0-rc.15 | MIT OR Apache-2.0 | n/a | **Flag**: pre-release for over a year; pin exactly. ONNX Runtime itself is MIT |

### 6.3 Streaming STT

| Rank | Component | Code | Weights | Capability | Flag |
|---|---|---|---|---|---|
| 1 | Kyutai STT 1B (stt-1b-en_fr) | Apache-2.0 (repo) | CC-BY-4.0 | true streaming, 0.5 s delay, EN+FR, semantic VAD; Rust server via candle; GPU recommended | attribution |
| 2 | NVIDIA Parakeet-TDT 0.6B v3 | NeMo not checked (use ONNX export or sherpa-onnx) | CC-BY-4.0 | 25 European languages; RTFx 3332 on Open ASR leaderboard; streaming is NeMo-side chunking with 2 s chunks | attribution |
| 3 | sherpa-onnx 2.0.4 streaming Zipformer / paraformer / CTC | Apache-2.0 | per model | Rust crate; CPU friendly; EN, ZH, KO, FR, RU and others | check each model |
| 4 | whisper.cpp v1.9.6 with Whisper large-v3-turbo | MIT | MIT | not natively streaming; the stream example re-decodes every 0.5 s; portable; WER 7.83, RTFx 200 | whisper-rs 0.16.0 is Unlicense, GitHub copy archived, upstream on Codeberg |
| other | Moonshine | MIT | MIT except legacy non-English non-streaming models | tiny 27M and base 61M English | **Flag**: legacy non-English models are non-commercial. English only until verified |
| other | Canary-1b-v2 | n/a | CC-BY-4.0 | batch/chunked, not streaming | not a candidate |
| hosted | Deepgram, AssemblyAI and others | n/a | n/a | not researched | paid; owner approval needed |

### 6.4 LLM

| Rank | Component | Cost | Note |
|---|---|---|---|
| 1 | Claude Sonnet 5.5 (`claude-sonnet-5-5`) | $2 / $10 per MTok in/out, latency "Fast" | default for voice; Opus 5.5 ($4/$20) and Fable 5.2 ($8/$40) are "Moderate" latency for harder reasoning; Haiku 5.5 (from $0.10/$0.50) is "Fastest". Source: Anthropic models overview |
| 2 | any OpenAI-compatible endpoint (llama.cpp server, mistral.rs, vLLM) | free to run locally | `async-openai` 0.43.0 (MIT). Model weight licences vary (Llama, Gemma and others carry use restrictions); not researched. The user chooses the weights |
| 3 | in-process `llama-cpp-2` 0.1.161 (MIT OR Apache-2.0) over llama.cpp (MIT), or mistral.rs 0.8.1 (MIT) | free | later milestone |

Prefix-cache facts behind the prompt layout in section 3.4 (vendor docs): Anthropic orders the prefix tools, system, messages; hits need an identical prefix; default entry lifetime 5 min (1 h optional); cache writes cost 1.25x (5 min) or 2x (1 h) of input price and reads 0.1x or less; minimum cacheable length 512 tokens for Sonnet 5.5, Haiku 5.5, Opus 5.5 and Fable 5.2; an entry is available only after the first response starts. Source: https://platform.claude.com/docs/en/build-with-claude/prompt-caching (about two thirds of the page read). vLLM: https://docs.vllm.ai/en/latest/features/automatic_prefix_caching.html (default state of the flag not stated). llama.cpp: https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md (`cache_prompt` default true, `--cache-reuse` default 0; may make results nondeterministic; behaviour on client disconnect **[unverified]**).

No official Rust SDK for Claude was found. Community crates exist (`anthropic-ai-sdk` 0.2.27, MIT; `misanthropy` 0.0.8, stale). Plan: a thin client of our own over `reqwest` and SSE for the streaming Messages API. `genai` 0.7.7 (MIT OR Apache-2.0) is a possible multi-provider layer; its Claude streaming support is **[unverified]**.

### 6.5 Streaming TTS

Which engines take text incrementally (input streaming), as opposed to batch engines that need our own chunking:

| Engine | Text streamed in | Code | Weights | Commercial | Note |
|---|---|---|---|---|---|
| Kyutai TTS 1.6B en_fr | yes: audio starts after the first few words; the streaming script is `tts_pytorch_streaming.py` (the default script waits for all text) | Python MIT, Rust server Apache-2.0 | CC-BY-4.0 | yes (attribution) | EN and FR; audio lags text by 16 steps (1.28 s offset) per the card; the Rust server runs the Python implementation underneath |
| Qwen3-TTS 12Hz 1.7B | card says streaming, first packet after one input character; input-side details not on the page **[unverified]** | Apache-2.0 | Apache-2.0 | yes | 10 languages; "as low as 97 ms" is a vendor claim |
| Orpheus 3B ft | card claims input streaming at about 100 ms, method not given **[unverified]** | not checked | Apache-2.0 on card, Llama 3.2 base | verify Llama terms | vendor claim |
| CosyVoice 2/3 | search summary only **[unverified]** | Apache-2.0 | not checked | verify | |
| Kokoro-82M | no (batch); chunk by sentence or clause in our code | Apache-2.0 (kokoro-onnx wrapper MIT) | Apache-2.0 | yes | 8 languages |
| sherpa-onnx VITS-style | no (batch); chunking | Apache-2.0 | per voice | check each | |
| VibeVoice-Realtime-0.5B | per search summary only | MIT | research-use-only note, primary page unread | **not recommended until verified** | **[unverified]** |

Chunking fallback **[ours]**: for batch engines the chunker flushes on sentence end, or on a clause boundary after N tokens, or on a timeout; the first chunk is sent early. For incremental engines the raw delta stream goes straight through and `Flush` marks the end. Every engine adapter reports which text range each audio chunk covers so `heard_text` can be computed (section 3.6). Word timestamps per engine are **[unverified]**.

| Rank | Component | Code | Weights | Capability | Flag |
|---|---|---|---|---|---|
| 1 | Kyutai TTS 1.6B (en_fr) | Apache-2.0 / MIT parts | CC-BY-4.0 | streams in text, starts speaking after the first words; Unmute reports about 750 ms TTS latency on one L40S, about 450 ms with separate GPUs; a secondary summary says about 220 ms from first text token to first audio **[unverified]** | attribution; GPU (about 5.3 GB VRAM per Unmute README) |
| 2 | Kokoro-82M v1.0 | Apache-2.0 | Apache-2.0 | 82M params, 8 languages, 54 voices; CPU via ort; we stream by sentence chunk. Rust crate `kokoro-tts` 0.3.3 (Apache-2.0, uses ort rc.12) | phonemiser dependency not verified (misaki is Apache-2.0; see espeak-ng below) |
| 3 | sherpa-onnx TTS 2.0.4 (VITS-style models) | Apache-2.0 | per model | runs VITS/Piper-format models | check each voice |
| hosted | ElevenLabs, Cartesia and others | n/a | n/a | not researched | paid; owner approval |
| **Excluded** | Piper current (OHF-Voice/piper1-gpl) | GPL-3.0 | per voice | | copyleft |
| **Excluded** | espeak-ng | GPL-3.0 | n/a | phonemiser behind Piper and many TTS stacks | copyleft; piper-rs and kokoro-tts dependence on it is **[unverified]** |
| Caution | piper-rs 0.2.0 / rhasspy/piper (archived) | MIT | per voice | | most voices need espeak-ng |

### 6.6 Licence flags (summary)

1. GPL-3.0: piper1-gpl and espeak-ng. Not linked.
2. Non-commercial: Moonshine legacy non-English models. Silero VAD README badge conflicts with the repo licence.
3. Use restriction: LiveKit turn-detector model. Excluded.
4. Attribution (CC-BY-4.0): Kyutai STT/TTS/Moshi weights, NVIDIA Parakeet and Canary. Needs a NOTICE file and a runtime-visible credits listing.
5. Pre-release or young: `ort` 2.0.0-rc.15, whisper-rs (archived mirror), sonora-aec3 and the Rust TTS crates.
6. Per-voice Piper licences and per-LLM weight licences were not checked.
7. voco-rs itself is under the PolyForm Shield License 1.0.0 (open question 1, answered).
8. **NemotronLabs VoiceChat** (speech-to-speech): licence disputed between sources (OpenMDW 1.1 per NVIDIA's catalogue, research-only per the model card, NVIDIA Open Model License per one tracker, separate evaluation licence for the container). **Not recommended** until the repository licence file is read. May be named only as an example plug-in whose user must check terms.
9. **VAP-Realtime** weights: academic use only. **Not usable.** VAP code (MIT) has no stated weights licence.
10. **VibeVoice-Realtime-0.5B**: MIT code but a research-use note; primary page unread. **Not recommended, unverified.**
11. **Pipecat Smart Turn v3.2**: BSD-2 code and card tag; training-data licence not stated. Probable yes, confirm before shipping.
12. **Krisp** (Pipecat strategy): proprietary SDK, excluded. **LiveKit adaptive interruption model**: licence not stated, not used.
13. Protocol and plug-in crates (all permissive, versions from crates.io 2026-12-15): tonic 0.14.10 MIT, jsonrpsee 0.26.2 MIT, tokio-tungstenite 0.30.0 MIT, wasmtime 51.0.1 Apache-2.0 WITH LLVM-exception, extism 1.42.0 BSD-3-Clause, abi_stable 0.11.3 MIT/Apache-2.0 (stale). The core needs only tokio-tungstenite for the WebSocket adapter, in a feature-gated crate.

**Licence rule (owner, 2026-12-15), for dependencies, models and datasets** (including build tools, test data and the demo app):

- free for commercial use, with no royalty;
- attribution is fine;
- nothing that forces source availability or share-alike back on voco-rs: no non-commercial, share-alike, GPL/LGPL/AGPL/MPL or custom field-of-use terms;
- where there is a choice, prefer Apache-2.0, MIT or BSD, then other attribution-only licences (CC BY, ISC, Zlib, public domain/CC0).

Each pick records its licence and URL. Applied to the later milestones: UniFFI and cbindgen are MPL-2.0 and so are excluded (14 below); the CC BY test datasets pass (section 8, test data).

14. **Binding and tooling licences** (crates.io, 2026-12-15): pyo3 0.30.1 MIT OR Apache-2.0; maturin 1.16.0 MIT OR Apache-2.0; napi 3.17.0 MIT; wasm-bindgen 0.2.130 MIT OR Apache-2.0; tauri 3.0.0-alpha.7 (stable 2.x not read) Apache-2.0 OR MIT; rmcp 3.14.0 Apache-2.0; hf-hub 1.0.0 Apache-2.0; diplomat 0.17.0 MIT OR Apache-2.0; safer-ffi 0.2.0-alpha.1 MIT; flutter_rust_bridge 2.14.0-beta.2 MIT. **cbindgen 0.29.4 and uniffi 0.33.0 are MPL-2.0: excluded.**

### 6.7 Turn-taking models

| Rank | Component | Code | Weights | Capability | Flag |
|---|---|---|---|---|---|
| 1 | Pipecat Smart Turn v3.2 | BSD-2-Clause | card tag bsd-2-clause | audio end-of-turn, 23 languages, about 8M params ONNX | training-data licence unstated (item 11 above) |
| 2 | Kyutai STT 1B semantic VAD | Apache-2.0 / MIT | CC-BY-4.0 | end-of-turn signal inside STT, 1B model only | attribution |
| 3 | Silero VAD | MIT | MIT | speech onset and offset only | badge conflict (section 6.2) |
| excluded | LiveKit turn detector; VAP-Realtime weights; Krisp | | | | licence (6.6 items 3, 9, 12) |

Sources: https://github.com/pipecat-ai/smart-turn, https://huggingface.co/pipecat-ai/smart-turn-v3, https://github.com/kyutai-labs/delayed-streams-modeling, https://github.com/inokoj/VAP-Realtime, https://docs.pipecat.ai/server/utilities/turn-management/user-turn-strategies, https://docs.livekit.io/agents/build/turns/.

## 7. Scaffold layout (proposal, no code in this PR)

Cargo workspace, one crate per concern, so the permissive core stays free of heavy backends. Names are provisional **[ours]**.

```
voco-rs/
  Cargo.toml                 workspace
  crates/
    voco-core/               Stt/Mid/Tts traits, Capabilities, event bus, frame types, turn manager, cancellation, metrics
    voco-adapter/            provisional out-of-process adapter protocol (stdio + WebSocket), client and host side
    voco-mid-*/              compatibility crates: openai-compat (chat SSE), anthropic (SSE), realtime-ws (speech-to-speech)
    voco-audio/              cpal I/O, rubato, ringbuf, playback buffer and played-frame counter
    voco-aec/                AEC trait + webrtc-audio-processing and sonora backends (feature flags)
    voco-vad/                VAD trait + Silero (ort) and earshot backends
    voco-stt-*/              one crate per backend: kyutai, sherpa, whisper
    voco-tts-*/              one crate per backend: kokoro, kyutai, sherpa
    voco-cli/                example: talk to a model from the terminal; latency benchmark
  docs/ spec.md, NOTICE guidance, adr/
```

Core traits (shape only, **[ours]**; exact signatures are milestone 1 work):

- `Stt`, `Mid`, `Tts`, `Capabilities` and the event types as in section 3.7 (they replace the earlier `SttStream`, `LlmStream`, `TtsStream` sketch).
- `Vad`, `Aec`: synchronous frame processors so they can run on the audio thread pool.
- Public enums and option structs that may grow (events, errors, configs) are `#[non_exhaustive]`, with `Default` plus setters for options, so adding to them does not break callers.

The workspace must build with `cargo check` using only crates.io dependencies, and the root crate keeps `publish = false` until the owner decides otherwise.

## 8. Milestones

Each is small and has an acceptance check.

| # | Milestone | Acceptance check |
|---|---|---|
| M0 | Repo hygiene: licence chosen, `deny.toml` licence allow-list, CI with fmt, clippy, test | CI green; `cargo deny` rejects a GPL test dependency |
| M1 | Workspace scaffold, `Stt`/`Mid`/`Tts` traits and `Capabilities`, fake backends | `cargo test` passes a scripted fake conversation end to end twice: once with a text-only fake Mid (STT and TTS inserted) and once with an audio-in/audio-out fake Mid (STT and TTS skipped) |
| M2 | Event bus with `turn_id` and `seq`, turn manager state machine (section 3.5), cancellation | property test: after a cancel, no frame from the cancelled `turn_id` is emitted, even with reordered late events |
| M3 | Audio engine: cpal in/out, resampling, playback buffer with played-frame counter | loopback recording shows no underruns over 10 minutes; counter matches samples played within one buffer |
| M3b | **Bindings** **[ours]**: (1) a C ABI crate with a hand-written, versioned header (cbindgen is MPL-2.0, excluded); (2) Python package via PyO3 and maturin; (3) Node package via napi-rs; (4) WASM build via wasm-bindgen (which parts can run in a browser: the turn manager and event bus yes, cpal audio no, so it takes audio from the page); (5) Swift and Kotlin path: thin wrappers over the C ABI (Swift imports C directly; Kotlin through JNI or JNA). UniFFI is MPL-2.0 and excluded; diplomat (MIT OR Apache-2.0) is a candidate **[unverified]**: its Swift and Kotlin support was not read. Licences in 6.6 item 14 | Each binding runs the M1 scripted fake conversation from its own language and gets the same event sequence as the Rust test (golden event log compared byte for byte); the C header is checked in CI against the crate; the WASM build runs the same script in headless Node; every tool's licence is recorded in the PR |
| M4 | VAD (earshot) and silence endpointing | recorded clip set: speech start and stop within tolerance; Silero licence question closed |
| M4a | **Test data** **[ours]**: the `voco-testdata` crate's manifest and checksum loader, with a small download client of our own (HTTPS on the hyper and rustls crates M5 uses; not the `hf-hub` crate, whose dependency tree includes MPL-2.0 and CDLA-Permissive-2.0 code; GP, 2026-12-15), with pinned dataset revisions, small pinned subsets and SHA-256 checksums in a manifest, cached outside the repo (for example the user cache directory); anonymous downloads are rate limited per IP (https://huggingface.co/docs/hub/rate-limits), so CI uses a read-only `HF_TOKEN`. **Use** (all pass the licence rule): LibriSpeech test-clean and dev-clean (CC BY 4.0, https://huggingface.co/datasets/openslr/librispeech_asr) for STT; LJSpeech (public domain, https://keithito.com/LJ-Speech-Dataset/) for TTS and clean speech; MUSAN (CC BY 4.0, https://www.openslr.org/17/) for noise, music and speech in VAD and AEC tests; AMI (CC BY 4.0, https://groups.inf.ed.ac.uk/ami/corpus/license.shtml; read its consent notes first) for overlap; VCTK (CC-BY-4.0 per its Hugging Face card, https://huggingface.co/datasets/CSTR-Edinburgh/vctk) or LibriTTS (CC BY 4.0, https://www.openslr.org/60/). Optional: DNS Challenge parts that are Freesound CC0, AudioSet (CC BY 4.0), and its room impulse responses (Apache-2.0 only), https://github.com/microsoft/DNS-Challenge. **Avoid:** ESC-50 full (CC BY-NC 3.0); DEMAND (CC BY-SA 3.0); People's Speech (mixed CC-BY-SA, 2 TB); Common Voice (licence unverified, moved to the Mozilla Data Collective); LDC Switchboard and Fisher (paid); SwDA annotations (CC BY-NC-SA). No open two-party backchannel corpus was found: synthesise by mixing clips, or cut AMI segments. Attribution for CC BY sets goes in NOTICE (M11). PR CI uses only fake or tiny checked-in clips; real-voice runs happen on the owner's Mac (real devices, real recordings) and in a nightly job, apart from PR CI | the download client fetches a pinned subset twice: the second run is a cache hit and every checksum matches; a corrupted cache file is detected and refetched; the manifest lists licence and URL per dataset and a test fails if an avoided licence appears; the nightly job runs the M4 and M7 checks on the fetched sets and publishes pass or fail without gating PRs; the owner's Mac run is a documented command with the same report format |
| M4b | **Real-data test clips** **[ours]**: split out of M4a (GP, 2026-12-15). Fill `voco-testdata`'s bundled manifest with a few dozen pinned real clips from the sets M4a lists, fetched by our own download client; choose the clip source; read AMI's consent documents before using it | the download half of M4a's checks (fetch twice with a cache hit, a corrupted file refetched, the nightly job); the two tests in `crates/voco-testdata/tests/bundled_real_data.rs` pass with `VOCO_REAL_DATA=1` |
| M5 | Anthropic and OpenAI-compatible streaming Mid compatibility crates, cancellable | cancelling mid-stream closes the connection within 100 ms (measured) |
| M5a | **Agent integrations** **[ours]**: an MCP server exposing voice sessions (start, send text, stream events, cancel) using rmcp (Apache-2.0; its repo LICENSE says new code is Apache-2.0, older contributions may remain MIT); AG-UI events mapped from the event bus; adapters for LangGraph, the OpenAI Agents SDK and the Vercel AI SDK. **Verified to exist** (repo and licence read 2026-12-15): the MCP Rust SDK; AG-UI (MIT); LangGraph (MIT, also langgraphjs MIT); OpenAI Agents SDK (openai-agents-python MIT, openai-agents-js MIT); Vercel AI SDK (Apache-2.0 per its LICENSE file). Pipecat's own MCP server is confirmed in the notes. **Not verified:** that any of these frameworks has a hook where a voice pipeline plugs in, or an existing voice adapter; each adapter starts with a one-page read of that framework's docs, and the research notes found no existing voco-style adapter | A script drives a voice session through the MCP server (initialize, start session, text in, events out, cancel) against the fake backends; cancel stops audio within 100 ms; AG-UI event stream for one turn including an interruption validates against AG-UI's published event types; each adapter has one passing example against a fake or recorded model, and an adapter whose framework has no usable hook is dropped and recorded, not faked |
| M6 | First STT backend (sherpa-onnx streaming) and first TTS backend (Kokoro) | CLI holds a spoken half-duplex conversation locally |
| M6a | **Demo app** **[ours]**: a small Tauri app (Apache-2.0 OR MIT) after M6, talking to the core over the Node binding or a local WebSocket (M10), with the first STT and TTS backends. It is a demonstration, not a product. Linux needs the web-view system libraries (webkit2gtk 4.1 and GTK development packages, plus libsoup, librsvg and an appindicator library; exact package list **[unverified]**, read from https://v2.tauri.app/start/prerequisites/ before use); they are system libraries that are LGPL, linked dynamically by Tauri and not a Cargo dependency of voco-rs, which needs an owner decision under the licence rule (section 9). Installing them needs the owner's OK where it touches a build machine | the app starts, shows a live transcript and plays an answer from a local backend on the owner's Mac; a CI job builds it on Linux and macOS without publishing; a test confirms that voco-core and the bindings do not depend on the app |
| M7 | Full-duplex: AEC with far-end tap, barge-in, history truncation by `PlayedUpTo` | scripted test: interrupt at a known sample, history contains exactly the played text |
| M8 | Overlap handling: `AgentPaused`, reversible duck, noise/backchannel/interruption classifier (rules), resume, history rewritten to heard text | scripted audio: a 100 ms cough and a spoken "mm-hm" resume playback and log no interruption; a 3-word utterance cancels and the history ends at the heard text; a no-word noise after confirmation resumes |
| M8a | Turn-end prediction: Smart Turn v3.2 in the hybrid endpointer; its training-data licence question closed or recorded | on a labelled clip set, false cut-offs and true-end recall reported against silence-only; the hybrid is not worse than silence-only on recall |
| M8b | Speculative generation (section 3.4): stable partials, private buffer, promote or restart, caps, prefix-cache-friendly prompt | scripted fake Mid: a matching final promotes with zero re-generation; a changed final cancels and restarts; a long turn skips speculation; no speculative byte reaches TTS or the speaker before promotion; counters for hits, discards and wasted tokens are exact |
| M9 | Latency tracer and benchmark; Kyutai STT and TTS backends (incremental text input) | p50 and p90 for the section 4 table reported on named hardware, with and without speculation, same recorded conversations |
| M9a | Out-of-process adapter (stdio then WebSocket), provisional wire format, explicit cancel | a sample STT and a sample TTS written in another language run as subprocesses; cancel stops audio within 100 ms; a killed child does not hang the turn |
| M10 | WebSocket client transport (needs Opus); realtime-style speech-to-speech compatibility crate against a fake server | scripted fake realtime server drives a full turn including an interruption and truncate; a browser or script client holds a conversation over WebSocket; Opus licence checked |
| M11 | whisper.cpp fallback STT; docs and NOTICE for CC-BY models | NOTICE generated; docs build |

## 9. Open questions for the owner

Deduplicated from the researcher's ten. Public names, licences and model choices are the owner's call.

1. Licence for voco-rs itself: answered. The PolyForm Shield License 1.0.0, source available ([ADR 0127](adr/0127-move-to-polyform-shield-licence.md)).
2. Is a GPU assumed? Kyutai models want about 2.5 GB (STT) and 5.3 GB (TTS) VRAM; the CPU-only path (Kokoro, sherpa-onnx, whisper.cpp) is lower quality or higher latency.
3. Are hosted STT/TTS allowed as optional backends behind traits? Any paid API needs approval before the spec names one.
4. Is CC-BY-4.0 attribution acceptable (Kyutai, NVIDIA models)?
5. Target platforms (Linux server, macOS, Windows, mobile)? This drives AEC choice and GPU backends.
6. Transport: local microphone only first, or WebSocket/WebRTC for remote clients (needs Opus)?
7. Languages beyond English (and French for Kyutai)?
8. Accept the pre-release `ort` pinned exactly?
9. Who verifies the Silero VAD licence (MIT per repo versus the CC BY-NC badge) before adoption?
10. Confirm the headline latency goal (p50 under 800 ms) and the barge-in budget.

11. Does Smart Turn v3.2's undisclosed training-data licence matter for a commercial licence? Needs a check with its maintainers.
12. Ship the adapter wire format (stdio and WebSocket) as a documented, versioned public API in v1, or keep it internal until it settles? It is a public name and format, so it needs the review panel before the owner decides.
13. Agent-generated backchannels: leave out of v1 (this spec) or fund training our own model from our own data?
14. Which speech-to-speech model, if any, is wanted as a first example plug-in? None read so far has a confirmed commercial licence.
15. Test Anthropic stream cancellation and billing with a real key? Needs the owner's approval (paid API).

New with the bindings, integration, test-data and demo milestones (**[ours]**; all are the owner's call):

16. Package names on PyPI, npm and for the C library and Swift/Kotlin packages. Publishing is the owner's decision (repo rule: nothing is published, `publish = false`); the spec names none. Public names also pass the review panel before reaching the owner.
17. The C ABI and the event wire format are public, versioned APIs once bindings ship: which stability promise (semver on the header, an ABI version field) does the owner want?
18. UniFFI and cbindgen are MPL-2.0 and excluded by the licence rule. Is that the intended reading for build-time tools that are not linked into voco-rs, or may they be used? The hand-written header and thin Swift and Kotlin wrappers cost more work.
19. The Tauri web view on Linux uses LGPL system libraries (dynamic, not a Cargo dependency). Acceptable for a demo app, or should the demo be a browser page served by the CLI?
20. Which agent frameworks first (LangGraph, OpenAI Agents SDK, Vercel AI SDK)? Each adapter needs a verified plug-in point (section 8, M5a); drop any that has none.
21. Hugging Face: may CI use a read-only `HF_TOKEN` (a free account token) for dataset fetches? Real-device runs on the owner's Mac: which Mac and which recordings (the owner's own voice needs consent and must not be committed)?
22. Is AMI acceptable given its consent notes, or use only LibriSpeech, MUSAN and VCTK?

## 10. Not verified

- Kyutai TTS 220 ms figure (secondary summary only) and the Kyutai 2.6B STT delay.
- Moonshine streaming model names, sizes and latency; Rust support.
- Silero chunk latency in ms on target hardware.
- AEC quality comparisons between AEC3, sonora-aec3 and Speex.
- Hosted STT/TTS pricing and latency.
- Piper voice licences, per-LLM weight licences.
- Pipecat's interruption design and OpenAI Realtime audio truncation behaviour (not on the pages read).
- Whether piper-rs and kokoro-tts link espeak-ng.
- libopus licence.
- Whether `genai` supports Claude streaming.
- Smart Turn v3.2 training-data licence; its latency claims (vendor) on our hardware.
- Whether Qwen3-TTS, Orpheus and CosyVoice truly accept streamed text input; per-engine word timestamps for `heard_text`.
- VibeVoice-Realtime licence (search result only); NemotronLabs VoiceChat licence (disputed sources).
- Hosted-stream cancellation behaviour and billing (Anthropic), llama.cpp disconnect behaviour; about one third of the Anthropic prompt-caching page was unread.
- The 2026 arXiv results (speculation, endpoint anticipation, Voice-Light, RelayS2S, VoiceChat, Full-Duplex-Bench): abstracts only, the numbers are the authors' claims; Schlangen and Skantze 2011 details; Voice-Light code licence.
- Whether WASM plug-ins fit real-time audio.
- The speculation thresholds, caps and edit-distance tolerance in section 3.4: our own, unmeasured, apart from LiveKit's reference defaults.
- The whole proposed latency budget and the barge-in budget in section 4: our own, unmeasured.
- Binding and integration milestones: diplomat's Swift and Kotlin support; that LangGraph, the OpenAI Agents SDK and the Vercel AI SDK have a plug-in point for a voice pipeline; the exact Tauri Linux package list; Tauri stable-version licence (only the 3.0.0-alpha.7 crates.io entry was read).
- Test data: dataset licences are as listed in the research notes of 2026-12-15 and were not re-read at the source for each file; AMI consent notes; our download client's behaviour with pinned revisions and checksums.
