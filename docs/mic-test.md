# Microphone test

You read ten short lines aloud, first in a quiet room and then with noise. The
program shows what the speech-to-text model heard, which words were wrong,
missing or added, and how many words of how many were wrong in each round.

Your voice stays on your Mac: the program itself does not use the network. It
keeps your voice in memory only and writes no files, unless you ask it to
[keep the recordings](#keep-the-recordings).

**Not tried on a Mac yet.** It was written and tested on Linux, with a stand-in
for the microphone. The part that talks to the real microphone has only been
checked by the compiler, on Linux. If something goes wrong, copy what the terminal
shows.

## What you need

- A Mac with Apple silicon, the internet for steps 2 to 5, and about 2 GB of free
  disk space, most of it for Rust if that is not installed yet.
- Something that makes noise: a fan, a running tap, or a phone that plays music
  without singing.
- About ten minutes for the test, and as long again the first time, for the
  downloads and the build. These are estimates.

## Steps

Type each command into the Terminal app and press Enter.

1. **Open Terminal.** Press Cmd-Space, type `Terminal`, press Enter.

2. **Check the tools.** Install only what is missing.

   ```bash
   xcode-select -p
   rustc --version
   ```

   - If the first command prints an error, run `xcode-select --install` and follow
     the window that opens. This brings `git` and the linker.
   - If the second says `command not found`, install Rust with the command from
     [rust-lang.org](https://rust-lang.org/tools/install/), then open a new
     Terminal window:

     ```bash
     curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
     ```

   - If it prints a version below 1.94, run `rustup update stable`.

3. **Get the code.**

   ```bash
   cd ~
   git clone https://github.com/oakprow-labs/voco-rs.git
   cd voco-rs
   git switch aws/mic-test-2
   ```

   Once that branch has been merged, or if `git switch` says `invalid reference`,
   use `gpullela/dev` in its place, here and below.

   If `git clone` says that `voco-rs` already exists, you have the code from
   before. Bring it up to date instead:

   ```bash
   cd ~/voco-rs
   git fetch
   git switch aws/mic-test-2
   git pull
   ```

4. **Get the model.** Two files, 145 MB, into the folder `voco-wenet` in your home
   folder.

   ```bash
   mkdir -p ~/voco-wenet
   cd ~/voco-wenet
   base=https://huggingface.co/csukuangfj/sherpa-onnx-en-wenet-librispeech/resolve/1e15713049e0cdef7609db97861d87aab5dee117
   curl -fLO "$base/model-streaming.onnx"
   curl -fLO "$base/tokens.txt"
   cd ~/voco-rs
   ```

   The program checks both files before it uses them.

5. **Run the test.**

   ```bash
   cargo run --release -p voco-mic-test --features microphone
   ```

   The first time, this builds the program, which can take some minutes.

6. **Choose the microphone and do the sound check.** Press Enter for the
   microphone that the Mac uses, or type the number of another. When macOS asks
   whether Terminal may use the microphone, click Allow. A dot in the menu bar
   shows that the microphone is on; it stays on until the program ends.

7. **Quiet round.** Switch off music, television and fans. For each line: press
   Enter, wait for `NOW`, read the line in your normal voice, wait a moment, press
   Enter. The result comes at once. `r` and Enter reads the line again, and the new
   reading replaces the one before.

8. **Noise round.** Switch on the noise, one or two metres away, and leave it on
   for all ten lines. It should be easy to hear but quieter than your voice. Avoid
   people talking or singing, because the model writes that down too. Read the
   same lines from the same place.

9. **Copy the result.** At the end, copy the part between `--- copy from here ---`
   and `--- to here ---` and paste it to us. It holds counts, sound levels, the
   format of the microphone's sound and the words that were heard. It holds no
   sound and not the microphone's name.

`q` and Enter ends the test early and shows the result so far. Ctrl-C ends it at
once, without a result. Neither leaves anything behind, except the folder with the
recordings if you asked to keep them.

## Keep the recordings

You can leave this out. With the recordings on your Mac you can later try another
model on the same sound, without reading everything again. To keep them, use this
command in step 5:

```bash
cargo run --release -p voco-mic-test --features microphone -- --save ~/voco-recordings
```

This makes the folder `voco-recordings` in your home folder, with one WAV file for
each line you read: `quiet-01.wav` for the first line of the quiet round,
`noise-01.wav` for the first of the noise round. They can be played in Finder. The
sound check is not kept. Twenty lines take about 10 MB.

A line is saved as soon as its result is shown, before you press Enter or type `r`
or `q`. If you read it again, the new recording replaces the one before, which stays
until then. So `q` and Ctrl-C leave a recording of every line whose result you have
seen, also of the last one.

- **The program sends the files nowhere.** What happens to them after that is up to
  you. Do not put the folder in Desktop, Documents or iCloud Drive: macOS may copy
  those to iCloud. Other programs that sync or back up a folder copy them too.
- The folder must be new or empty, and not inside a folder that belongs to a git
  repository, such as `~/voco-rs`, because it could be published from there. The
  program refuses any other.

To try the saved recordings again, without a microphone:

```bash
cargo run --release -p voco-mic-test --features microphone -- --from ~/voco-recordings
```

It shows the same comparison and the same summary, for the lines that have a
recording. With the same model the result should be the same, so this is of use
only once we have given you a branch with another model.

## If something goes wrong

| What you see | What to do |
|---|---|
| "pure silence" | Terminal may not use the microphone. Open System Settings > Privacy & Security > Microphone, switch on Terminal, quit it with Cmd-Q, open it again and repeat step 5 from `~/voco-rs`. If it was on, look for a mute switch or choose another microphone |
| The wrong microphone | Type `m` at the sound check, or type its number at the start |
| "typical of a Bluetooth headset" | It works, but such a microphone sounds like a telephone. Use the Mac's own for a fair test |
| "Very quiet" or "Too loud" | Change the input volume in System Settings > Sound > Input, or move |
| "You may have begun before NOW" or "pressed Enter before the last word was over" | Type `r` and read the line again |
| "The channels are mixed into one" | Nothing, for most microphones. If you use a mixer or an audio interface that has your voice on one channel only, choose the Mac's own microphone |
| "sent nothing" or "does not open" | The microphone was unplugged or switched off, its battery is empty, or another program, such as a video call, changed its settings. Connect it or close that program, wait a few seconds and press Enter, or type `m` for another one. The test goes on at the same line |
| "No microphone was found" | Connect one and press Enter |
| "not empty" or "not a safe place", after `--save` | Name a new folder in your home folder, such as `~/voco-recordings-2`, or [delete the old recordings](#clean-up) first |
| An error that names `model-streaming.onnx` or `tokens.txt` | The file is missing or damaged. Repeat step 4 |

## How words are compared

Both texts are first brought into one form, so that only real differences count:

- Capitals and punctuation are ignored, and a hyphen separates two words.
- Digits up to 999 become words: `25` is "twenty five", `6:30` is "six thirty".
- Contractions are written in full: "don't" is "do not".
- "sister's" and "sisters" are the same, because they sound the same.

Then the fewest changes are counted that turn the line into what was heard: a word
misheard, missing or added is one wrong word each. The ten lines avoid words and
numbers that can be written in two ways. The rules are in
[words.rs](../crates/voco-mic-test/src/words.rs), and
[their tests](../crates/voco-mic-test/tests/words.rs) have more examples.

## What the result means

Ten lines are a rough check and not a benchmark. A round has 70 words, so one word
is already 1.4%. The model learned from books read aloud and knows no noise.
For comparison:

| Speech | "Your voice is" | Words wrong |
|---|---|---|
| Books read aloud, whole test set, published by WeNet for this kind of model | | [4.5%](https://github.com/wenet-e2e/wenet/blob/main/examples/librispeech/s0/README.md) |
| 50 recordings from that set, measured by us | about 37 dB above it | 4.9% |
| The same 50 in a hiss | about 21 dB above it | 9.9% |
| The same 50 in a louder hiss | about 11 dB above it | 58% |
| These ten lines, spoken by a computer voice | | none of 210 |
| The same in a hiss | about 20 dB above it | 3% |
| The same in a louder hiss | about 15 dB above it | 12% |
| The same in a still louder hiss | about 10 dB above it | 54% |

The second column is what this program shows for such a recording, so hold each
round against the row with the nearest number. It compares the loudest parts of
the voice with the background. The usual ratio of average powers is about 5 to 6 dB
lower for the same sound: [stt-wenet.md](stt-wenet.md) gives 15 and 5 dB for the 50
recordings in a hiss.

WeNet's figure is 4.54%, under "Conformer U2++ Result", test clean, chunk size 16,
CTC prefix beam search; ours is decoded more simply. [stt-wenet.md](stt-wenet.md)
has more on our measurements. Expect a person at a laptop to get more words wrong
than the computer voice, and another noise than a hiss to give other numbers.

## Clean up

These commands delete at once, without a question and without the Trash. This one
deletes the recordings, if you kept them:

```bash
rm -rf ~/voco-recordings
```

If you named another folder, the program shows the right command at the end of the
test. This one deletes the model, 145 MB:

```bash
rm -rf ~/voco-wenet
```

This one deletes the code and the build. Leave it out if you had the folder
`voco-rs` before this test:

```bash
rm -rf ~/voco-rs
```

If you installed Rust only for this, `rustup self uninstall` removes it, with the
packages it downloaded. To take the permission back, switch Terminal off in System
Settings > Privacy & Security > Microphone.
