# 153. The latency report plays each clip as a conversation of its own and labels itself

Status: accepted, 2026-12-24.

## Context

Milestone M9 asks for p50 and p90 of the latency table on named hardware. The replay
benchmark in `voco-core` uses scripted delays, so it says nothing about real models. The
engine reports a trace for each turn, and `voco` can build the real models. What was
missing is a program that plays the same recordings each time and reports the traces.

## Decision

- `voco bench` plays the ten LibriSpeech clips of `voco-testdata` through
  `HalfDuplexEngine`, in real time, on the same simulated device as `voco talk`. The next
  clip starts by the same rule as the next file of a talk: no turn is open, and the
  silence has lasted longer than the longest hold.
- **Each clip is a conversation of its own.** The engine is run once per clip, so the
  middle gets no history from earlier clips.
- **The table is made from the traces of all turns,** also of those that failed or had no
  words. A step that began and did not end counts as incomplete and is in no percentile.
  A turn that is stopped before the engine has recognised its end has begun no step, so
  it is in no row. The turns that were not completed are therefore also counted per clip
  and in total.
- **The report labels itself:** version and build, hardware, what each stage was, the
  thread counts, that speculation is off, that no sound card is included, and the credit
  of the clips. The part of the program that builds the stages also describes them.
- **With `--system` the report says "with instructions",** because a longer prompt can
  make the language model slower. It does not show their text, which may be private.
- **The hardware label** is the CPU, the number of logical CPUs, the system and the
  architecture, or the text of `--hardware`. An empty name is refused.
- **Clips come only from the cache.** The store has no way to download. If a clip is
  missing or damaged, the run stops before a model is loaded and names the command that
  fetches the clips. If a clip cannot be read, the run stops too and names the file.
- **The report goes to the standard output as it grows,** and problems go to the standard
  error output. It is still printed when a turn fails or the time limit is reached. The
  exit code is then 1.
- `--repeat` takes 1 to 10. The time limit is 3600 s by default; ten rounds with the echo
  take about half an hour. The library function `bench` refuses a repeat of 0 too.
- **`BenchOptions` has no `Default` and no setters,** although AGENTS.md asks for them.
  There is no sensible default for what answers the clips. A library user gets the options
  from `parse` and may then change the fields. `TalkOptions` is the same.

## Rejected

These alternatives are the author's own unless a source is named.

- One conversation for the whole run. The prompt would grow with every clip and round, so
  the row of the language model would depend on the position of a clip.
- Only completed turns in the table. A turn that ran into a limit is the slowest of all,
  and leaving it out without a word would make the figures look better.
- A row for the wait for the first whole phrase of a language model. The rows are those of
  section 4 of the spec. `docs/cli.md` explains the wait instead.
- `BenchmarkOptions::hardware` for the label. It belongs to the scripted replay.
  [ADR 0050](0050-benchmark-runs-carry-a-hardware-label.md) left the label of a real run
  to the program that makes it.
- Refusing to run without the models. The stand-ins let the whole path be tested without
  model files, and the report says that their rows are not those of a model.
- Files that the user names in place of the clips. Nobody else could repeat the figures.
- Leaving out the first turn as a warm-up. A user waits for that one too.
- A crate that reads the CPU name. It takes a few lines per system.

## Consequences

- The end of the speech is counted back from the end of the turn in audio time. An error of
  the voice detector, or a hold-up of the whole program before the turn ends, does not
  show. The first sound is seen in steps of 10 ms.
- The rows do not add up to the total when a language model streams its words. The voice
  waits for the first whole phrase, and that wait is only in the total.
  [ADR 0030](0030-latency-tracer-with-injected-clock.md) measures the total directly.
- A clip with a pause of 600 ms becomes several turns, and what is spoken during the reply
  is not heard. The number of turns therefore depends a little on the length of the reply:
  13 a round with the echo and 14 with a short reply.
- A server that remembers prompts can answer later rounds faster, because they repeat the
  same words.
- Linux on ARM gives no CPU name, so the label says "unknown CPU" there. The CPU name on
  macOS and Windows has not been tried.
- Revisit: the engine learns to speculate; add a flag to `voco bench` and change the line
  "Speculation: off". This only adds.
- Revisit: figures for a long conversation are wanted; give `Rig::converse` in
  `crates/voco-cli/src/run.rs` all clips at once, as `voco talk` does. Cheap, but the
  figures could not be compared with earlier ones.
- Revisit: a library user wants to make the options without a command line; add
  `BenchOptions::new`, which takes the middle, and setters. This only adds.

## Sources

- [spec.md](../spec.md), section 4 (the latency table) and section 8 (M9);
  [api-m9.md](../api-m9.md).
- [ADR 0030](0030-latency-tracer-with-injected-clock.md), the rows and the total;
  [ADR 0050](0050-benchmark-runs-carry-a-hardware-label.md), the hardware label;
  [ADR 0064](0064-latency-starts-at-last-speech-end.md), where the time starts.
- [bench.rs](../../crates/voco-cli/src/bench.rs), [run.rs](../../crates/voco-cli/src/run.rs),
  [latency.rs](../../crates/voco-core/src/latency.rs),
  [store.rs](../../crates/voco-testdata/src/store.rs), where the credit line is "to be shown
  wherever the clip is used".
- The thread count of text-to-speech:
  [xn 0.2.16, utils.rs](https://docs.rs/crate/xn/0.2.16/source/src/utils.rs). `xn` is the
  tensor crate under Phonon. Its thread pool
  ([threadpool.rs](https://docs.rs/crate/xn/0.2.16/source/src/threadpool.rs)) is as wide as
  `RAYON_NUM_THREADS` says, or else as the number of CPUs. That is the rule of
  [rayon-core 1.13.0](https://docs.rs/rayon-core/1.13.0/rayon_core/struct.ThreadPoolBuilder.html#method.num_threads)
  too.
- [LibriSpeech](https://www.openslr.org/12/), CC BY 4.0.

Edit (2026-12-24): the first point of "Consequences" now holds only for an error of the voice
detector. If the program is held up at the moment when the turn should end, the audio that has
waited meanwhile is counted too. The end of the speech is then where it was, and the hold-up is
part of the total.

Edit (2026-12-26): the Edit of 2026-12-24 holds only for a hold-up that the capture queue can
take, which is up to 2 s of audio with the default settings
([engine.rs](../../crates/voco-audio/src/engine.rs)). After a longer one in the middle of a
turn, audio is lost and the turn fails. No end of speech is marked for it, so it adds nothing
to the total.
