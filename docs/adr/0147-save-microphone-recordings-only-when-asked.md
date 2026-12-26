# 147. The microphone test saves recordings only when asked, in an empty folder outside git

Status: accepted, 2026-12-24.

## Context

The microphone test keeps the reader's voice in memory only. To compare another
speech-to-text model on the same sound, the reader would have to read all twenty
lines again, and never in quite the same way. Recordings of a person's voice must
not leave their computer, and this repository is public.

## Decision

- `--save DIRECTORY`, off by default, writes the recording of each line as a 16-bit
  mono WAV file at the microphone's rate, with the samples from which the model's
  sound is made. The names are `quiet-01.wav` to `quiet-10.wav` and `noise-01.wav`
  to `noise-10.wav`.
- A file is written as soon as the reading is added to the result, before the reader is
  asked to go on, read again or stop. A new reading of the line replaces it, and until
  there is one it stays. So the files are the lines of the summary, also after `r` and
  then `q`. Ctrl-C at that question leaves the line just read in the folder.
- A recording is first written as `quiet-01.part` and then renamed to `quiet-01.wav`.
  Nothing of a longer recording is left behind a shorter one, and if writing fails
  half-way, the recording before stays as it was. The test then ends with the summary,
  which still counts the new reading, and an error that names the file.
- The directory must be new or empty. A `.DS_Store` does not count, because Finder
  leaves one in a folder that looks empty.
- A directory inside a git work tree is refused, before anything is made. Links are
  resolved first, then the directory and every parent are searched for `.git`, which
  is a directory in a repository and a file in a worktree or a submodule. If a `.git`
  cannot be examined, the directory is refused too, and the text names it.
- The program shows the full path and the command that deletes the folder before the
  first recording, and again when the test ends, even if nothing was read. Both are
  outside of the part that is meant to be shared. Ctrl-C ends the program at once, so
  only the first is shown then.
- `--from DIRECTORY` runs the same comparison and summary on those files without a
  microphone. Missing lines are left out and the others keep their numbers. The
  summary says "saved recordings". A directory without any recording is refused before
  the model is loaded.
- The summary says how often lines were read again only if there were any, because the
  files do not tell.
- The WAV code is that of `voco-testdata`, which becomes a normal dependency of
  `voco-mic-test`.

## Rejected

These alternatives are the author's own; no source gives them.

- Refusing only a directory that already holds such recordings. The files could then
  lie among others, and a command that deletes the whole folder would not be safe to
  show.
- Writing a file only when the reader goes on from its line. A recording that is read
  again would never reach the disk, but a reading counts in the summary until there is a
  new one: after `r` and then `q` the summary would have a line without a file.
- Writing straight over the earlier file. If the disk is full, a damaged recording would
  take the place of a good one.
- Saving the sound at the model's rate. Another model may want another rate, and what
  was lost in the conversion cannot be brought back.
- Asking on the screen whether to save. Someone who presses Enter through the
  questions could save their voice without meaning to.
- Refusing folders that iCloud or other services copy. No list of them would be
  complete, so the program and the guide warn in words.
- Another crate for WAV files, or a second writer of our own. The repository has one.

## Consequences

- A reading that the reader does not like is on the disk until the line is read again or
  the folder is deleted.
- If the program is ended while it writes a file, a `.part` file can stay. `--from` does
  not look at it, and the command that deletes the folder deletes it too. After a power
  failure the last recordings can be missing or damaged.
- Sixteen bits are less than some microphones deliver, and samples beyond full scale
  are cut off in the file, so a saved recording can in rare cases give another word than
  the live test did.
- A work tree whose repository is elsewhere, as with `git --work-tree`, is not noticed.
- The program still loads only the WeNet model. To try another one, `main.rs` has to
  make another `Stt`.
- Revisit: if someone wants to add to an earlier set of recordings; `SaveFolder::create`
  in `crates/voco-mic-test/src/recordings.rs` would accept a folder that holds only
  such files. This is cheap to change. Changing the file names would cost the
  recordings that people already have.

## Sources

- Git documentation, [gitrepository-layout](https://git-scm.com/docs/gitrepository-layout):
  `.git` is a directory at the root of the working tree, or a text file that points to
  the repository.
- Apple, [Add your Desktop and Documents files to iCloud Drive](https://support.apple.com/en-us/109344):
  with that setting both folders are stored in iCloud Drive and sync.
- [recordings.rs](../../crates/voco-mic-test/src/recordings.rs),
  [session.rs](../../crates/voco-mic-test/src/session.rs),
  [audio.rs](../../crates/voco-testdata/src/audio.rs),
  [mic-test.md](../mic-test.md),
  [enhancements.md](../enhancements.md#speech-to-text).