# Possible enhancements

Limits we know about and improvements that no milestone covers yet. An item
becomes work only when [plan.md](plan.md) has a milestone for it. Each entry
gives the limit, when it would matter, the options with the recommended one
first, and where it came from. Remove an entry when a milestone takes it up.

## Public API

### About 190 public items have no rustdoc

**Limit.** Most public items of `voco-audio`, `voco-vad` and `voco-testdata`
have no `///` comment; a script count at the 0.1.0 freeze found about 190
undocumented items across the three crates. Their behaviour is written down in
the `docs/api-m*.md` notes instead, so `cargo doc` shows bare signatures. No
`missing_docs` lint is set, so CI does not catch it.

**When it matters.** For anyone reading the API in generated documentation or in an editor,
and before any crate is published.

**Options.** Write rustdoc for the public items, starting with the traits and
error types, then turn on `missing_docs` for those crates (recommended; the
lint is a change to the protected `[workspace.lints]`, or a per-crate lint
table); keep the API notes as the only reference.

**Source.** 0.1.0 freeze stress test (docs against code shard).

### `voco_core::Error` has no `Display` or `std::error::Error`

**Limit.** `voco_core::Error`, the error type of the core traits, derives
only `Clone`, `Debug`, `PartialEq` and `Eq`. It cannot be printed with `{}`
or boxed as `Box<dyn std::error::Error>`, so `?` into such a box does not
compile.

**When it matters.** For any caller that reports or propagates core errors
with standard error handling.

**Options.** Implement `Display` and `std::error::Error` by hand
(recommended; additive, the enum is `#[non_exhaustive]`, no new
dependency); derive them with a crate such as `thiserror`, which adds a
dependency.

**Source.** 0.1.0 freeze stress test (core shard);
`crates/voco-core/src/types.rs`.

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

### `FakeDevice` restarted on a tick boundary plays a tick twice

**Limit.** `FakeDevice` accepts a second `start`. When it comes exactly on a
tick boundary that has already fired, the new engine renders that tick again,
and `frames_played()` counts the same span twice (1440 frames by 20 ms at
48 kHz with 480-frame buffers, where at most 960 were due). `CpalDevice`
refuses a second `start`.

**When it matters.** Only for a test that restarts the fake. No test does, so
the M3 loopback evidence is unaffected.

**Options.** Make the fake refuse a second `start` with
`AudioError::Device("device already started")`, like `CpalDevice`
(recommended); or resume at the tick after the last one fired.

**Source.** 0.1.0 freeze stress test (audio engine shard);
`crates/voco-audio/src/fake.rs`.

### `FakeDevice::output()` includes an unfinished tick when started late

**Limit.** If the fake's clock is advanced before `start`, `output()` returns
the span of the tick in progress, while `frames_played()` correctly leaves it
out; the fake clock rule says a span counts only once it has ended.
`output()` measures ended ticks from time zero, but the recording only holds
ticks since `start`.

**When it matters.** Only for a test that starts the fake at a clock time
above zero and reads `output()`. No test does, so the M3 loopback evidence is
unaffected.

**Options.** Count ended ticks from the tick of `start` in `output()`
(recommended, a few lines); or refuse `start` when the clock is not at zero.

**Source.** 0.1.0 freeze stress test (audio engine shard);
`crates/voco-audio/src/fake.rs`.

### `FakeDevice` reads a NaN sample as padding

**Limit.** The fake marks the output buffer with NaN before each callback and
counts the samples the callback overwrote. A NaN in the audio itself is
therefore counted as padding: one NaN in 480 frames gives
`frames_played() == 479` while `played_frames() == 480`, and the sample is
recorded as 0.0.

**When it matters.** Only for a test that plays NaN audio through the fake.
No test does, so the M3 loopback evidence is unaffected.

**Options.** Mark the buffer with a NaN payload no arithmetic produces and
compare bit patterns (recommended); or keep a per-sample written flag, which
needs a wrapper around the callback's buffer.

**Source.** 0.1.0 freeze stress test (audio engine shard);
`crates/voco-audio/src/fake.rs`.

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

### The resampler refuses four common upsampling pairs

**Limit.** `Resampler::new` refuses a pair whose reduced target rate needs
more than 1024 filter phases (see [api-m3.md](api-m3.md), "Resampler").
Four pairs of common rates are refused: 11025 to 32000 Hz (441:1280),
11025 to 96000 Hz (147:1280), 11025 to 192000 Hz (147:2560) and 22050 to
192000 Hz (147:1280). Among the common rates from 8 kHz to 192 kHz these are
the only four; every pair with 16 kHz, the engine's capture rate, is accepted.

