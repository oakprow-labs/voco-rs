# 149. The voco command plays recorded files through the real engine

Status: accepted, 2026-12-24.

## Context

Milestone M6 asks for a program that holds a spoken half-duplex conversation on
this machine. The engine exists, but nothing outside the tests runs it. The first
step is a program that needs no microphone, no model and no network, so that CI
can run it from end to end.

## Decision

- A crate `voco-cli` with the program `voco`: a library, and a `main.rs` that only
  starts the runtime. The commands are `talk`, `credits` and `help`.
- `voco talk --in FILE` plays recordings into the public `FakeDevice`, and the
  `HalfDuplexEngine` listens on it. One file is one turn of the user.
- The device moves on by the time that has really passed since the last step.
- The next file starts, or the talk ends, once no turn is open, the 200 ms in which
  the engine does not listen after a reply are over, and the engine has had more
  than 3 s of silence. That is the longest hold of a turn. The whole talk has a
  time limit, `--time-limit`, 600 s by default and 3600 s at most.
- The exit code is 0 only if every file got a whole reply and nothing failed, took
  too long or was lost. It is 1 for a failed run, which includes a file that cannot
  be read, and 2 for a wrong command line.
- A reply without words is not a reply. The run fails with 1, as after a failed turn,
  also if the same file got another reply that was whole.
- `--out` may not be one of the `--in` files. On Unix two paths are the same file if
  their device and inode numbers are equal, which holds for links too. Elsewhere the
  full paths are compared, with symbolic links followed.
- Until real models are connected, speech-to-text is a stand-in that tells how much
  audio it was given, and text-to-speech is a stand-in that plays a tone. The
  program says so on the standard error output.
- The flags for real models are read and checked, but `voco` refuses to run with
  them. `--llm-url` needs `--llm-model`, because the client cannot be built without
  a model name.
- The command line is read by about 150 lines of our own.
- `voco-fetch` stays in `voco-testdata`. [api-m4a.md](../api-m4a.md) planned to move
  it here once this crate existed, but `voco` downloads nothing.

## Rejected

- `clap` 4.6.10 (MIT OR Apache-2.0) or `lexopt` 0.3.2 (MIT) for the command line.
  The licences are fine, but it would be a new dependency for about ten flags.
- A second path through the engine for files. It would not test the path that a
  live talk uses.
- `hound` for WAV files. `voco-testdata` already reads WAV and FLAC.
- A fixed step of 10 ms for each tick (the author's own). A busy stage makes the
  timer skip ticks, and the audio would then fall behind the clock.
- Starting the next file as soon as the reply ends (the author's own). The engine
  does not listen for 200 ms after a reply, so the start of the file would be lost.
- Reporting the device's underruns. The normal end of every reply counts as one.
- `ScriptedStt` and `ScriptedTts` as the stand-ins (the author's own). Their words
  are fixed and their audio is silent, so nobody could tell that the program heard
  or answered anything.
- Comparing `--out` with `--in` only as text (the author's own). Another spelling of
  the same path would empty the recording.
- Comparing the full paths on Unix too (the author's own). A hard link has a path of its
  own, and a review showed that the question was overwritten through one.
- The file index of Windows, to find hard links there. Rust has it only in nightly. The
  `same-file` 1.0.6 crate (Unlicense or MIT) has it, but would be a new dependency for
  one check.
- Exit code 0 for an empty reply, because the engine reports the turn as completed (the
  author's own). The user heard nothing, and a script could not tell.

## Consequences

- CI runs a whole talk, from a file to a file, without a model or a sound card.
- Speech in a file while a reply plays is lost without a word. A turn ends after a
  pause of about half a second, or after 60 s of speech without one.
- On Windows a hard link to a question can still be overwritten.
- The recording is kept in memory until the end. These three limits are in
  [enhancements.md](../enhancements.md), "Command line".
- The FLAC reader now also reads files that a user names. Its two open limits in
  [enhancements.md](../enhancements.md) say so.
- Revisit: real models are connected; the change is in
  `crates/voco-cli/src/backends.rs`, and the stand-ins stay only if they are still
  useful.
- Revisit: users want several questions in one file; `feed` in
  `crates/voco-cli/src/run.rs` would hold the file back during a reply, which needs
  an engine event for the end of the user's turn.
- Revisit: talks of an hour become common; write the recording while it plays.
- Revisit: Rust has the file index of Windows outside nightly; `identity` in
  `crates/voco-cli/src/run.rs`.
- The names of the program and its flags, and the exit codes, are costly to change once
  people use them. Everything else here is cheap to change.

## Sources

[clap 4.6.10](https://crates.io/crates/clap/4.6.10),
[lexopt 0.3.2](https://crates.io/crates/lexopt/0.3.2),
[hound](https://crates.io/crates/hound),
[same-file 1.0.6](https://crates.io/crates/same-file/1.0.6);
[`dev` and `ino`](https://doc.rust-lang.org/std/os/unix/fs/trait.MetadataExt.html) on
Unix and
[`file_index`](https://doc.rust-lang.org/std/os/windows/fs/trait.MetadataExt.html#tymethod.file_index)
on Windows, read 2026-12-24;
[spec.md](../spec.md), section 8, [api-m4a.md](../api-m4a.md),
[0139](0139-half-duplex-engine-in-its-own-crate.md);
[run.rs](../../crates/voco-cli/src/run.rs),
[args.rs](../../crates/voco-cli/src/args.rs),
[backends.rs](../../crates/voco-cli/src/backends.rs),
[cli.md](../cli.md).

Edit (2026-12-24): PR #PRNUM connects the real models. `voco` no longer refuses
`--stt-dir`, `--tts-dir`, `--llm-url`, `--llm-model` and `--system`, and a stand-in now
only takes the place of a speech model that is not given. `voco_cli::run` also takes a
function that looks up environment variables, which can name the model directories and
hold the key of the server. Exit code 2 also covers a key or a server address that no
request can use. The first `Revisit` line above is done, and the stand-ins stay. The file
of that pull request in this folder has the decision.
