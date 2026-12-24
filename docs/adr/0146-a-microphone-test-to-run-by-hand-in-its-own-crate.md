# 146. A microphone test to run by hand, in its own crate

Status: proposed, 2026-12-24.

## Context

`voco-stt-wenet` is held back from releases until the project owner's own test with a real microphone looks good ([stt-wenet.md](../stt-wenet.md#temporary-and-held-back-from-releases)). That test needs a program that someone who does not read code can run on a Mac, and that keeps the voice on that Mac. Nothing in the repository records a microphone and compares words. `CpalDevice` needs a speaker and runs the microphone at the speaker's rate.

## Decision

- **A small crate of its own, `voco-mic-test`, never published.** The program needs the feature `microphone`. Without it the rest builds and is tested with no sound system and no model.
- **`CpalInput` in `voco-audio`**, behind the `cpal` feature: one microphone, by name, at its own rate. It shares the function that builds the input stream with `CpalDevice`.
- **Sound stays in memory,** at most 30 s for a recording. The program has no code that writes or sends it. The summary leaves out the microphone's name, because people name headsets after themselves.
- **Enter starts and ends a recording.** The first 0.3 s after the first Enter and the last 0.15 s before the second are dropped, because the key is heard there.
- **A microphone that fails never ends the test.** The program says what happened and waits. The reader connects the microphone again or chooses another, and goes on at the same line. A microphone whose rate cannot be converted for the model is refused when it opens. The summary gives the format of each microphone that was used.
- **Pure silence means no sample as large as the smallest step of 16-bit audio.** macOS delivers zeros to a program without permission; a working microphone always picks up some noise. The program then names the setting, and opens the microphone again when the reader is ready.
- **"Very quiet" starts at -45 dB** below full scale, for the loud parts of the recording. In a trial with ten LibriSpeech clips at lowered volume, the model got 11 of 292 words wrong down to -40 dB, 16 at -50 dB and 27 at -60 dB.
- **The level shown is the loud parts of the voice over the background,** the 95th over the 10th percentile of 50 ms pieces. It is taken on the sound that the model gets, so noise above the model's range does not count.
- **Error rates for comparison are given on that same scale.** It reads about 5 to 6 dB higher than the ratio of average powers. The 50 LibriSpeech recordings with white noise at 15 and 5 dB, 9.9% and 58% wrong, show as about 21 and 11 dB. The ten lines were spoken three times by a synthetic voice: none of 210 words wrong when quiet, and with two different noises 13 of 420 at a shown 20 dB, 50 at 15 dB and 226 at 10 dB. The noise was mixed in at 16 kHz.
- **Words are compared in one form:** no capitals or punctuation, digits up to 999 as words, contractions in full, possessives without their apostrophe. The fewest changes count; among equally few, those that leave the most words right.
- **Ten lines of our own,** with no word or number that can be written in two ways.
- **The model is used through `Stt`.** Only `main.rs` names `WenetStt`.
- **Ctrl-C is left to the system,** which ends the program at once; there is nothing to clean up. `q` ends it with the summary so far.
- **A reading given up with `r` counts until there is a new one,** so `q` before the new one does not lose the line.
- **The commands in the guide have no comments and delete only the two folders of the test.** An interactive zsh, the shell of a Mac, takes `#` for a word like any other, so `rm` would delete what a comment names. `tests/guide.rs` checks both.

## Rejected

All of these are the author's own alternatives.

- An example of `voco-stt-wenet` or `voco-audio`: an example has no `tests/` directory of its own, and it would tie the test to one model or bring a model into the audio crate.
- `cpal` used directly in the new crate: it would repeat the mixing of channels and the error texts of `voco-audio`.
- Making the speaker of `CpalDevice` optional: that changes a type which already has users, and its `AudioDevice` contract promises an output.
- Taking the loudest channel in place of the average: the test should hear what the real pipeline hears. The program says so when there is more than one channel.
- Opening a silent microphone again at once: the reader has had no time to connect it, so it fails.
- Showing the ratio of average powers: it needs to know where the voice begins and ends, and changes with how long the reader waits before and after the line.
- Ending a recording when the speaker falls silent: in the noise round there is no silence to find.
- Dropping a reading as soon as `r` is typed: `q` would then show less than was read.
- Showing a result only at the end: a reader could not redo a line that went wrong.
- A handler for Ctrl-C: it needs another dependency or `unsafe`, for a program that leaves nothing behind.
- Sharing the word count in the tests of `voco-stt-wenet`: it gives a number only, not which words, and lives in a test file.
- `rm -r` without `-f` in the guide: it asks about every file that git made read-only, and a pasted next line would be the answer.

## Consequences

- The crate is under the same release hold as `voco-stt-wenet`.
- It has not run on a Mac. CI builds `CpalInput` for macOS only for changes going into `main`, and does not build the program for macOS.
- Gaps in the sound, and distortion on one of several channels, are not reported; see [enhancements.md](../enhancements.md#the-microphone-test-does-not-see-gaps-or-distortion-of-one-channel).
- Revisit: the first run on a Mac shows other levels or another sign of missing permission; the limits are constants in `crates/voco-mic-test/src/sound.rs`.
- Revisit: another model takes over; change `crates/voco-mic-test/src/main.rs`, its error rates included, and the table in `docs/mic-test.md`. `tests/known_errors.rs` holds the two together.
- Revisit: the test is no longer needed once a final model is chosen; removing the crate breaks nothing else. `CpalInput` can stay on its own.

## Sources

[stt-wenet.md](../stt-wenet.md), [ADR 0143](0143-wenet-for-first-speech-to-text.md), [ADR 0144](0144-run-wenet-with-rten.md), [ADR 0145](0145-wenet-is-temporary-and-stays-out-of-releases-for-now.md); [`cpal` 0.18.2](https://crates.io/crates/cpal/0.18.2) (its macOS and ALSA device code was read for behaviour only; on macOS it pauses a stream when the rate of the device is changed); [WeNet's LibriSpeech results](https://github.com/wenet-e2e/wenet/blob/main/examples/librispeech/s0/README.md), "Conformer U2++ Result", test clean, chunk size 16, CTC prefix beam search: 4.54%; [LibriSpeech](https://www.openslr.org/12/) (CC BY 4.0), test-clean, for the 50 recordings; the [zsh manual](https://zsh.sourceforge.io/Doc/Release/Options.html), `INTERACTIVE_COMMENTS`; Apple, [microphone access](https://support.apple.com/guide/mac-help/control-access-to-the-microphone-on-mac-mchla1b1e1fe/mac) and [sound input settings](https://support.apple.com/guide/mac-help/change-the-sound-input-settings-mchlp2567/mac); [installing Rust](https://rust-lang.org/tools/install/) and [its compiler tools on macOS](https://doc.rust-lang.org/book/ch01-01-installation.html).

Edit (2026-12-24): with `--save`, off unless given, the program now keeps each recording that counts as a WAV file in a new or empty folder that is not inside a git work tree. It still sends nothing. With `--save` the folder stays after the test, after Ctrl-C too, so what this record says about no code that writes the sound, nothing to clean up and leaving nothing behind holds only without it. There is still no handler for Ctrl-C: the folder and the command that deletes it are shown before the first recording. The commands in the guide now delete three folders of the test, `~/voco-recordings` too. See the decisions entry of the pull request that added `--save`.
