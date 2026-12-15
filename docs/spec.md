# voco-rs specification (draft)

Status: draft for owner review. Date: 2026-12-15.
Sources: every fact below comes from the research notes of the same date (crates.io API, GitHub API, Hugging Face model cards, vendor docs, one peer-reviewed paper). Anything marked **[ours]** is a proposal of this spec, not a sourced fact. Anything marked **[unverified]** is listed again in section 10.

## 1. Goals and non-goals

### Goals

1. A Rust library that turns a microphone-to-speaker (or network) audio stream into a spoken conversation with an LLM: STT, LLM and TTS in a streaming cascade.
2. Pluggable: the owner's README asks to "connect STT, LLM, and TTS models of your choice in what could hopefully be any combination". Each stage is a trait; backends are separate crates.
3. Full duplex: the user can speak while the assistant is speaking. The pipeline detects it, stops playback quickly, cancels in-flight LLM and TTS work, and keeps the conversation history limited to what the user actually heard.
4. Low perceived latency: a target budget (section 4), measured by a built-in benchmark rather than assumed.
5. Free for commercial use: every default dependency and every default model has a licence that permits commercial use, ranked as the brief says: most capable first, then cost, then open source, then permissive licence.
6. Runs fully local with no paid service; hosted backends are optional adapters.

### Non-goals (first releases)

- Training or fine-tuning models.
- Speech-to-speech models as the core (Moshi style). They may arrive later as a separate backend (section 3.6).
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

Lessons we adopt:

1. One event bus with an explicit upstream interrupt signal that flushes TTS and cancels the LLM stream.
2. Track how much audio was actually played, so the LLM context contains only what the user heard.
3. Keep "speech started" (cheap, fast VAD) separate from "turn ended" (endpointing, semantic or silence based).
4. Recover from false interruptions instead of treating every noise as a barge-in.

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
  AEC --> STT[streaming STT]
  VAD -->|SpeechStarted, SpeechStopped| TURN[turn manager]
  STT -->|partial and final transcripts| TURN
  TURN -->|UserTurn text + history| LLM[streaming LLM]
  LLM -->|token deltas| SEG[sentence segmenter]
  SEG -->|text chunks| TTS[streaming TTS]
  TTS -->|PCM frames| PB
  PB --> RS_OUT[resample to device rate]
  RS_OUT -->|ringbuf SPSC| SPK

  TURN -. Interrupt .-> LLM
  TURN -. Interrupt .-> TTS
  TURN -. Flush .-> PB
  PB -. PlayedUpTo(sample) .-> TURN
