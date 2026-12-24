# The voco command

`voco` holds a spoken conversation from the command line, one side at a time.

It is not finished. It hears recorded files, not a microphone, and simple
stand-ins take the place of the models. So it shows that the audio, the voice
detector and the turns work, and nothing about how well a model understands or
speaks. The real models and the microphone come next.

## Try it

Record a question as a mono 16-bit WAV file, then:

```bash
cargo run --release -p voco-cli -- talk --in question.wav --mid echo --out reply.wav
```

This is the output for a clip with one second of artificial speech:

```text
voco: the speech models are stand-ins: they tell how long you spoke and answer with a tone
you: 2.0 seconds of audio
agent: echo: 2.0 seconds of audio
```

`reply.wav` then has a tone where the answer was spoken.

The stand-ins are:

- **Speech-to-text** tells how much audio it was given: your speech, 300 ms from
  before it, and the silence after it until the turn ended, about 700 ms.
- **`--mid echo`** answers with `echo: ` and what was heard. No language model is
  involved.
- **Text-to-speech** plays a tone, longer for a longer text.

## voco talk

| Flag | Meaning |
|---|---|
| `--in FILE` | A recording of one user turn. Repeat the flag for more turns. |
| `--out FILE` | Write everything that was played to this WAV file (mono, 16-bit, 48 kHz). |
| `--mid echo` | Answer with what was heard. |
| `--time-limit SECONDS` | Stop the whole talk after this long: 1 to 3600, default 600. |

`--stt-dir`, `--tts-dir`, `--llm-url`, `--llm-model` and `--system` are for the
real models. They are read already, but `voco` refuses to run with them.

- **Input files** are mono 16-bit WAV (PCM) or mono 16-bit FLAC, at any common
  sample rate. Anything else is refused before the talk starts.
- **One file is one turn.** The microphone is off while a reply plays, as it will
  be in a live talk. A pause of about half a second or more in a file ends the
  turn, and so do 60 s of speech without such a pause. What comes after that is
  lost while the reply plays, and `voco` does not say so. Put each question in a
  file of its own.
- **Files play in real time.** The next one starts when the reply to the last one
  has ended and more than 3 s have passed since the end of the last file. The talk
  ends by the same rule.
- **The output file covers the whole talk,** so it starts with the silence before
  the first reply. It has only the replies, not your files. It is emptied at the
  start and written at the end, so a talk that you stop with Ctrl-C leaves it
  empty.
- **The output file may not be one of the input files.** On Linux, macOS and other
  Unix systems `voco` compares the device and inode numbers, so it also finds
  another spelling of the path, a symbolic link and a hard link. Elsewhere, as on
  Windows, it compares the full paths with symbolic links followed. It does not
  find a hard link there, and would overwrite the recording.
- **What was said** goes to the standard output, one line for each side of a turn.
  What went wrong goes to the standard error output, on lines that start with
  `voco: `.

`voco` uses no network and downloads nothing. It writes no file but `--out`.

## voco credits

Prints [NOTICE](../NOTICE): the licence notice of voco-rs, and the credits for
the models and the test data.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Every file got a whole reply. |
| 1 | The run failed: a file cannot be read or got no reply, a turn failed, a reply was empty, audio was lost, the time limit was reached, or the output cannot be written. |
| 2 | The command line is wrong, or `--out` is one of the input files. |

A reply without words is not a reply: the code is 1, also if the file got another
reply that was whole. A sound in which no words were heard needs no reply, so it is
reported but does not change the code if the file got a whole reply.
