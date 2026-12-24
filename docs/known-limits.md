# Known limits

Limits a release ships with, for its release notes. The release step copies the
section of the release it builds into the changelog and the release
description. Smaller limits that no milestone covers are in
[enhancements.md](enhancements.md).

**Before the next release:** `voco-stt-wenet` is held back. Either both checks in
[stt-wenet.md](stt-wenet.md#temporary-and-held-back-from-releases) are done, or
the crate is taken out of `gpullela/dev` first. This is not a limit of a release,
so do not copy it; remove this note with whichever of the two is done.

## Known limits for 0.2.0

- **VAD training data is undocumented.** 0.2.0 detects speech with the
  `earshot` 2.0.0 backend, whose weights do not say what data they were trained
  on. GP decided on 2026-12-15 to ship on it, with this stated in the release
  notes, until our own VAD replaces it. The path to that is
  [enhancement 4B](enhancements.md#4b-an-open-vad-model-trained-on-data-we-disclose):
  an open model trained on datasets we disclose.
- **The VAD scores loud white noise as speech for a moment.** earshot scores
  white noise at amplitude 0.1 (a linear fraction of full scale) as speech for
  about 144 ms ([earshot issue #9](https://github.com/pykeio/earshot/issues/9)),
  so a burst of hiss can start a short false turn. The M4 acceptance test for
  this case, `earshot_reports_no_speech_in_the_hiss_clip` in
  `crates/voco-vad/tests/acceptance.rs`, is `#[ignore]`d with that reason until
  earshot is improved or replaced; see [ADR 0023](adr/0023-vad-test-allows-a-later-stop.md).
- **The `cpal` device backend is not yet validated on hardware.** `CpalDevice`
  sits behind the `cpal` feature, off by default, and is experimental. M3's
  acceptance check ("loopback recording shows no underruns over 10 minutes;
  counter matches samples played within one buffer") passes on the fake device
  only. The check on real devices is deferred to a validation day (GP,
  2026-12-15). It is not done yet and no date is set; its steps are in
  [manual-validation.md](manual-validation.md).
  `CpalInput`, a microphone alone, was added after 0.2.0 and has the same
  limit. The [microphone test](mic-test.md) will be its first run on hardware.
- **A `Cancel` sent as input to a Mid can be missed for one event.** From a
  busy tokio task, one more text delta can follow it. A `CancelToken` is not
  affected.
  [Details](enhancements.md#a-queued-cancel-input-can-be-missed-for-one-event).
- **The Mid crates do not read every valid SSE stream.** A byte order
  mark right before the first `data:` line loses that line, and lines ending in a
  bare CR end in an error.
  No real API is known to send either.
  [Details](enhancements.md#sse-parsing-skips-a-byte-order-mark-and-lone-carriage-returns).
- **Speculation needs `stt_event` and `end_of_turn`.** Sending `SpeechStarted`
  or `EndOfTurn` through `Conversation::handle` while a speculation runs can
  promote a cancelled answer or make the next turn fail.
  [Details](enhancements.md#direct-turn-signals-leave-a-running-speculation-behind).
- **`LatencyTracer` expects turns in id order.** A turn first recorded out of
  order can bring back an evicted one.
  [Details](enhancements.md#latencytracer-can-bring-back-an-evicted-turn).
- **An MCP turn ends silently on an out-of-order event.** A backend that repeats
  or reorders seq numbers loses the rest of its reply.
  [Details](enhancements.md#an-out-of-order-event-ends-an-mcp-turn-silently).
- **AG-UI needs late events filtered.** A late event of a turn cancelled before
  it was started or had any event can displace a newer open run.
  [Details](enhancements.md#ag-ui-ending-a-turn-with-no-events-does-not-close-it).
- **MCP session memory grows with the conversation.** Every event is kept, about
  7 KiB a turn with the fakes.
  [Details](enhancements.md#an-mcp-session-keeps-every-event).
- **Double talk is unmeasured with the `sonora` echo canceller.** Speech over
  the agent may be attenuated.
  [Details](enhancements.md#double-talk-with-the-sonora-backend-is-unmeasured).
- **Speculative TTS is not routed by `Conversation`.** Use `Speculator`
  directly for it.
  [Details](enhancements.md#speculative-tts-is-not-routed-by-conversation).
- **The Mid crates take history and tools only as a fixed snapshot.** A new
  turn's history needs a rebuilt Mid.
  [Details](enhancements.md#the-mid-crates-take-tools-only-as-a-fixed-snapshot).
- **The WebSocket adapter and host have no TLS.** Only `ws://` works.
- **The adapter wire format is provisional.**
- **`read_flac` in `voco-testdata` trusts the frames.** A crafted or damaged
  FLAC file can return `Ok` with interleaved or out-of-range samples, or make
  it allocate far more than the file's size.
  [Frames](enhancements.md#read_flac-trusts-the-frames-of-a-flac-stream),
  [allocation](enhancements.md#read_flac-decodes-everything-before-checking-the-sample-count).
- **Real-data clips are for tests.** They are downloaded when needed and not
  redistributed with the repository or the crates.

## Known limits for 0.1.0

- **VAD training data is undocumented.** 0.1.0 detects speech with the
  `earshot` 2.0.0 backend, whose weights do not say what data they were trained
  on. GP decided on 2026-12-15 to ship on it, with this stated in the release
  notes, until our own VAD replaces it. The path to that is
  [enhancement 4B](enhancements.md#4b-an-open-vad-model-trained-on-data-we-disclose):
  an open model trained on datasets we disclose.
- **The VAD scores loud white noise as speech for a moment.** earshot scores
  white noise at amplitude 0.1 (a linear fraction of full scale) as speech for
  about 144 ms ([earshot issue #9](https://github.com/pykeio/earshot/issues/9)),
  so a burst of hiss can start a short false turn. The M4 acceptance test for
  this case, `earshot_reports_no_speech_in_the_hiss_clip` in
  `crates/voco-vad/tests/acceptance.rs`, is `#[ignore]`d with that reason until
  earshot is improved or replaced; see [ADR 0023](adr/0023-vad-test-allows-a-later-stop.md).
- **The `cpal` device backend is not yet validated on hardware.** `CpalDevice`
  sits behind the `cpal` feature, off by default, and is experimental. M3's
  acceptance check ("loopback recording shows no underruns over 10 minutes;
  counter matches samples played within one buffer") passes on the fake device
  only. The check on real devices is deferred to a validation day (GP,
  2026-12-15), proposed for 2026-12-22; its steps are in
  [manual-validation.md](manual-validation.md).