**When it matters.** For a caller that resamples old 11.025 or 22.05 kHz
material up to 32, 96 or 192 kHz, for example to play it on a device at one
of those rates.

**Options.** Compute a phase on the fly for large phase counts instead of
holding a table (recommended, inside `resample.rs`, no API change); raise the
phase limit, which grows the table; resample in two stages.

**Source.** [PR #7](https://github.com/oakprow-labs/voco-rs/pull/7) and its
Revisit line; named by the 0.1.0 freeze stress test (resampler shard).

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

### Nightly real-data job

**Limit.** Spec M4a and M4b ask for a nightly job that runs the real-data
checks (`VOCO_REAL_DATA=1`) and publishes pass or fail without gating PRs.
None exists: it needs a new file under `.github/workflows/`, which is
protected.

**When it matters.** Until it exists, the real-data checks run only by hand.

**Options.** A scheduled workflow running
`VOCO_REAL_DATA=1 cargo test -p voco-testdata --features fetch` with the
user cache kept between runs (recommended, waits on GP); or a documented
manual command only.

**Source.** Spec section 8, M4a and M4b rows; M4b pull requests.

### WAV files with an extensible header are refused

**Limit.** `read_wav` reads PCM16 mono with the plain PCM format tag only. A
16-bit mono file written with a `WAVE_FORMAT_EXTENSIBLE` header (tag `0xFFFE`,
PCM sub-format) is refused with `InvalidWav`, though its samples are the same.

**When it matters.** When a clip source or a recording tool writes extensible
headers for mono 16-bit audio. The bundled clips do not.

**Options.** Accept tag `0xFFFE` when its sub-format is PCM, its bits are 16
and it has one channel (recommended, a few lines in `parse_fmt`); convert such
files when they are added.

**Source.** 0.1.0 freeze stress test (WAV and FLAC shard);
`crates/voco-testdata/src/audio.rs`.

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

### An archive member name of only whitespace is refused

**Limit.** The manifest refuses an archive `member` made only of whitespace,
while [api-m4a.md](api-m4a.md) says only "1 to 256 bytes, with no NUL".

**When it matters.** Practically never: such a name cannot be a real tar
member.

**Options.** Document the stricter rule in api-m4a.md and in the error message
(recommended); drop the `trim()` so the docs hold as written.

**Source.** 0.1.0 freeze stress test (manifest and store shard);
`crates/voco-testdata/src/manifest.rs`.

### Retry-After as an HTTP date

**Limit.** `HttpFetcher` honours `Retry-After` on a 429 or 503 only in its
delay-seconds form; an HTTP-date value falls back to the doubling delay.

**When it matters.** If a host we fetch from sends dates rather than seconds.

**Options.** Parse the IMF-fixdate form ourselves, about thirty lines, and
measure the wait against the system clock (recommended); add a date crate
such as `httpdate`.

**Source.** The Retry-After follow-up to M4b part 1.

### No idle limit on the wait for response headers

**Limit.** `HttpFetcher`'s idle timeout bounds only the gaps between body
frames. A host that accepts the connection and never sends response headers
is cut only by the per-attempt timeout (60 s).

**When it matters.** If a host we fetch from hangs before its headers, each
attempt waits the full minute before it is retried.

**Options.** A separate header timeout, shorter than the attempt timeout,
behind its own additive setter (recommended); count the header wait against
the idle timeout too (rejected in PR #48: it mixes "slow to answer" with "no
body data").

**Source.** PR #48.

### Concurrent fills of one clip both download

**Limit.** Two threads that call `Store::ensure` on the same uncached (or
corrupt) clip at once both fetch it; there is no in-process dedupe. Each
writes its own temp file and renames it over the clip, so both succeed and
the file is correct, but the bytes are downloaded twice.

**When it matters.** When tests or tools fill the cache from many threads
and one clip is large or comes from a rate-limited host (an archive clip
then also waits out a second 5 s turn).

**Options.** A per-path lock in the store, held across the cache check,
fetch and rename, so the second caller finds a hit (recommended, a few
lines with a `Mutex` per path); a lock file next to the clip, which also
covers several processes but needs cleanup after a crash; keep both
downloads (current).

**Source.** The 0.1.0 freeze stress test (store shard), PR #56.

### A host that never answers holds up its queue

**Limit.** An archive request keeps its host's turn until the response
headers arrive or the attempt fails, so the next request's 5 s run from a
time the server has certainly seen. A host that accepts the connection and
never sends headers holds the turn for the whole attempt timeout (60 s), and
other requests to that host wait behind it, their own attempt timeouts
running while they queue.

**When it matters.** Several archive clips from one host fetched at once,
from a host that hangs before its headers.

**Options.** Give up the turn after a short header wait and stamp that time
(recommended, with the header timeout of "No idle limit on the wait for
response headers"); start the attempt timeout only once the turn is held;
keep it (current).

**Source.** The 0.1.0 freeze stress test (range and HTTP shard), PR #56.

### The archive pacing key is the URL authority as written

**Limit.** Requests are paced per lowercased URL authority, which includes
any userinfo and an explicit port. `https://www.openslr.org` and
`https://www.openslr.org:443`, or `http://user@h` and `http://h`, are paced
separately.

**When it matters.** Only if a redirect `Location` or a manifest URL names
the same archive host in another form; the bundled archive URL is fixed and
a test holds archive clips to `https://www.openslr.org`. Low.

**Options.** Key on the lowercased host plus the port, with the scheme's
default port filled in and userinfo dropped (recommended, a few lines in
`host_key`); key on the host alone, which would also pace two services on
different ports of one machine together; keep the authority string
(current).

**Source.** The 0.1.0 freeze stress test (range and HTTP shard), PR #56.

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
Checked again in M8b part 2: both crates still send only `[system?, user]`, so
the order is left for the change that gives them history and tools.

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

### Cancelled MCP sessions are kept

**Limit.** A cancelled session stays in the server with its events so a
client can still read them; nothing removes it until the server exits.

**When it matters.** A long-running server that starts and cancels many
sessions.

**Options.** Drop a cancelled session once its events are read to the end, or
after a timeout (recommended); a cap on retained sessions, oldest first.

**Source.** M5a part 1, [api-m5a.md](api-m5a.md), "Limit".

### An overlong Mid event at the last seq gets no error event

**Limit.** A Mid event over `voco_wire::MAX_LINE_BYTES` is replaced by a Mid
`error` event at the next seq. At seq `u64::MAX` there is no next seq
(`event.seq.checked_add(1)` in `record`, `crates/voco-mcp/src/session.rs`), so
the turn ends with no replacement error event. In a debug build, `drive_mid`'s
unchecked `event.seq + 1` in the same file would overflow first.

**When it matters.** Practically never: a producer would have to emit
2^64 - 1 events in one turn.

**Options.** A checked add in `drive_mid` that ends the turn with an error
event once the seq space is used up (recommended; it also removes the possible
debug-build overflow at `seq + 1`); a rule that resets or bounds seqs per turn.

**Source.** 0.1.0 freeze stress rerun on 26498d3; [api-m5a.md](api-m5a.md),
"Overlong event at seq `u64::MAX`".

### TTS errors are not recorded in MCP sessions

**Limit.** An `Err` from the TTS stream ends the turn without an event: the
M3b wire format has no TTS error variant.

**When it matters.** With a real TTS backend that can fail.

**Options.** Add `tts` `error{message}` to the wire format in its next version
(recommended); record it as a Mid error (rejected: wrong stage).

**Source.** M5a part 1.

### AG-UI carries no audio, partial-transcript or heard-text events

**Limit.** `voco-agui` maps text, tool calls, the run lifecycle and final Stt
transcripts (`CUSTOM` `voco.transcript`). Audio frames, playback progress,
partial transcripts and the heard text after an interruption are not mapped;
an interrupted turn's message keeps the full generated text, not what was
played.

**When it matters.** A UI that shows the user's words as they are spoken, a
speaking indicator, or the reply cut at the point the user interrupted (M7,
M8).

**Options.** A namespaced `CUSTOM` event `voco.playback` beside the standard
ones, and a `MESSAGES_SNAPSHOT` restating the assistant message as heard
after a cancel (recommended: both are additive); `voco.transcript` with
`final: false` for partials, once revisions have a rule a consumer can
follow; user messages as `TEXT_MESSAGE_START` with `role` `user` from Stt
finals.

**Source.** M5a part 2, [api-m5a.md](api-m5a.md), "Not mapped"; narrowed by
the M5a final-transcript follow-up.

### AG-UI events with an unknown `CUSTOM` name do not deserialise

**Limit.** `AguiEvent` reads only the `CUSTOM` names voco emits
(`voco.transcript`); any other name fails to deserialise, as an unknown
outcome does.

**When it matters.** A consumer that reads a stream mixing voco's events with
another producer's `CUSTOM` events through `AguiEvent`.

**Options.** An `Other { name, value }` variant of `CustomEvent` holding the
raw value (recommended: additive, since `CustomEvent` is `#[non_exhaustive]`,
but it needs `serde_json` in the library); keep rejecting unknown names and
let such consumers parse `CUSTOM` themselves.

**Source.** PR #47.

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

### The benchmark never reaches `max_speech_duration`

**Limit.** `run_benchmark_with` applies a turn's STT events at the turn's
start, so a turn is never long enough to hit `max_speech_duration`; that cap
is only covered by the `Conversation` tests.

**When it matters.** For a benchmark of long turns, where the skip changes
the latency with speculation on.

**Options.** Replay STT events at their scripted times (recommended, with the
hardware label below); add a benchmark-only duration field to `BenchTurn`.

**Source.** M8b part 2 (PR #36), [api-m9.md](api-m9.md).

### Benchmark speculation counts and multi-final turns

**Limit.** The fakes take no time, so a speculation's whole output is read
when it starts: `wasted_tokens` counts every delta of a discarded
speculation, more than a real stream cut short would. A turn with several
finals is sent as one request (finals joined with spaces) with speculation
on, but final by final without it.

**When it matters.** When comparing `wasted_tokens`, or the two modes, on
scripts with several finals per turn.

**Options.** Pace the fake Mid's output with the clock and cut it at the
cancel (recommended, with real backends); send finals one by one in both
modes.

**Source.** M8b part 2 (PR #36), [api-m9.md](api-m9.md).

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

### Out-of-process adapter: the read-ahead of child messages is bounded in messages, not bytes

**Limit.** The adapter's reader task holds at most six messages from the child
(a channel of 4, one sender slot, one in hand) before it stops reading and the
child blocks. The bound counts messages, so with frames at the reader's limit
of 2^24 samples (64 MiB) it still allows about 384 MiB.

**When it matters.** Only for a backend that sends very large audio frames
while the caller is slow to poll; frames of 10 to 100 ms keep it under 128 KiB.

**Options.**

- A byte budget on the read-ahead: the reader waits while the decoded samples
  not yet taken pass a cap (recommended if large frames appear).
- A lower limit on the frame size the reader accepts.

**Source.** [api-m9a.md](api-m9a.md), "Behaviour"; PR #42, whose bounded
channel replaced the unbounded queue of M9a part 1.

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

### Out-of-process adapter: the parent's own lines have no length limit

**Limit.** The 1 MiB limit binds the child's lines. The parent writes a
`TtsInput::Text` delta of any length as one `text` line, so a child whose
reader uses the same limit would reject it.

**When it matters.** For a TTS backend that limits its line length and a
producer that sends a delta of a megabyte or more.

**Options.** Split a long delta into several `text` lines on the parent side,
which the adapter can do because the child's seq numbers for `text` are its
own concern (recommended); document the parent's lines as unlimited (today).

**Source.** Freeze stress test of 0.1.0 (batch 2); [api-m9a.md](api-m9a.md).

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

## Mid crates

### SSE lines and events are capped at a fixed 1 MiB

**Limit.** The SSE parsers of `voco-mid-anthropic` and
`voco-mid-openai-compat` end the run with `MidOutput::Error` when a line is over
1 MiB (bytes before its `\n`, counting a `\r`) or an event's joined `data` is
over 1 MiB. The caps are private constants in each crate's `src/sse.rs`; no
config setter changes them. Provider events are single text deltas of a few
hundred bytes, so 1 MiB is the author's own headroom, not a figure from a
provider's documentation.

**When it matters.** When a provider or proxy sends one event over 1 MiB, for
example a large tool-call argument or a whole response in one event once the
crates handle those: the run ends with an error though the stream is valid.

**Options.** A `max_event_bytes` setter on `AnthropicConfig` and
`OpenAiCompatConfig`, defaulting to 1 MiB (recommended when the crates take
tool calls); raise the fixed constant; no cap, which brings back unbounded
memory on a stream that never ends a line or an event.

**Source.** 0.1.0 freeze stress test (mid shard); `src/sse.rs` in both crates;
[api-m5.md](api-m5.md), "SSE".
