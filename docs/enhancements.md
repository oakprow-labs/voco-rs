# Possible enhancements

Limits we know about and improvements that no milestone covers yet. An item
becomes work only when [plan.md](plan.md) has a milestone for it. Each entry
gives the limit, when it would matter, the options with the recommended one
first, and where it came from. Remove an entry when a milestone takes it up.

## Public API

### No lint keeps the public API documented

**Limit.** Every public item of the library crates now has rustdoc: on
`gpullela/dev` at ec31c4e, `RUSTFLAGS="-W missing_docs" cargo check --workspace --lib --bins`
reports only the crate doc of the `voco-mcp` binary (`main.rs`), which is not
public API. The `cpal` feature was not part of that check. No `missing_docs`
lint is set, so a new public item without a `///` comment passes CI.

**When it matters.** As soon as a PR adds public API, and before any crate is
published.

**Options.** Turn on `missing_docs = "warn"` under `[workspace.lints.rust]`,
so `clippy -D warnings` in CI rejects undocumented public items (recommended;
`[workspace.lints]` is protected, so it needs GP's OK); or a per-crate
`#![warn(missing_docs)]` in each library crate's `lib.rs`; or keep checking by
hand with the one-off command above.

**Source.** 0.1.0 freeze stress test (docs against code shard). The rustdoc
gaps were closed by #68 to #73 and #76 to #78.

## Turn handling

### Gain ducking instead of pausing

**Limit.** Speech over the agent pauses playback (M8); the spec also allows
ducking, lowering the volume while the overlap is classified. In
`FullDuplexEngine` the pause lasts from the moment the sound is confirmed until
its transcript is complete, about 380 ms after it ends: 320 ms until the
detector reports the end, then the speech-to-text stage. A backchannel of 0.5 to
0.9 s should silence the agent for 0.8 to 1.2 s. That is an estimate, not a
measurement with real speech.

**When it matters.** When pauses on coughs and backchannels sound choppy in
user tests.

**Options.** Add a gain to `PlaybackBuffer` and a duck action, and decide
whether audio played while ducked counts as heard (recommended only after
user tests); keep pausing (current).

**Source.** [api-m8.md](api-m8.md), "Duck"; spec section 3.6 step 1.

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

### Direct turn signals leave a running speculation behind

**Limit.** `Conversation::handle` accepts turn signals while a speculation is
running without telling the `Speculator`. `handle(SpeechStarted)` returns
`Cancel(Spec)`, but the next `end_of_turn` can still promote that cancelled
speculation and hand its buffered text to TTS. After `handle(EndOfTurn)`, the
next turn's `SpeechStarted` through `stt_event` returns `InvalidTransition`,
and the step that carries `StartTurn` is lost. The `stt_event` and
`end_of_turn` route is correct.

**When it matters.** For a caller that uses speculation and drives these two
signals through `handle`.

**Options.** Make `handle` abandon the speculation on either signal
(recommended: no signature change); refuse the two signals while speculating;
document `stt_event` and `end_of_turn` as the only routes.

**Source.** 0.2.0 freeze checks; `crates/voco-core/src/duplex.rs`.

### `LatencyTracer` can bring back an evicted turn

**Limit.** The tracer remembers the last evicted turn id, not the largest. If
turns are first recorded out of id order, an evicted turn can be recreated as a
partial trace, pushing out a live one, where `record` should return
`TurnEvicted`.

**When it matters.** Only for a caller that records turns for the first time
out of id order.

**Options.** Keep the larger of the old and new evicted ids (recommended: one
line); document that first records must come in id order.

**Source.** 0.2.0 freeze checks; `crates/voco-core/src/latency.rs`.

### Speculation counters are not saturating

**Limit.** `SpeculationStats` adds backend token counts and caller durations
without overflow checks of its own: absurd values panic, or wrap the token
count in a build without overflow checks.

**When it matters.** Only with a backend that reports token counts near
`u64::MAX`, or durations near `Duration::MAX`.

**Options.** Use saturating additions (recommended); leave them.

**Source.** 0.2.0 freeze checks; `crates/voco-core/src/speculation.rs`.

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

**When it matters.** Now that the real clips are pinned (M4b): before the
defaults are relied on for real speech.

**Options.** Tune them against the clip set (recommended).

**Source.** [api-m4.md](api-m4.md), "Config".

### No end-to-end allocation count on the callbacks

**Limit.** The callbacks split input into `buffer_frames` chunks and resample into buffers reserved at `start`, and tests check that those buffers never move or grow. No test counts allocations on the callbacks themselves, so a new allocation elsewhere in the callback path (a temporary `Vec`, a clone) would pass. A counting `#[global_allocator]` needs `unsafe impl GlobalAlloc`, which the workspace's `unsafe_code = "forbid"` refuses in voco-audio's tests.

**When it matters.** When the callback code changes, and before a release claims allocation-free callbacks.

**Options.** Give voco-audio its own lint table with `unsafe_code = "deny"`, allowed only in a `tests/no_alloc.rs` test binary (recommended; a draft test is on branch `work/m3-rt-alloc-count`, not yet compiled in the repo under the current lints). Alternatively, a test-only workspace crate holding the allocator, which keeps voco-audio at `forbid`. Both change lint rules and wait on GP.

**Source.** [PR #39](https://github.com/oakprow-labs/voco-rs/pull/39); `crates/voco-audio/src/engine.rs`.

### An underrun right after a flush may go uncounted

**Limit.** If a flush overlaps a render, `starving` can stay set, so the next short render is not counted as a new underrun episode. The played and dropped counts stay exact.

**When it matters.** Only for underrun statistics around a barge-in.

**Options.** Accept it (recommended). Alternatively, have `flush` reset the episode flag with a generation counter the consumer checks.

**Source.** [PR #11](https://github.com/oakprow-labs/voco-rs/pull/11); [api-m3.md](api-m3.md).

### The counter can lead the speaker by a full buffer

**Limit.** The played-frame counter leads what the speaker has emitted by up
to one device buffer, inclusive: right after a tick fires, the lead is
exactly `buffer_frames`. The M3 note said "less than one device buffer", and
the test `the_counter_leads_the_speaker_by_less_than_one_buffer` keeps that
name while it asserts `<=`. M3's acceptance check ("within one buffer") and
the loopback tests use `<=`, so the behaviour is as intended.

**When it matters.** Only to a reader who takes the old wording or the test
name as `<`.

**Options.** Rename the test to say "at most one buffer" (recommended; the
note now says "up to one device buffer"); leave the name.

**Source.** 0.1.0 freeze stress test (audio engine shard);
[api-m3.md](api-m3.md), "Counter"; `crates/voco-audio/tests/engine.rs`.

### 4B: an open VAD model trained on data we disclose

**Limit.** The `earshot` backend's weights don't say what data they were trained on. The research found no ready-made detector that passes the licence rule with permissive code, permissive weights, and training data that is both documented and permissively licensed. Silero, MarbleNet, pyannote and SpeechBrain each use, or may use, non-commercial, share-alike, research-only or paid data, or name none. FireRedVAD and earshot don't name theirs.

**When it matters.** When anyone needs to know what the detector learned from, for commercial use, audits or reproducibility. It is also the open question in M4's acceptance check.

**Options.**
1. Train our own small open model, made in the USA, on datasets we fully disclose and have licence-checked (recommended). The data would be LibriSpeech and AMI (CC BY 4.0), LJSpeech (public domain) and the noise recordings of MUSAN. Not MUSAN's music: [its page](https://www.openslr.org/17/) says CC BY 4.0 for the whole corpus, but the `LICENSE` files of the music folders in the archive give a licence for each track, and some are CC BY-SA, as in `musan/music/fma/LICENSE`, or CC BY-ND, as in `musan/music/jamendo/LICENSE`. The model would be a MarbleNet-style network written in PyTorch (BSD-3) and trained from scratch, with NeMo's config (Apache-2.0) as the reference recipe and no NVIDIA checkpoints. Labels would come from our own forced alignment: the Montreal Forced Aligner is MIT, and its English model and dictionary are CC BY 4.0. Its acoustic model's own training corpora are not yet checked, and energy-based labels are the fallback. The model would run in `tract` or `ort`. The weights' licence is GP's call (the code is now under the Apache License 2.0); they would ship with a model card naming every dataset and a NOTICE for attribution. The owner would do the training.
2. Use FireRedVAD (Apache-2.0 code and weights), whose training data is undocumented.
3. Keep earshot.

Not a milestone yet: it waits on the owner's decision.

**Source.** Licence checks of 2026-12-15: https://huggingface.co/FireRedTeam/FireRedVAD, https://huggingface.co/nvidia/Frame_VAD_Multilingual_MarbleNet_v2.0, https://github.com/snakers4/silero-vad/wiki/FAQ, https://raw.githubusercontent.com/NVIDIA/NeMo/main/LICENSE, https://raw.githubusercontent.com/MontrealCorpusTools/Montreal-Forced-Aligner/main/LICENSE, https://mfa-models.readthedocs.io/en/latest/acoustic/English/English%20MFA%20acoustic%20model%20v3_0_0.html, https://github.com/sonos/tract.

## Speech-to-text

### The microphone test does not see gaps, or distortion of one channel

**Limit.** `CpalInput`, which the [microphone test](mic-test.md) uses, does not
report errors of a running stream. A moment of sound that the system drops shows
only as a wrong word. A microphone that is unplugged, or stopped because another
program changed its rate, shows only when a recording stays empty. The channels
are averaged before the test looks at them, so a voice that is distorted on one of
two channels looks like a clean one at half the level.

**When it matters.** If the test finds many wrong words on a busy computer, or
with an audio interface that has the voice on one channel only. The program and
the guide warn about the second.

**Options.** Count the errors as `CpalDevice::stream_errors` does, have `CpalInput`
keep the highest sample of any channel, and show both after the line
(recommended, once someone has seen it happen); leave it.

**Source.** The microphone test pull request.

### The microphone test cannot tell whether a folder is synced

**Limit.** With `--save`, the [microphone test](mic-test.md) refuses a folder
inside a git work tree, but not one that iCloud, Dropbox or a backup copies. It
also does not see a work tree whose repository is elsewhere, as with
`git --work-tree`. The program and the guide warn about synced folders in words.

**When it matters.** When someone saves recordings of a voice to Desktop or
Documents on a Mac that keeps those in iCloud.

**Options.** Leave it, since the guide's own command names a folder outside of
Desktop and Documents (recommended); refuse the folders that are known to be
synced, a list that would never be complete.

**Source.** The pull request that lets the microphone test save its recordings.

### WeNet: many errors in noise

**Limit.** The model of `voco-stt-wenet` was trained on read speech without
added noise. On 50 LibriSpeech test-clean clips it got 4.9% of the words
wrong; with white noise mixed in it was 9.9% at 15 dB and 58% at 5 dB.
Conversational and accented speech and real microphones are not measured. It
knows only English and writes neither punctuation nor capitals.

**When it matters.** In a room with a fan, traffic or other voices.

**Options.** The owner tries it with a real microphone first, which a release
waits for anyway ([stt-wenet.md](stt-wenet.md#temporary-and-held-back-from-releases)),
then change the model if that is poor (recommended); a streaming Zipformer got
4.5% and 12% wrong in the same noise, but music under share-alike terms was in
its training data, so it needs the owner's decision; clean the audio before the
model.

**Source.** The WeNet speech-to-text pull requests.

### WeNet: an invented word at the end

**Limit.** The model sometimes makes up a short word, such as "but" or "again",
in the silence after the speech. `voco-stt-wenet` adds 320 ms of silence at the
end, because without it the last word is often lost. In 400 runs over 50
LibriSpeech clips, each cut at the end of its speech, 13 ended in an invented
word and none lost a word for want of silence. With only as much silence as
fills the last chunk, 4 ended in an invented word and 41 missed the last word;
9 still miss it with 320 ms, as they do with 480 ms.

**When it matters.** When the last word decides something, as in a command.

**Options.** Keep 320 ms (recommended: a lost word is worse, and there are fewer
errors in all); 200 ms, with 8 invented words but 11 missed ones; drop a last
word that the model is unsure of, which needs a measured limit.

**Source.** The WeNet speech-to-text pull requests.

### WeNet: the times of a final are late

**Limit.** `start_ms` and `end_ms` of a `Final` are when the model gave its first and
its last piece of text, not when the sound was heard. On 50 LibriSpeech clips the
start was mostly 200 to 640 ms late, and about 300 ms in the middle case; how much
depends on where the sound is taken to begin. Neither is later than the end of the
audio, so a short word at the very end can start and end at the same time.

**When it matters.** For a caller that cuts audio or places captions by these times.
The engines do not use them.

**Options.** Take the times of the voice activity detector (recommended, no change);
subtract a typical delay, which still leaves an error of some 0.3 s.

**Source.** Stress test before the release after 0.2.0;
`crates/voco-stt-wenet/src/run.rs`.

### WeNet: partials come every 640 ms

**Limit.** The run sends text after each chunk of 640 ms, so a word can show
up more than half a second after it was said. The final is not affected.

**When it matters.** For live captions, and for speculative replies, which
start from a partial that stays the same.

**Options.** Keep it (recommended until someone needs faster partials); chunks
of 320 ms, which the same model file allows, at 5.4% of words wrong and twice
the computing time.

**Source.** The WeNet speech-to-text pull requests.

### WeNet: the caller has to end each utterance

**Limit.** [`Stt::run`](../crates/voco-core/src/types.rs) has no message for
the end of an utterance, so the end of the audio stream is that message and
every utterance is a run of its own.

**When it matters.** For a caller that wants one run over a whole call.

**Options.** Keep one run per utterance, as the half-duplex engine does it
(recommended); add an input message for the end of speech to the trait, which
changes `voco-core` and every backend.

**Source.** The WeNet speech-to-text pull requests.

### `rten` runs the WeNet model without its optimiser

**Limit.** The ONNX file gives three lengths that differ the same name, and
`rten` 0.28.0 takes them for equal when it optimises, so the model is loaded
with that turned off. No clear cost in speed was measured.

**When it matters.** When a new version of `rten` makes optimising worth more.

**Options.** Run the test `the_optimiser_still_breaks_the_model` with each new
version and turn optimising on once it fails (recommended); report the case to
`rten`.

**Source.** The WeNet speech-to-text pull requests.

## Echo cancellation

### Double talk with the sonora backend is unmeasured

**Limit.** `SonoraAec` is tested on echo-only input and on near-end-only input. With a synthetic near-end voice (a 1 kHz tone, or low-passed noise with a 4 Hz envelope) over the echo, the output was 4 to 7 dB quieter than the voice and did not follow it closely, so barge-in speech that overlaps the agent's voice may be attenuated. Synthetic signals may not represent speech, so this is a measurement gap, not a verdict.

**When it matters.** Before the backend is the default for speaker use: attenuated user speech delays the VAD and the barge-in decision.

**Options.** Add double-talk cases to the M4a real-data run, with LibriSpeech or MUSAN near-end speech and LJSpeech as the far end, and report near-end level and echo return loss (recommended); try `EchoCanceller3Config` tuning through `sonora` (a larger public surface); switch to `webrtc-audio-processing` where a C++ build is allowed.

**Source.** M7 part 2 PR; `crates/voco-aec/tests/sonora.rs`; [api-m7.md](api-m7.md), "Part 2".

### The agent can hear itself if speaker and microphone have two clocks

**Limit.** Two devices never count time equally fast, so the echo keeps moving
against what was played. Nothing corrects for that. With three kinds of noise, the
echo that `SonoraAec` left was 43 to 51 dB down on one clock, 19 to 39 dB at a
difference of 50 ppm (50 millionths), 15 to 35 dB at 100 ppm and 0.5 to 12 dB at
500 ppm. In 40 minutes of simulated talk through `FullDuplexEngine`, with four
voices, about 144 replies and nobody speaking over them, the agent cut off this
many of its own replies:

| Difference | Replies cut off |
|---|---|
| none | 2, both in the first seconds, while the canceller adapts |
| 20 ppm | 3 |
| 50 ppm | 13 one way, 17 the other |
| 100 ppm | 66 |

The simulated microphone had noise at -60 dBFS. With noise at -50 dBFS it was 3 again
at 20 ppm, and fewer in the other rows.

**When it matters.** With the speakers of a computer and a USB microphone, or any
other two devices. `CpalDevice` opens the system's default output and input, which
can be two. How far apart real pairs are has not been measured here;
[a paper on the problem](https://arxiv.org/html/2507.05399v1) simulates up to
150 ppm.

**Options.** Work out the difference from how much audio each side delivers over
time, and resample one side before the canceller (recommended, not tried yet); until
then use one device for both, or headphones with `PassthroughAec`, as the docs of
`SonoraAec` say. The `has_clock_drift` setting of `sonora` is not enough: it changed
nothing at 50 and 100 ppm.

**Source.** Stress test before the release after 0.2.0;
`crates/voco-engine/src/microphone.rs`.

### `SonoraAec` does not find a delay over 500 ms

**Limit.** The canceller removes an echo that comes about 3 to 508 ms after the
sound was played. An earlier or later one stays in, and no error says so. In a
simulated talk with a delay of 510 ms, the agent cut itself off about every 3 s.

**When it matters.** With speakers that add much delay of their own, as some
wireless ones may. Real devices add at least their buffers, so the lower end should
not matter.

**Options.** Raise `delay.num_filters` in `sonora`'s `EchoCanceller3Config` from 5
(recommended, once someone has such speakers): with 10, delays up to 987 ms were
found, at a cost in CPU time that was not measured; headphones with
`PassthroughAec`.

**Source.** Stress test before the release after 0.2.0;
`crates/voco-aec/src/sonora.rs`.

## Test data

### No VCTK clip

**Limit.** The bundled manifest has a LibriTTS clip (fetched as one member of
OpenSLR's `test-clean.tar.gz` by a prefix range request) but no VCTK clip, so
nothing in the test data covers VCTK's speakers. VCTK
0.92 is one 11.7 GB zip on Edinburgh DataShare, and DataShare's data and
metadata policy says "Full items must not be harvested by robots except
transiently for full-text indexing or citation analysis."
(https://library.ed.ac.uk/research-support/research-data-service/after/data-repository/service-policies/data-metadata-policy),
so a test tool fetching a zip member from it, even by byte range, is not used.
The Hugging Face copies found are parquet, resampled or cut.

**When it matters.** When a test needs VCTK's speakers or accents (TTS and
multi-speaker tests, M7 and M9). LibriTTS covers multi-speaker 24 kHz
speech meanwhile.

**Options.**

- Keep LibriTTS only (recommended until a test needs VCTK).
- Host our own cuts of a few VCTK files, with the CC BY 4.0 attribution (needs
  GP's OK for a new repository or account).
- Ask DataShare whether a test tool fetching a few members by range is
  acceptable, and use the zip's central directory then.

**Source.** M4b pull requests #26, #27 and #29; the LibriTTS PR; VCTK zip probed
2026-12-15 (https://datashare.ed.ac.uk/bitstream/handle/10283/3443/VCTK-Corpus-0.92.zip).

### `read_flac` trusts the frames of a FLAC stream

**Limit.** `read_flac` checks only the stream info for 16-bit mono. A frame
with more channels or another sample size is decoded anyway, and a fixed or LPC
subframe can predict past 16 bits, so it returns `Ok` with interleaved samples
or values outside `-1.0..=1.0`, against its documentation.

**When it matters.** Only for a crafted or damaged file. The bundled clips are
pinned by SHA-256, but `voco talk --in` reads any file the user names.

**Options.** Check each frame's channels and sample size, and each sample's
range, and return `InvalidFlac` (recommended); narrow the documentation to
trusted files.

**Source.** 0.2.0 freeze checks; `crates/voco-testdata/src/flac.rs`.

### `read_flac` decodes everything before checking the sample count

**Limit.** The whole stream is decoded before its length is compared with the
stream info, so a small file of constant subframes allocates far more than its
size before the error (about 260 MB of memory for 13 KB), and with no promised
count there is no bound.

**When it matters.** Only if the reader is given untrusted files. `voco talk --in`
reads any file the user names.

**Options.** Stop as soon as the decoded count passes the promised total, and
set a fixed cap when none is promised (recommended); leave it for trusted files.

**Source.** 0.2.0 freeze checks; `crates/voco-testdata/src/flac.rs`.

### `write_wav` writes a short header past 4 GiB of data

**Limit.** `write_wav` returns `Vec<u8>` with no error path. For audio of more
than about 2.1 billion samples (over 37 hours at 16 kHz), the data length does
not fit the header's `u32`, so the header claims less than is written and
`read_wav` returns a shorter clip with no error.

**When it matters.** Only for audio far longer than any test clip.

**Options.** Make `write_wav` return a `Result` and refuse such audio
(recommended when its signature next changes; a breaking change while
unpublished is cheap); document the limit and leave it.

**Source.** 0.1.0 freeze stress test (WAV and FLAC shard);
`crates/voco-testdata/src/audio.rs`.

### A mistyped address can still show a user name, a password or a key

**Limit.** `HttpFetcher` cannot tell some mistyped addresses from correct ones, and shows them:

- a user name or a key typed where the server name belongs, as in `http://name#password`, which
  shows `name`;
- a user name and a password of digits, as in `http://name:1234`, which reads as a server and a
  port. Over `https`, or to this host, what follows is shown too, so
  `https://name:12/rest-of-password.hub.test` is shown whole;
- over `https`, or to this host, a password after a slash with the `@` missing, as in
  `https://name/password.hub.test` and `https://na/me:password.hub.test/a`, which are shown
  whole;
- over `https`, or to this host, a key whose `@` is missing, as in `https://key.hub.test/a`,
  or a token whose `?` or `#` is mistyped, as in `https://hub.test/a/token=abc`. Both are
  shown whole.

The other crates that hide secrets in addresses (the two Mid crates, `voco-adapter` and
`voco-cli`) still hide only what stands before an `@` and after a `?`, so
`http://name:password.hub.test` and what follows a `#` are shown there.

**When it matters.** When the `@`, `?` or `#` before or after a secret is left out or mistyped
and the log or the error is shared.

**Options.** Move the rule of `HttpFetcher` into the shared `hidden.rs`, so that all five crates
follow it (recommended); keep it.

**Source.** The PR that hid such addresses in `HttpFetcher`, 2026-12-26.

### Retry-After in the obsolete date forms

**Limit.** `HttpFetcher` reads `Retry-After` as delay-seconds or as an IMF-fixdate. The obsolete RFC 850 and asctime forms are not read and fall back to the doubling delay. The weekday name is not checked against the date. RFC 9110 section 5.6.7 says a recipient "MUST accept all three HTTP-date formats".

**When it matters.** If a host we fetch from sends an obsolete form. We then wait the doubling delay instead of the host's time, which is safe but may retry early or late.

**Options.** Parse both obsolete forms in `crates/voco-testdata/src/http.rs`, about forty more lines (recommended if such a host appears); leave them on the fallback.

**Source.** PR #85.

## Latency benchmark: text Mids only

**Limit.** `run_benchmark` replays scripted turns through the fake backends
with scripted stage delays and refuses speech-to-speech Mids
(`Error::Unsupported`): their first output is audio, so the Mid and TTS rows
need their own definition. The hardware label is no longer open:
`BenchmarkOptions::hardware` is carried onto `BenchmarkRun::hardware`.

**When it matters.** For the M9 acceptance check on a speech-to-speech Mid,
which reports p50 and p90 with and without speculation over the same recorded
conversations.

**Options.**

- Define the rows for a speech-to-speech Mid (first audio out in place of the
  first text token and TTS audio) when such a backend lands (recommended).
- Keep refusing them and time speech-to-speech outside the benchmark.

**Source.** [api-m9.md](api-m9.md), "Open points"; M9 part 1 pull request;
the speculation label came with M8b part 2; the hardware label with the M9
hardware-label follow-up.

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

### `Reframer` refuses frames over 192000 samples

**Limit.** `Reframer::new` refuses a `frame_len` over `Reframer::MAX_FRAME_LEN`
(192000) with `AecError::InvalidConfig`, so that a huge length is an error
rather than a capacity-overflow panic or an allocation abort. The documented
frames are 10 ms (160 samples at 16 kHz, 480 at 48 kHz) and the largest
documented device buffer is 1024 frames; 192000 is 400 times the largest frame
(4 s at 48 kHz). The headroom is the author's own choice; no source names it.

**When it matters.** Only for a backend that wants frames longer than 4 s at
48 kHz, or 1 s at 192 kHz.

**Options.** Keep the fixed bound and raise it when a backend needs more
(recommended: a one-line change to the constant); derive the bound from the
sample rate, which `Reframer` does not take; use `try_reserve_exact` with no
bound, which still lets an overcommitted allocation fail later on the zero-fill.

**Source.** 0.1.0 freeze stress test (aec shard); `crates/voco-aec/src/reframe.rs`;
[api-m7.md](api-m7.md), "Follow-up: reframing into the backend's fixed frames".

### Every gap makes the echo canceller start again

**Limit.** `FullDuplexEngine` resets its echo canceller after lost audio and after
every frame the canceller refuses, a single one included. Until the canceller has
adapted again, some echo gets through. On a synthetic echo `SonoraAec` took it
down by 31 dB over the first second after a reset, against 45 dB later.

**When it matters.** During a reply: the agent may then hear itself, and pause or
stop. With a sound card or a voice that now and then gives a sample that is not a
number, it happens each time.

**Options.** Keep the canceller, and give both sides silence for as long as the gap
lasted, so that they stay in step (recommended, if gaps turn out to be common on
real devices; the engine then has to know the length of a gap on each side);
accept it.

**Source.** The pull request of the full-duplex engine's first part;
[api-m7.md](api-m7.md), "Part 3".

### The echo canceller is chosen when the program is built

**Limit.** `FullDuplexEngine` has the canceller's type in its own, so an engine
with `PassthroughAec` and one with `SonoraAec` are two types.

**When it matters.** In a program that lets its user choose between headphones and
speakers.

**Options.** Implement `Aec` for a boxed `Aec` in `voco-aec` (recommended, with the
first such program; it only adds); the program wraps both in an enum of its own.

**Source.** The pull request of the full-duplex engine's first part.

### A backchannel the speech-to-text stage gets wrong ends the reply

**Limit.** `FullDuplexEngine` knows a backchannel by its words. WeNet wrote "and mi"
for "mm-hm" and "ye" for "yeah" in a trial, which are no listed backchannels, so
they would end the reply. It also invented a word in 13 of 400 runs over clean
speech, and one invented word is enough to make an interruption of a cough. The
engine's tests use scripted transcripts, so they do not show this.

**When it matters.** With WeNet, which is there for the time being, and with any
other stage that gets short words wrong.

**Options.** Measure it with recorded backchannels and coughs once the real
speech-to-text stage is chosen (recommended); add the usual mistakes of a stage to
`OverlapConfig::backchannels`; ask for a second word before a short sound counts as
an interruption, after which "stop" no longer stops the agent.

**Source.** The pull request that made the engine listen during replies; "WeNet: an
invented word at the end" above.

### Words taken back after an interruption leave a silence

**Limit.** An interruption cannot be undone. If the speech-to-text stage takes back
the words that caused it, the new turn ends without words. The agent says nothing,
and the rest of its reply is lost.

**When it matters.** With a stage whose partials change much. WeNet has invented words
at the end of its text.

**Options.** Measure how often it happens with the real speech-to-text stage first
(recommended); ask for the same words in two partials before they interrupt, which
delays every interruption; keep the reply until the new turn has a final.

**Source.** The pull request that made an interruption the next turn; "WeNet: an
invented word at the end" above.

### Some words over a reply are not heard

**Limit.** If the user speaks again before the transcript of their last sound over
the reply is there, the first sound is judged by the words known by then. If those
are an interruption, both sounds are the next turn. If there are none yet, or only a
backchannel, its run is dropped and the second is a new sound over the reply. The core
can count two such sounds as one; the engine does not use that. And if a sound still
goes on when it has been listened to for the longest time, 2.5 s, the agent talks on if
the speech-to-text stage has given no words by then, or if there are only backchannels
also in its final, for which it has another 500 ms. The rest is then not heard until
there is a pause in it.

**When it matters.** The first with a speech-to-text stage that takes longer to
finish than the detector takes to confirm a sound, 96 ms by default. WeNet took 55
to 75 ms. The second with a stage without partials, and when a voice in the background
is followed by the user's own without a pause. WeNet gives a partial for each 640 ms of
audio that adds text.

**Options.** Join the texts of both runs and judge them as one sound (recommended if
it is seen in practice; the wait for the first transcript then has to go on beside the
second sound); start a new run for a sound that goes on, once the reply has played for
a while; give the stage `overlap_stt_limit` after the audio has closed also without
words, which lets every endless noise hold the reply for 3 s instead of 2.5 s.

**Source.** The pull request that made the engine listen during replies, and the one
that made a short interruption the next turn.

### A long interruption may be cut within a word

**Limit.** The audio of a sound over the reply closes 2.5 s after the pause, wherever
the user is in their sentence. If it turns out to be an interruption only then, a second
speech-to-text run hears the rest. The word at the cut is split between the two, and
either may get it wrong.

**When it matters.** When the partials of the first 2.5 s have only backchannels and the
final has more, and when the user has spoken for longer than that while the transcript of
their last turn was on the way.

**Options.** Close the audio at the last pause between words before the cut
(recommended if it is seen in practice); give the second run some of the audio before
the cut as well and take out the words that both have; keep it.

**Source.** The pull request that made a short interruption the next turn.

### The first sound of a word may go to the turn before

**Limit.** Speech counts once the detector has confirmed it, 96 ms after it began by
default. If the hold of the user's turn ends in that time, the turn is over, and its
speech-to-text run has the beginning of the new speech. The next run gets only the rest,
whatever the pre-roll is. This is about `FullDuplexEngine`. It does not happen after a
turn that was only a short interruption, as no run gets audio during its hold.

**When it matters.** When the user goes on within the last 96 ms before the turn is over.
The first word of the next turn may then be wrong, and the turn before it may end in a
word that nobody said.

**Options.** Give the next run the latest audio of the turn before as well (recommended if
it is seen in practice; both runs then hear the same few milliseconds); wait until the
detector has decided about a sound that has begun before the turn is over, up to 96 ms
more; keep it.

**Source.** The pull request that made a short interruption the next turn.

### A pause in speech that waited is judged without its words

**Limit.** What the user says while the transcript of their last turn is on the way
reaches the speech-to-text stage all at once. If it becomes the next turn, the
end-of-turn rule sees its pauses before there are any words, so an unfinished
sentence gets the usual hold of 600 ms and not the longer one of 3 s. It may become
two turns.

**When it matters.** When the transcript takes so long that a pause of 600 ms fits
into the wait.

**Options.** Listen no faster than the user spoke once such a pause begins
(recommended if it is seen in practice; the next turn then starts later); judge the
pause again when the words are there; keep it.

**Source.** The pull request that made the engine listen during replies.

### Sentences that come faster than their transcripts are answered later and later

**Limit.** What the user says while the transcript of their last turn is on the way waits
for it. `stt_limit` bounds one such wait, but not their sum. If every sentence interrupts
and each transcript takes longer than the time from one sentence to the next, the audio
that waits grows without a limit, and no event tells of it. With a sentence of 1 s every
1.8 s and transcripts that take 2 s, the delay grew by 0.2 s with each sentence: to 5 s
after 12 sentences and to 190 s after half an hour. It goes down again once the user is
quiet for long enough. This is about `FullDuplexEngine`.

**When it matters.** With a speech-to-text stage that gives partials early but takes
longer to finish than the user takes from one sentence to the next, and a user who hardly
pauses. WeNet took 55 to 75 ms.

**Options.** Put a limit on the audio that waits, drop it beyond that and report
`EngineEvent::CaptureLost` (recommended if it is seen in practice; it goes in
`Session::capture` and `Microphone`); keep it.

**Source.** The stress test of the full-duplex engine; `crates/voco-engine/src/microphone.rs`.

### An interruption cuts the voice off without a fade

**Limit.** The reply stops between two samples when it pauses, and starts again the
same way. Spec 3.6 step 3 asks for a short fade when an interruption flushes the
audio. A cut in a loud vowel can click.

**When it matters.** On real speakers, where it has not been listened to yet.

**Options.** A fade of a few milliseconds in `PlaybackBuffer`, on pause and on resume
(recommended; it has to say whether the faded samples count as played); keep the cut.

**Source.** The pull request that made the engine listen during replies.

### The pause takes most of the time an interruption may take

**Limit.** The reply pauses when the detector has confirmed the sound, 30 to 98 ms
after it began with the settings measured so far, and the device then still plays
what it holds, about 30 ms. The spec allows 150 ms. The core counts the length of
the sound from the pause, so `min_speech_ms` is really that much longer.

**When it matters.** With a longer `min_speech` in `EndpointerConfig`, larger device
buffers, or Bluetooth.

**Options.** Measure it on real speakers before anything is changed (recommended;
`silent_after` of `EngineEvent::Overlap` tells the engine's part of it); pause at the
first voiced frame and resume if it was nothing, which makes the voice stutter at every
noise.

**Source.** The pull request that made the engine listen during replies; spec
section 4.

## Text-to-speech

### Phonon: a third quick interruption waits for the model

**Limit.** The model stops only between two steps, so the speech of a
cancelled run goes on computing for a while on its own thread. A new run starts
beside at most two such speeches (`OLD_SPEECHES` in `speeches.rs`); with three
of them left it waits until one has stopped. The count is per `PhononTts`, so
conversations that share one also share the wait. Runs that nobody has cancelled
are not limited: when many of them are cancelled together, all their speeches
compute until they stop.

**When it matters.** When someone interrupts several times within a second, or
when many conversations share one `PhononTts`.

**Options.** Keep it (recommended: without a bound, each interruption adds a
speech that slows down all the others); count per conversation, once a server
runs many of them on one model; ask the `ptts` authors for a way to stop within
a step.

**Source.** The Phonon run-loop pull request.

### Phonon: a cancel token wakes a waiting caller only after the current step

**Limit.** A `CancelToken` wakes nobody. A caller that polls again sees the
cancel at once. One that is already waiting for audio is woken by the run's
thread, which looks at the token every 5 ms while it waits but not while the
model computes a chunk.

**When it matters.** For a caller that cancels the token from one task, goes on
waiting in another, and needs the stream to end within a few milliseconds.

**Options.** Drop the stream or send `TtsInput::Cancel`, which both take effect
at once, the second [unless much text is
waiting](#phonon-a-cancel-behind-64-kib-of-waiting-text-waits) (recommended, no
change); give `CancelToken` a way to register a waker, which changes `voco-core`
and would serve every backend.

**Source.** The Phonon run-loop pull request.

### Phonon: a `Cancel` behind 64 KiB of waiting text waits

**Limit.** A run reads its input ahead only while less than 64 KiB of text waits to
be spoken (`TEXT_AHEAD` in `run.rs`). A `TtsInput::Cancel` that comes after that is
read once less is waiting, and until then the voice goes on. The `CancelToken` and
dropping the stream still end the run at once.

**When it matters.** For a caller that uses the stage directly, cancels through the
input and has sent about an hour of text ahead. `voco` and the engines cancel with
the token.

**Options.** Cancel with the `CancelToken` (works today, recommended); read ahead
without a limit, which would let an endless input use up the memory.

**Source.** Stress test before the release after 0.2.0;
`crates/voco-tts-phonon/src/run.rs`.

### Phonon: fast only when the program is built for AVX2

**Limit.** The model's kernels are chosen when the program is compiled, and a
library cannot set that flag for the program that uses it. A plain x86-64 build
speaks, but starts several times later; [tts-phonon.md](tts-phonon.md) has
measurements. `BUILT_WITHOUT_AVX2` lets a program warn about it.

**When it matters.** For every x86-64 program that is built without
`target-cpu=x86-64-v3`, above all on older or busy machines.

**Options.** Document the flag and build our own command-line program with it
(recommended); ask the authors of `xn`, the tensor crate under `ptts`, to
choose the kernels at run time, which would remove the limit.

**Source.** The Phonon model pull request; `src/quantized/k_quants.rs` in
[xn 0.2.16](https://docs.rs/crate/xn/0.2.16/source/src/quantized/k_quants.rs).

### Phonon: no times for words, so a phrase is heard as a whole

**Limit.** `ptts` does not say which audio belongs to which word. A phrase's
text counts as heard once its last sample has played, so a reply that is
interrupted within a phrase leaves that phrase out of the history, even if most
of it was heard.

**When it matters.** With long sentences: the model then does not know that the
user heard the start of one.

**Options.** Send short phrases (recommended, no change here); estimate times
from the length of the text, which would put text in the history that was
perhaps not heard; use word times if `ptts` gives them one day.

**Source.** The Phonon run-loop pull request; `phrase.rs`.

### Phonon: one voice

**Limit.** The backend speaks with the default voice of the model's repository
only.

**When it matters.** As soon as a product wants its own or a second voice.

**Options.** Add the voices of
[gradium/phonon-voices](https://huggingface.co/gradium/phonon-voices) as an
option (recommended, once their licence is clear: the repository is tagged
Apache-2.0 but holds no licence file and does not say who recorded them); let
the caller name a voice file of their own.

**Source.** The Phonon model pull request.

## Speculative generation

### Speculative TTS is not routed by `Conversation`

**Limit.** `Speculator` supports `speculative_tts` (private audio buffer,
released on promotion, dropped on discard), but `Conversation::with_speculation`
switches it off: the conversation does not route a private TTS request, and its
heard-text and history bookkeeping assume promoted text is first spoken at the end
of the turn. The buffer's overflow path regenerates the audio from text instead of
resuming from the buffered part.

**When it matters.** When a caller wants speculative TTS through `Conversation`,
or when a TTS request is so slow that a full buffer is common.

**Options.** Route the private TTS request and its audio through `Conversation`
and record the text sent to the private request as agent text at promotion
(recommended, once a real TTS backend exists); on a full buffer, keep the
buffered start and resume the new request from the text range it covers; leave
speculative TTS to direct `Speculator` users.

**Source.** [api-m8b.md](api-m8b.md), "Part 3: speculative TTS"; pull request #93.

### The Mid crates take tools only as a fixed snapshot

**Limit.** `voco-mid-openai-compat` and `voco-mid-anthropic` take the earlier
turns per request, as `MidInput::History`, but tools only from `tools(..)` on
their config. A `Mid` is built once, so its tools cannot change from turn to
turn. Up to 0.2.0 this was so for the history as well. `HalfDuplexEngine` and
`FullDuplexEngine` send the history; `Conversation` does not add it to the input
it returns, so another caller has to send it itself. The Anthropic crate does not
read `cache_read_input_tokens`, so the benefit of the breakpoint is not measured.

**When it matters.** When the tools on offer depend on the conversation. The
caller must then rebuild the Mid, which is cheap but drops the HTTP client.

**Options.** A `MidInput` variant that sets the tools for the turn (recommended,
once an engine runs tools); a shared handle the caller updates between turns.
Read the cache usage fields into `Usage` or a counter, then measure a hit on a
real request.

**Source.** [api-m8b.md](api-m8b.md); pull request #94 and the conversation
memory pull request.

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

## Streaming middles

### A queued `Cancel` input can be missed for one event

**Limit.** A Mid run checks its input for a waiting `MidInput::Cancel` without
blocking. When the input is a tokio channel and the consuming task has used up
tokio's cooperative budget, the check reads as empty, and one buffered text
delta, possibly with `Done`, is emitted after the cancel. A `CancelToken` is not
affected. Both Mid crates share this.

**When it matters.** For a caller that cancels only through the input, from a
busy task.

**Options.** Run the check under `tokio::task::coop::unconstrained`
(recommended, untried; it needs tokio's `rt` feature); cancel through the
`CancelToken` as well (works today).

**Source.** 0.2.0 freeze checks; `src/run.rs` in `voco-mid-anthropic` and
`voco-mid-openai-compat`.

### SSE parsing skips a byte order mark and lone carriage returns

**Limit.** The Mid crates do not strip a leading UTF-8 byte order mark, so a
stream whose first line is a `data:` line loses that line with no error. A stream whose lines
end in a bare CR is not split and ends in an error. The SSE specification
accepts both; [api-m5.md](api-m5.md) promises only CRLF and LF.

**When it matters.** With a server or proxy that sends either. No real API is
known to.

**Options.** Strip one leading mark and accept a lone CR as a line end
(recommended); strip the mark only.

**Source.** 0.2.0 freeze checks; `src/sse.rs` in both Mid crates.

### A reply that reached its length limit ends like a whole one

**Limit.** A model stops at a length limit, often in the middle of a sentence. The
server says so: `stop_reason` is `max_tokens` or `model_context_window_exceeded`, or
`finish_reason` is `length`. Both Mid crates then end the reply with a plain
`MidOutput::Done`. So the engines keep the cut-off text as the whole reply, the next
request repeats it to the model as such, and `voco` ends with exit code 0.

**When it matters.** With long replies: `AnthropicConfig::max_tokens` is 1024 unless
it is set, and a server can have a limit of its own. Also in a conversation that
fills the context window.

**Options.** A new field on `Usage`, which `Done` carries, that says how the reply
ended, passed on by the engines and shown by `voco` (recommended; it is new public
API and has to go into the wire format too, but `Usage` is `#[non_exhaustive]`, so it
breaks no caller); a new variant of `MidOutput` that comes before `Done`, which makes
two events of one end; `MidOutput::Error`, which needs no new API, but an engine then
drops the speech that has not been played, so the user hears less than now.

**Source.** The stress test before the release after 0.2.0; `Protocol::handle` in
`crates/voco-mid-anthropic/src/lib.rs` and `crates/voco-mid-openai-compat/src/lib.rs`.

## Agent integrations

### An out-of-order event ends an MCP turn silently

**Limit.** When the `TurnGate` refuses a repeated or late-seq event, `voco-mcp`
stops reading that stream instead of skipping the event. For a Mid stream the
later deltas and `done` are lost, and the session goes idle with no `done` and
no `error`. The TTS stream is handled the same way.

**When it matters.** With a Mid or TTS backend that breaks the rising-seq rule.
The built-in ones do not.

**Options.** Skip the refused event and keep reading while the session is still
responding (recommended); record an `error` event that gives the reason.

**Source.** 0.2.0 freeze checks; `crates/voco-mcp/src/session.rs`.

### AG-UI: ending a turn with no events does not close it

**Limit.** `AguiMapper::cancel_turn` and `finish_turn` do nothing for a turn
that was never started or given an event. A late event of that turn then opens a
run; if a newer run is open, it is cancelled and the newer turn's later events
are dropped.

**When it matters.** For a caller that passes a cancelled turn's late events to
the mapper without a `TurnGate`.

**Options.** Mark the turn closed on either call even when it was never open
(recommended); have callers filter with a `TurnGate` (works today).

**Source.** 0.2.0 freeze checks; `crates/voco-agui/src/mapper.rs`.

### An MCP session keeps every event

**Limit.** A `voco-mcp` session stores every event of every turn for as long as
it lives, about 7 KiB a turn with the fakes, and `stream_events` from cursor 0
returns all of them in one reply.

**When it matters.** For long conversations.

**Options.** Keep a bounded window and report a cursor that has fallen out of it
(recommended); trim events already read; cap the size of one reply, which does
not bound memory.

**Source.** 0.2.0 freeze checks; `crates/voco-mcp/src/session.rs`.

### An MCP session sends the Mid no history

**Limit.** A `voco-mcp` session starts each turn's Mid run with the user's text
alone, not with `MidInput::History`, so the Mid does not know the earlier turns.

**When it matters.** For any session of more than one turn with a Mid that does
not keep the conversation itself.

**Options.** Keep a `History` in the session and send it before the text
(recommended; how much of a cancelled reply counts as heard has to be decided);
leave it to the Mid.

**Source.** The conversation memory pull request;
`crates/voco-mcp/src/session.rs`.

### An MCP turn has no time limit

**Limit.** `voco-mcp` waits for the Mid and the TTS for as long as they take, and
the two Mid crates have no time limit of their own. With a model server that never
answers, or that sends no text, a session stays in the `responding` state with no
event until the client calls `cancel`.

**When it matters.** With a real model server. The `voco-mcp` binary uses the
fakes, which always answer.

**Options.** A limit on the wait for the next Mid event, set through
`ServerOptions`, that records an `error` event and ends the turn (recommended; the
engines have such a limit, `EngineOptions::mid_limit`); the same for the next TTS
event, once TTS errors can be recorded (see the next entry); leave it to the client,
which can call `cancel` (works today).

**Source.** The stress test before the next release;
`drive_mid` in `crates/voco-mcp/src/session.rs`.

### TTS errors are not recorded in MCP sessions

**Limit.** An `Err` from the TTS stream ends the turn without an event: the
M3b wire format has no TTS error variant.

**When it matters.** With a real TTS backend that can fail.

**Options.** Add `tts` `error{message}` to the wire format in its next version
(recommended); record it as a Mid error (rejected: wrong stage).

**Source.** M5a part 1.

### AG-UI carries no audio or user-message events

**Limit.** `voco-agui` maps text, tool calls, the run lifecycle, Stt
transcripts, partial and final (`CUSTOM` `voco.transcript`), playback progress
(`CUSTOM` `voco.playback`) and the heard text of an interrupted reply (`CUSTOM`
`voco.heard`). Audio frames and user messages are not mapped, and the AG-UI
message itself keeps the full generated text: a client has to apply
`voco.heard` to show what was played.

**When it matters.** A UI that plays audio from the AG-UI stream, or a client
that keeps its history from AG-UI messages only (M7, M8).

**Options.** User messages as `TEXT_MESSAGE_START` with `role` `user` from Stt
finals (recommended: additive); audio as `CUSTOM` events. A
`MESSAGES_SNAPSHOT` holding only the assistant message is not an option: it is
the complete history, so a client removes the messages missing from it.

**Source.** M5a part 2, [api-m5a.md](api-m5a.md), "Not mapped"; narrowed by
the M5a final-transcript, partials and playback, and heard-text follow-ups.

### AG-UI drops heard text once the run has closed

**Limit.** A run closes when Mid `done` and Tts `done` have both been seen,
which can be before playback ends. It also closes when an event of a later turn
arrives, such as a partial transcript of the user's barge-in. `AguiMapper::heard`
(like `playback`) emits nothing after that.

**When it matters.** A barge-in during playback, by a caller that passes Tts
`done` to the mapper as soon as synthesis ends, or that passes the barge-in's
transcripts before the interruption is settled (M7, M8).

**Options.** The caller passes Tts `done` when playback ends and holds a later
turn's events until it has called `heard` (works today, recommended); the mapper
takes an explicit end-of-playback call and holds the run open until then.

**Source.** The heard-text follow-up, [api-m5a.md](api-m5a.md).

### AG-UI events with an unknown `CUSTOM` name do not deserialise

**Limit.** `AguiEvent` reads only the `CUSTOM` names voco emits
(`voco.transcript`, `voco.playback`, `voco.heard`); any other name fails to deserialise, as an unknown
outcome does.

**When it matters.** A consumer that reads a stream mixing voco's events with
another producer's `CUSTOM` events through `AguiEvent`.

**Options.** An `Other { name, value }` variant of `CustomEvent` holding the
raw value (recommended: additive, since `CustomEvent` is `#[non_exhaustive]`,
but it needs `serde_json` in the library); keep rejecting unknown names and
let such consumers parse `CUSTOM` themselves.

**Source.** PR #47.

### AG-UI mapper forgets turns closed more than 1024 turns ago

**Limit.** `AguiMapper` remembers the 1024 most recently closed turns (oldest
evicted first), so its memory is bounded. A late event of a turn that closed
more than 1024 turns earlier is no longer dropped: it starts a run again.

**When it matters.** A caller that delivers an event more than 1024 turns late,
which the engine's ordering does not produce.

**Options.** Keep only the highest closed id, once every way of feeding the
mapper guarantees strictly increasing turn ids (`TurnId` has a public
constructor, so today any id can be passed); raise the bound.

**Source.** M5a part 2.

### AG-UI is not yet served

**Limit.** `voco-agui` is a library mapping; neither `voco-mcp` nor any other
crate serves AG-UI events to a client yet.

**When it matters.** For a UI to consume a voco session over AG-UI.

**Options.** An HTTP endpoint with server-sent events, AG-UI's common
transport (recommended, with the framework adapters); an `agui` format option
on the MCP `stream_events` tool.

**Source.** M5a part 2.

### Conversation does not own a speculation's cancel token

**Limit.** `Conversation` returns `Cancel(Spec(id))` for a discarded or
interrupted speculation, but holds no `CancelToken` for it: the caller must
stop that Mid stream and free it.

**When it matters.** In the async engine, where a forgotten cancel leaves a
Mid request running and billing tokens.

**Options.** Let the engine task own one `CancelToken` per speculation and
fire it on `Cancel(Spec)` (recommended, when the async engine lands); have
`Conversation` hold the tokens itself, which ties a synchronous state machine
to the runtime.

**Source.** M8b part 2 (PR #36).

### Benchmark speculation counts

**Limit.** The fakes take no time, so a speculation's whole output is read
when it starts: `wasted_tokens` counts every delta of a discarded
speculation, more than a real stream cut short would.

**When it matters.** When comparing `wasted_tokens` on a script where a
speculation is discarded.

**Options.** Pace the fake Mid's output with the clock and cut it at the
cancel (recommended, with real backends).

**Source.** M8b part 2 (PR #36), [api-m9.md](api-m9.md).

### Out-of-process adapter: the hello wait counts the caller's delay

**Limit.** The wait for the peer's hello is judged when the stream is polled. A
caller that polls once and then leaves the stream alone for longer than
`reply_timeout` gets a timeout, even if the hello came in time. Later messages
are not affected.

**When it matters.** For a caller that starts a run and is then busy elsewhere
for longer than `reply_timeout` (5 s by default).

**Options.** Poll the stream until its first event (works today); run the
handshake in its own task (recommended if a caller needs it; it changes how a
cancel and a dropped stream reach the child).

**Source.** 0.2.0 freeze checks; [PR #128](https://github.com/oakprow-labs/voco-rs/pull/128).

### Out-of-process adapter: a fresh child per run

**Limit.** `AdapterStt`, `AdapterTts` and `AdapterMid` launch a new child, or
open a new WebSocket connection, for every `run`, plus one at `start` to read
the capabilities. A child process that loads a model at start pays that load on
every run.

**When it matters.** For real STT, TTS and Mid backends behind the adapter whose
model load takes longer than a turn can wait, especially a TTS run per turn.

**Options.**

- Keep one child per adapter and run turns on it, with a session id in the
  wire format and a restart when the child dies (recommended; the WebSocket
  transport has no sessions yet: one connection is one run).
- Keep a pool of warm children that have done the handshake, started ahead of
  each run.

**Source.** [api-m9a.md](api-m9a.md), "Child per run"; M9a part 1.

### Out-of-process adapter: a Mid gets no history

**Limit.** The wire format has no message for `MidInput::History`, so
`AdapterMid` leaves it out. A Mid in a child process or behind a WebSocket gets
only the text to answer.

**When it matters.** From the second turn on, for a Mid that does not keep the
conversation itself. It cannot do so from its input alone: it is never told how
much of its reply was heard.

**Options.** A `history` message with the role, text and `interrupted` flag of
each entry (recommended; a change of the wire format, with a rule for one over
the 1 MiB line limit); the child keeps the turns itself.

**Source.** The conversation memory pull request;
`crates/voco-adapter/src/stages.rs`.

### Out-of-process adapter: a TTS cancel behind a full read-ahead queue waits

**Limit.** While a write to the TTS child is blocked, `AdapterTts` reads its
input ahead only until 64 KiB is queued. A `TtsInput::Cancel` that arrives
after that waits until the write finishes; the `CancelToken` still ends the
run at once. The queue can pass the cap by one item of any size, because an
item's size is known only after it is read.

**When it matters.** A caller that cancels through the input rather than the
token, while a child has stopped reading and the producer has already sent
64 KiB of text; or a producer that sends one very large delta.

**Options.** Cancel through the `CancelToken` (works today, recommended); a
separate cancel channel next to the input, which changes how `Tts::run` takes
a cancel in the core trait and so needs GP's approval.

**Source.** PR #49.

### Wire format: an event over the 1 MiB line limit cannot be sent

**Limit.** `voco_wire::Encoder` refuses an event whose line is over
`MAX_LINE_BYTES` (1 MiB), so the reader of `voco-adapter` never meets one it
rejects. The encoder does not split it: a split text delta would need seq
numbers the producer has already given to later events, and `TurnGate` admits
only a rising seq. A tool call, an error message or a transcript that long
cannot be split at all. `WireLog` turns the refusal into an
`Error::Unsupported` whose message names the length and the limit, and the
MCP session (`voco-mcp`) records a Mid `error` event in its place and ends
the turn.

**When it matters.** Only for a single event of about half a megabyte of
text or more (escaping can double it), far above per-token deltas.

**Options.**

- Producers keep deltas small, and the MCP session reports the refusal as
  a Mid error (recommended, cheap; done).
- A continuation field in wire v2, so a long text travels as several lines
  of one event.
- A higher limit on both sides, which moves the boundary without removing it.

**Source.** Freeze stress test of 0.1.0 (batch 2); [api-m3b-wire.md](api-m3b-wire.md).

### Out-of-process adapter: a closed stdin is noticed only at the next write

**Limit.** A child that closes its stdin but keeps its stdout open is
noticed when the parent next writes to it; from then on `reply_timeout`
bounds the run. An STT run with no further input, or a TTS run waiting for
the next delta, does not notice before that.

**When it matters.** A backend that stops reading by mistake while the
caller's input is quiet; the run then ends at the next input, or by cancel.

**Options.** Watch the pipe for closure (no portable way in tokio's child
pipes); leave it at the next write (recommended).

**Source.** Freeze stress test of 0.1.0 (batch 2).

### MCP server: a line that is not valid JSON gets no -32700 reply

**Limit.** JSON-RPC 2.0 asks for a parse error (-32700, null id) for a
malformed request. The MCP transport library drops a line that is not valid
JSON without replying, so `voco-mcp` sends nothing and the session goes on.
`tests/protocol.rs` pins that behaviour.

**When it matters.** A client that waits for the error to learn that its line
was bad; it times out instead.

**Options.** Put a line-validating reader and writer shim around the
transport in `McpServer::serve`, sharing the output stream with the library
(recommended when a client needs it; more than a small change); leave it
(the recommended default today).

**Source.** [PR #113](https://github.com/oakprow-labs/voco-rs/pull/113); the MCP and JSON-RPC 2.0 public specifications.

## Text chunking

### Text chunker: splits are rules over characters, abbreviations are English

**Limit.** `TextChunker` knows a short English abbreviation list, so "Sra.
López" splits after "Sra.". A sentence ending in "plan B." or "5 p.m." is
joined to the next. A number of up to three digits at the start of a line is
taken for a list marker, so a reply "5. Then we go." stays one phrase. Sentence
ends are known for the Latin, Chinese, Japanese, Arabic and Devanagari marks
only, not for those of Armenian, Ethiopic, Burmese or Khmer, and the Arabic
comma and semicolon do not end a clause. A hard cut at the maximum length, or
an idle tick, can divide a grapheme or a word. The maximum counts characters,
not the phonemes an engine limits.

**When it matters.** With non-English replies, with text that has no spaces
(Japanese or Chinese without punctuation), or if a TTS engine refuses a
phrase as too long.

**Options.** Set the abbreviation list per language with `with_abbreviations`
and lower `with_max_chars` (recommended, no code change); add the marks of more
scripts when one is needed; cut on Unicode UAX #29 boundaries (a dependency or
a table of our own).

**Source.** The text chunker pull request.

## Command line

### Speech in a file during a reply is lost without a word

**Limit.** `voco talk` plays each file to its end, and the engine does not listen
during a reply. Once a pause or the 60 s limit on one utterance has ended the turn,
the file is not heard while the reply plays, and nothing says so.

**When it matters.** With a recording of someone who pauses for about half a second
or more, or speaks for over a minute, or asks several questions.

**Options.** One question per file (the documented rule, recommended); hold the
file back while a turn is being answered, which needs an engine event for the end
of the user's turn; warn when the file is not silent during a reply, which needs a
level that tells speech from noise.

**Source.** The pull request that added `voco-cli`.

### On Windows `--out` can overwrite a question through a hard link

**Limit.** `voco talk` refuses an `--out` that is one of the `--in` files. On Unix it
compares device and inode numbers. Elsewhere it compares the full paths, which two
hard links to one file do not share, so the recording is overwritten.

**When it matters.** On Windows, for someone who keeps hard links to recordings.

**Options.** Leave it, as [cli.md](cli.md) says so (recommended); compare
[`file_index`](https://doc.rust-lang.org/std/os/windows/fs/trait.MetadataExt.html#tymethod.file_index)
and the volume number once Rust has them outside nightly; the
[same-file](https://crates.io/crates/same-file/1.0.6) crate (Unlicense or MIT), a new
dependency for one check.

**Source.** The pull request that added `voco-cli`.

### The recording of a talk is kept in memory

**Limit.** With `--out`, everything that was played is kept until the end of the
talk: 11.5 MB a minute, and for a moment two and a half times that while the file
is written.

**When it matters.** For talks near the longest time limit, an hour: about 1.7 GB.

**Options.** Leave it, as talks are short (recommended); write the file as the
audio plays, which needs a WAV writer that fills in the length at the end and a
`FakeDevice` that hands its output on.

**Source.** The pull request that added `voco-cli`.

### The API key is hidden only where a server repeats it word for word

**Limit.** `voco` replaces the key of `VOCO_LLM_API_KEY` in the errors of the
language model server. It does not find a part of the key, or a key that the server
has written in another way, such as with `\/` for `/`. It does not look for the key
in a reply either, which is printed and spoken as it comes. A key of one or two
characters garbles the errors: with the key `e`, every `e` is replaced.

**When it matters.** With a server or proxy that repeats what it was sent, when the
output of `voco` is kept or shown to others.

**Options.** Leave it until such a server is found (recommended); show only the
status code of a refused request, which hides the reason too; hold a reply back while
it may be the start of the key.

**Source.** The pull request that gave `voco` its models.

### The language model server has 15 s for its first text

**Limit.** `voco` ends a turn when the server of `--llm-url` sends no text for 15 s, the
default of the engine's `mid_limit`. No flag changes it.

**When it matters.** With a server on the user's own machine that loads its model at the
first request, or a model that thinks for long before it answers.

**Options.** Ask the server something before the talk (the documented way, recommended);
a flag for the limit; a longer limit for the first turn only.

**Source.** The pull request that gave `voco` its models.

### `voco` cannot set the threads of the text-to-speech model

**Limit.** Phonon computes on the thread pool of `xn`, the tensor crate under `ptts`.
It is as wide as the machine unless `RAYON_NUM_THREADS` is set before the program
starts. `voco` only prints a warning: setting a variable of the running program is
unsafe code, which the workspace forbids.

**When it matters.** On a machine with many cores that does other work too.

**Options.** The user sets the variable (the documented rule, recommended); `xn` as a
direct dependency, at the version that `ptts` uses, to start its pool with
[`start_pool_with`](https://docs.rs/crate/xn/0.2.16/source/src/threadpool.rs) before the
model is opened; `voco` starts itself again with the variable set, which needs no unsafe
code, but on Windows leaves two processes, with Ctrl-C and the exit code to pass on.
Setting the width of rayon's own pool would not change the threads of the model.

**Source.** The pull request that gave `voco` its models.

### The times of `voco bench` begin and end inside the program

**Limit.** The end of the speech is where the voice detector puts it, counted back
from the end of the turn by the length of the audio since then. So an error of the
detector does not show. The first sound counts when the simulated device takes it, which
it does every 10 ms. The delay of a sound card is not included.

**When it matters.** To compare the total with what a person hears, or with the figures
of another program.

**Options.** Leave it and say so in the report (recommended until `voco` works with a
microphone); record both sides of a live talk and measure the gap between the two
voices; mark the true end of the speech in each clip and report the detector's error.

**Source.** The pull request that added `voco bench`.

### `voco bench` cannot compare with and without speculation

**Limit.** The report says "Speculation: off", because `HalfDuplexEngine` asks the
middle only when the turn is over. Milestone M9 asks for both.

**When it matters.** For the M9 acceptance check.

**Options.** A flag of `voco bench`, once the engine can speculate (recommended); the
replay benchmark of `voco-core`, which has speculation but no real models.

**Source.** The pull request that added `voco bench`.

### `voco bench` hears only sentences that are read aloud

**Limit.** The ten clips are read from books, 3 to 23 s long, in English. The questions
people put to an assistant are shorter, and they hesitate more.

**When it matters.** To judge the row "VAD and endpointing" and the number of turns per
clip. The other rows depend less on what is said.

**Options.** Add clips of short spoken questions under a licence that allows it
(recommended); let the user name files, whose results nobody else can then repeat.

**Source.** The pull request that added `voco bench`.

## Engine

`HalfDuplexEngine` and `FullDuplexEngine` share their handling of a turn, so an
entry here that names only the first holds for both.

### A stage that blocks its poll holds up the engine

**Limit.** `HalfDuplexEngine` polls the audio, the stages, the limits and the
stop token from one task. A backend that computes inside a poll stops all of
them until it returns, so its limit cannot end it.

**When it matters.** With a backend that runs a model on the calling thread, or an
`on_event` that blocks. Past the 2 s that the capture queue holds, audio is lost;
the engine reports that and fails an utterance it hits. What the user says next is
ignored until they pause, even if the gap hid a pause.

**Options.** Backends compute on a thread of their own (the documented rule,
recommended); the engine gives each stage its own task, which needs a runtime
with several threads and a way to end a task that never yields.

**Source.** The engine's listening-half pull request.

### The transcript waits for the end of the backend's stream

**Limit.** The engine joins every `Final` until the speech-to-text stream ends,
because no `SttEvent` says that a `Final` is the last one. The time between the
last `Final` and the end is added to every turn, and `stt_limit` runs over both.
Words that came before the limit are reported but not answered.

**When it matters.** With a backend that ends its stream late. `AdapterStt` ends
its stream only once the child process has exited, so a child that is slow to
exit slows every turn.

**Options.** Backends end their stream right after the last `Final` (the
documented rule, recommended); an event in `voco-core` that marks the end of the
transcript, which every backend and the wire format would have to learn.

**Source.** The engine's listening-half pull request.

### A `Final` cannot be revised

**Limit.** `SttEvent::Revision` may point into any text the backend has reported.
The engine fails a turn whose backend revises a `Final`, rather than answer the
old and the new text joined. It also takes a `Partial` as the text since the last
`Final`, while `voco-core` calls it the whole transcript so far. A backend that
sends the whole text gets it doubled in the partial transcripts, but not in the
final one.

**When it matters.** With a backend that corrects its finals. None in this
repository sends a `Revision` yet, but a child process behind `voco-adapter` can.

**Options.** Such a backend sends its text as a `Partial` until it is sure (the
documented rule, recommended); cut the transcript at `replaces_from`, which first
needs `voco-core` to say how the offset counts the space between two finals.

**Source.** The engine's listening-half pull request.

### Words said after a backend ends its stream early are not heard

**Limit.** A speech-to-text backend may end its stream while the user still
speaks. The engine then answers what it got, and the rest of the utterance is in
no transcript. Nothing reports it.

**When it matters.** With a backend that has an end-of-speech detector of its own
and ends its run on it, at a pause shorter than the engine's hold.

**Options.** End the user's turn as soon as the stream ends (recommended, with
the first such backend); start another run for the rest of the utterance and join
the transcripts.

**Source.** The engine's listening-half pull request.

### New speech at the end of a pause can still end the turn

**Limit.** Speech after a pause joins the utterance only once the `Endpointer`
has confirmed it, 96 ms after it began by default. A user who goes on in the
last 96 ms of the hold is cut off, and what they say until the engine listens
again is lost. `FullDuplexEngine` listens on, so there at most the beginning goes
to the turn that ended: see "The first sound of a word may go to the turn before".

**When it matters.** For users who pause for about as long as the hold.

**Options.** Let the `Endpointer` tell when a start is pending, and wait for it
(recommended; one new method in `voco-vad`); lengthen the hold.

**Source.** The engine's listening-half pull request.

### A reply counts as spoken when the voice says it is done

**Limit.** `HalfDuplexEngine` fails a voice that is done without any audio, but
not one that leaves out some of the text. The turn is then `Completed` and the
history has the whole reply.

**When it matters.** With a voice that skips what it cannot say, such as an
emoji, or that drops a phrase on an error of its own. If it skips all of a reply,
such as "...", the turn fails with "it was done without any audio". Also with a
voice that breaks the rule for `Done` and sends it after every phrase: once the
engine has sent its `Flush`, it takes the next `Done` as the answer, and later
audio is not played.

**Options.** Compare the last `covers_text_range` with the text that was sent and
report the difference (recommended; it needs voices that report real ranges);
trust the voice, as now.

**Source.** The engine's reply-half pull request.

### The conversation history has no length limit

**Limit.** `HalfDuplexEngine` sends the middle every earlier turn of the run, and
nothing shortens the history. Each request is longer than the one before it.

**When it matters.** In a conversation that outgrows the model's context window.
The server then refuses the request, and every later turn fails the same way.
Before that, a longer prompt costs more and may answer later.

**Options.** A limit in `EngineOptions` that leaves out the oldest turns
(recommended; it cuts in large steps, so that the start of the prompt stays the
same for the provider's cache); a summary of the old turns written by the model.

**Source.** The conversation memory pull request.

### A refused question stays in the history

**Limit.** When the model refuses to answer, the turn fails, but the question stays in
the history that the engines send with every later question. Anthropic
[says](https://platform.claude.com/docs/en/test-and-evaluate/strengthen-guardrails/handle-streaming-refusals)
that later requests to the same model then keep getting refusals, and that the refused
turn should be taken out of the history. The engines cannot do that, because to them a
refusal is a `MidOutput::Error` like any other.

**When it matters.** In a conversation that goes on after a refusal: the turns after it
can fail the same way, whatever the user asks.

**Options.** Leave the refused question out of the history (recommended if refusals
follow each other in real talks; it goes in `voco-engine`, and needs a way to tell a
refusal from another error, which is new public API); keep it, as now: the caller can
stop the engine and call `run` again, which starts with an empty history.

**Source.** PR #162; `Session::answer` in `crates/voco-engine/src/session.rs`.

### A stop can miss the last buffer the device took

**Limit.** The device's callback takes samples from the playback queue first and
adds them to the played count afterwards. If a stop or a failure reads the count
between the two, that buffer is not counted as heard.

**When it matters.** Only when a phrase ended in that very buffer: the history
then leaves the phrase out. The gap is a few instructions wide. A reply that plays
to its end is not affected, because the engine waits for the count.

**Options.** Accept it (recommended); let `PlaybackBuffer::flush` return a count
that includes a render still in progress, which makes the two sides wait for each
other or adds a generation counter.

**Source.** The engine's reply-half pull request; read from the code of
`crates/voco-audio/src/playback.rs`, not reproduced.

### The engine always sends whole phrases to the voice

**Limit.** `HalfDuplexEngine` runs every reply through the `TextChunker`, while
spec 6.5 gives a voice that takes text incrementally the raw deltas.
`Capabilities` has no flag that tells the two kinds apart.

**When it matters.** With Kyutai TTS or another streaming voice: its first audio
waits for the first phrase.

**Options.** A flag in `Capabilities` that skips the chunker (recommended, with
the first such backend); small `ChunkerConfig` lengths, which still wait for a
word or a clause.

**Source.** The engine's reply-half pull request.

## CI

### macOS breaks show only at the release

**Limit.** The macOS jobs (`cpal-macos`, `c-abi-macos`) run only for changes
going into `main`, so a change that breaks the macOS build or tests can merge
into `gpullela/dev` unnoticed.

**When it matters.** At a release: the fix is a new commit on `gpullela/dev`,
which needs its own `nightly-good-*` tag before `main gate` passes.

**Options.** Run the two jobs on a PR into `gpullela/dev` only when it touches
platform code such as `voco-audio` or `voco-capi` (recommended if breaks turn
up); or run them on every PR again.

**Source.** The CI change of 2026-12-23 that limited the macOS jobs to `main`.

### Old or missing build caches on `main` slow the merge queue

**Limit.** A merge-queue run can restore only `main`'s build caches, and `main`
saves them only in its own CI runs. A new stable Rust, about every six weeks,
starts a new cache key, so `main` has no usable cache until its next CI run.
That happened on 24 December 2026 with Rust 1.101: queue runs built everything.
When the key is the same but a cache does not match exactly, for example after
almost any change to a crate's `Cargo.toml` or to the outside packages in
`Cargo.lock`, rust-cache first deletes every build file older than a week, and
the run builds those crates again. A merge into `main` within a week of the
last one does not reset the age: the release of 2026-12-23 saved most crates as
they were built on 2026-12-16, with their old dates. GitHub may also remove
caches when the store is over its 10 GB limit; no slow run has been traced to
that.

**When it matters.** On merges into `gpullela/dev`, after a new stable Rust
until something is merged into `main`, or once part of `main`'s cache is over a
week old and new dependencies have arrived since. From the evening of
2026-12-23 to the next morning, in 14 pairs of runs on the same commit, the dev
gate finished about 200 s later (median) in the queue than on the push.

**Options.** The merge into `main` of 26 December (#165) built these caches
afresh, so compare the two runs again a week or more after it, and after the
next stable Rust (recommended); or, if the queue is slow again, rebuild `main`'s
caches on a schedule without restoring the old ones. That cures a new Rust from
the next scheduled run on. To cure age it must also replace a cache under the
same key, and GitHub does not let a saved cache be changed, so that needs
permission to delete it, or a new cache key. A rebuild does not cover crates that
`main` does not use yet, which are still built in the queue.

**Source.** The PR that stopped the merge queue from saving caches, 2026-12-24;
rust-cache's [cache key](https://github.com/Swatinem/rust-cache/blob/d1527c8f67ef9af357290475d4af4b0fab8f12e0/src/config.ts)
and [cleanup](https://github.com/Swatinem/rust-cache/blob/d1527c8f67ef9af357290475d4af4b0fab8f12e0/src/cleanup.ts).

### A very large change does not fit in the nightly mutation run

**Limit.** The nightly splits the mutants over three jobs of at most 120
minutes. A job takes up to about 10 seconds per mutant, so about 650 mutants fit
in one, or 1,950 in all. The next run starts from the last complete one, so a
run that is too large is at least as large the next night.

**When it matters.** After far more new code than usual, or several nights
without a complete run. On 2026-12-24 there were 1,464 mutants waiting, with an
estimated 80 to 90 minutes for the longest job.

**Options.** More jobs in `.github/workflows/nightly.yml`, for example five
(recommended; the file is protected); or `sharding = "round-robin"` in
`.cargo/mutants.toml`, which spreads the slow crates evenly over the jobs but
compiles more often.

**Source.** The PR that limited the memory of mutated tests, 2026-12-24.

### The Scorecard container is named by tag

**Limit.** `.github/workflows/scorecard.yml` pins `ossf/scorecard-action` to a
commit SHA, but that commit's `action.yaml` runs the image
`ghcr.io/ossf/scorecard-action:v2.6.0`, by tag and not by digest. Whoever can
push that image can change what runs without a change here.

**When it matters.** If the upstream registry account is taken over. The one
permission of the job's `GITHUB_TOKEN` is to write code scanning results, and
`cache-mode: none` keeps the job out of the Actions caches that other workflows
restore.

**Options.** Keep the action as it is and update the SHA with each release
(recommended); or call the image by digest with
`uses: docker://ghcr.io/ossf/scorecard-action@sha256:...`, which means setting
by hand the inputs that `action.yaml` fills in.

**Source.** The PR that added the Scorecard workflow, 2026-12-23;
[action.yaml at v2.6.0](https://github.com/ossf/scorecard-action/blob/23f22cd43608bae7a1f1fa2603d7314dee9538a5/action.yaml).

### Projects that use our text-to-speech crate need two profile lines on Arm Linux

**Limit.** `voco-tts-phonon` does not compile in a debug build for Linux on Arm
unless `xn-gemm-f16` is built with light optimisation. The root `Cargo.toml`
sets that, but Cargo reads profiles only from the workspace being built. A
project that depends on the crate does not get them.

**When it matters.** When somebody builds such a project on Arm Linux without
`--release`. The build stops with "instruction requires: fullfp16".

**Options.** Wait for a release of `xn-gemm-common` with the missing attribute
([a draft fix is open](https://github.com/sarah-quinones/gemm/pull/47)) and
then drop our lines too (recommended); or name the two lines in the
crate's README before it is first released.

**Source.** The PR that added the Arm Linux job, 2026-12-24.