```

Solid arrows are data channels (bounded, single producer, single consumer where possible). Dotted arrows are control events on the bus. The audio callbacks never allocate, lock or block; they only touch the ring buffers.

### 3.2 Audio in and out

- Device I/O with `cpal`, resampling with `rubato`, lock-free hand-off with `ringbuf` (all permissive).
- Internal format: 16 kHz mono f32 for the input side (the rate the VAD and most STT models use); TTS output at the model's native rate, resampled to the device rate at the very end.
- The playback buffer counts frames handed to the speaker. This counter is the far-end reference for AEC and the source of `PlayedUpTo`, which is how the LLM context is truncated after an interruption.

### 3.3 AEC, VAD and end-of-turn detection

- **AEC** is an optional stage that takes the playback signal as its far-end reference. With speakers it is required for barge-in (otherwise the assistant hears itself); with headphones it can be switched off. Preferred: WebRTC AEC3 through `webrtc-audio-processing` (BSD-3, needs a C++ build); fallback: `sonora-aec3` (pure Rust, BSD-3, young). AEC quality comparison is **[unverified]**.
- **VAD** produces `SpeechStarted` and `SpeechStopped` from 30+ ms chunks. Preferred: Silero VAD through `voice_activity_detector` or `ort` (licence caveat in section 6.2); fallback `earshot` (pure Rust).
- **End-of-turn** is a separate decision from VAD stop. The turn manager supports pluggable endpointing strategies:
  1. silence endpointing: VAD stop plus a configurable hold time;
  2. STT-signalled: a streaming STT with semantic VAD (Kyutai STT) declares the turn over;
  3. text heuristic: silence hold shortened when the transcript ends in terminal punctuation and lengthened when it ends mid-clause **[ours]**.
  Default is strategy 1 for portability. A learned turn-detection model is out of scope until a permissively licensed one is identified (the LiveKit model is excluded by its licence).

### 3.4 Streaming STT to LLM to streaming TTS

- STT emits partial and final transcripts. The turn manager buffers them; on end-of-turn it sends the final text and the history to the LLM.
- The LLM streams token deltas. A sentence segmenter cuts the stream at sentence or clause boundaries (first chunk allowed to be short to reduce time to first audio **[ours]**) and feeds TTS as soon as a chunk is complete. TTS backends that accept text incrementally (Kyutai TTS) get the raw stream instead.
- Speculative start (running the LLM on the partial transcript before end-of-turn and discarding if the user continues) is a possible later optimisation, not in scope **[ours]**.

### 3.5 Barge-in, cancellation and false-interruption recovery

State machine of the turn manager **[ours]**: `Idle -> UserSpeaking -> Thinking -> AssistantSpeaking -> (UserSpeaking | Idle)`.

Barge-in:

1. While `AssistantSpeaking`, `SpeechStarted` (after AEC) starts a short confirmation window. Confirmation needs a minimum speech duration and, optionally, a minimum number of transcribed words (the same two knobs LiveKit documents).
2. On confirmation the manager emits `Interrupt`. All of the following happen: playback is flushed immediately (fade out over a few ms to avoid a click); the in-flight LLM request is cancelled (dropping the HTTP stream or aborting the local generation); the TTS job is cancelled; queued text chunks are discarded.
3. The conversation history keeps only the assistant text that corresponds to audio up to `PlayedUpTo`, marked as interrupted.
4. The pipeline moves to `UserSpeaking`.

False-interruption recovery:

- If confirmation fails (the noise ends before the minimum duration) nothing was cancelled, and playback continues. During the confirmation window playback is ducked, not stopped.
- If an interruption was confirmed but the STT returns no words within a timeout, the manager resumes: it restarts playback from the unplayed text. This needs TTS to be restartable from a text offset, so the segmenter keeps the unplayed text until confirmed **[ours]**. LiveKit documents the same resume-after-timeout behaviour; backchannel filtering is a possible later refinement.

Cancellation is a first-class requirement: every stage owns a `CancellationToken`-style handle, and a test asserts that after `Interrupt` no further audio is produced by the cancelled generation.

### 3.6 Later: speech-to-speech backend

A second pipeline mode could host a Moshi-style model behind a different trait (audio in, audio out, no text stages). It is out of scope for now. The event bus and audio engine are designed so that it would reuse them.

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

`tokio`, multi-threaded. Reasons **[ours]**: the stages are I/O-bound streams (HTTP SSE, WebSocket, child processes) where cancellation by dropping futures is the natural model; the Rust HTTP ecosystem used for LLM clients (`reqwest`, `async-openai`) is tokio-based; `ort`, `cpal` and AEC work happens on dedicated OS threads and talks to tokio through bounded channels, so the real-time audio path never depends on the scheduler. Alternative considered: runtime-agnostic traits over `futures::Stream`; the traits use `Stream`/`Sink` types so a backend is not forced to expose tokio types, but the engine itself is tokio. tokio's licence (MIT) was not looked up in the research; **[unverified]**, check before the first commit that depends on it.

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

No official Rust SDK for Claude was found. Community crates exist (`anthropic-ai-sdk` 0.2.27, MIT; `misanthropy` 0.0.8, stale). Plan: a thin client of our own over `reqwest` and SSE for the streaming Messages API. `genai` 0.7.7 (MIT OR Apache-2.0) is a possible multi-provider layer; its Claude streaming support is **[unverified]**.

### 6.5 Streaming TTS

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
7. voco-rs itself has no licence (open question 1).

## 7. Scaffold layout (proposal, no code in this PR)

Cargo workspace, one crate per concern, so the permissive core stays free of heavy backends. Names are provisional **[ours]**.

```
voco-rs/
  Cargo.toml                 workspace
  crates/
    voco-core/               traits, event bus, frame types, turn manager, cancellation, latency tracer
    voco-audio/              cpal I/O, rubato, ringbuf, playback buffer and played-frame counter
    voco-aec/                AEC trait + webrtc-audio-processing and sonora backends (feature flags)
    voco-vad/                VAD trait + Silero (ort) and earshot backends
    voco-stt-*/              one crate per backend: kyutai, sherpa, whisper
    voco-llm-*/              anthropic (reqwest + SSE), openai-compat
    voco-tts-*/              one crate per backend: kokoro, kyutai, sherpa
    voco-cli/                example: talk to a model from the terminal; latency benchmark
  docs/ spec.md, NOTICE guidance, decisions/
```

Core traits (shape only, **[ours]**; exact signatures are milestone 1 work):

- `SttStream`: audio frames in, a stream of `Transcript { text, is_final }` out.
- `LlmStream`: `(history, user text)` in, a stream of text deltas out, cancellable.
- `TtsStream`: text chunks in, a stream of PCM frames out, cancellable, reports sample rate.
- `Vad`, `Aec`: synchronous frame processors so they can run on the audio thread pool.
- Public enums and option structs that may grow (events, errors, configs) are `#[non_exhaustive]`, with `Default` plus setters for options, so adding to them does not break callers.

The workspace must build with `cargo check` using only crates.io dependencies, and the root crate keeps `publish = false` until the owner decides otherwise.

## 8. Milestones

Each is small and has an acceptance check.

| # | Milestone | Acceptance check |
|---|---|---|
| M0 | Repo hygiene: licence chosen, `deny.toml` licence allow-list, CI with fmt, clippy, test | CI green; `cargo deny` rejects a GPL test dependency |
| M1 | Workspace scaffold and core traits with fake backends | `cargo test` passes a scripted fake STT/LLM/TTS conversation end to end |
| M2 | Event bus, turn manager state machine, cancellation tokens | property test: after `Interrupt`, no frame from the cancelled generation is emitted |
| M3 | Audio engine: cpal in/out, resampling, playback buffer with played-frame counter | loopback recording shows no underruns over 10 minutes; counter matches samples played within one buffer |
| M4 | VAD (Silero) and silence endpointing | recorded clip set: speech start and stop within tolerance; Silero licence question closed |
| M5 | Anthropic and OpenAI-compatible streaming LLM backends, cancellable | cancelling mid-stream closes the connection within 100 ms (measured) |
| M6 | First STT backend (sherpa-onnx streaming) and first TTS backend (Kokoro) | CLI holds a spoken half-duplex conversation locally |
| M7 | Full-duplex: AEC with far-end tap, barge-in, history truncation by `PlayedUpTo` | scripted test: interrupt at a known sample, history contains exactly the played text |
| M8 | False-interruption recovery | test: a 100 ms cough does not stop speech; a noise with no words after confirmation resumes |
| M9 | Latency tracer and benchmark; Kyutai STT and TTS backends | p50 and p90 for the section 4 table reported on named hardware |
| M10 | WebSocket transport (needs Opus) | browser or script client holds a conversation; Opus licence checked |
| M11 | whisper.cpp fallback STT; docs and NOTICE for CC-BY models | NOTICE generated; docs build |

## 9. Open questions for the owner

Deduplicated from the researcher's ten. Public names, licences and model choices are the owner's call.

1. Licence for voco-rs itself (MIT OR Apache-2.0 dual?). The repo has none.
2. Is a GPU assumed? Kyutai models want about 2.5 GB (STT) and 5.3 GB (TTS) VRAM; the CPU-only path (Kokoro, sherpa-onnx, whisper.cpp) is lower quality or higher latency.
3. Are hosted STT/TTS allowed as optional backends behind traits? Any paid API needs approval before the spec names one.
4. Is CC-BY-4.0 attribution acceptable (Kyutai, NVIDIA models)?
5. Target platforms (Linux server, macOS, Windows, mobile)? This drives AEC choice and GPU backends.
6. Transport: local microphone only first, or WebSocket/WebRTC for remote clients (needs Opus)?
7. Languages beyond English (and French for Kyutai)?
8. Accept the pre-release `ort` pinned exactly?
9. Who verifies the Silero VAD licence (MIT per repo versus the CC BY-NC badge) before adoption?
10. Confirm the headline latency goal (p50 under 800 ms) and the barge-in budget.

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
- tokio licence and version (not in the research).
- The whole proposed latency budget and the barge-in budget in section 4: our own, unmeasured.
