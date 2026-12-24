# The voco command

`voco` holds a spoken conversation from the command line, one side at a time.

It is not finished. It hears recorded files, not a microphone, and you cannot
interrupt it.

## Try it without a model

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

`reply.wav` then has a tone where the answer was spoken. This shows that the
audio, the voice detector and the turns work, and nothing about how well a model
understands or speaks. The stand-ins are:

- **Speech-to-text** tells how much audio it was given: your speech, 300 ms from
  before it, and the silence after it until the turn ended, about 700 ms.
- **`--mid echo`** answers with `echo: ` and what was heard. No language model is
  involved.
- **Text-to-speech** plays a tone, longer for a longer text.

## Use the models

You need two sets of model files and a language model:

1. Get the files of the speech-to-text model, as in
   [stt-wenet.md](stt-wenet.md#get-the-model), and of the text-to-speech model, as
   in [tts-phonon.md](tts-phonon.md#get-the-model).
2. Have a server with the OpenAI-compatible chat completions API, on your machine
   or elsewhere. `voco` has no language model of its own and no default address.

Then, on x86-64:

```bash
export RUSTFLAGS="-C target-cpu=x86-64-v3" RAYON_NUM_THREADS=2
export VOCO_STT_WENET_DIR=/path/to/wenet VOCO_PHONON_DIR=/path/to/phonon-31m-en
cargo run --release -p voco-cli -- talk --in question.wav --out reply.wav \
  --llm-url http://localhost:8080/v1 --llm-model small --system "Answer in one sentence."
```

- **`RUSTFLAGS`** builds the fast kernels of the text-to-speech model. The program
  then needs a CPU with AVX2. Leave it out on other CPUs.
- **`RAYON_NUM_THREADS`** has to be set before the program starts. Without it the
  text-to-speech model uses every core; two are enough.
- **`--release`** matters most: a debug build is far too slow for the models.

`voco` says so if one of the three is missing. It checks the model files at each
start, before the first recording plays, and names a file that is missing or
different.

A model that is not given is replaced by its stand-in, and `voco` says which. So
`--mid echo` with both models repeats what it understood.

The models know only English. The speech-to-text model writes no punctuation and is
weak in noise. [stt-wenet.md](stt-wenet.md) and [tts-phonon.md](tts-phonon.md) have
their limits and licences.

## The language model server

- **It is sent** the instructions of `--system`, what was said in all earlier turns,
  and the words of the current one. A reply that failed is in there only as far as it
  was played. No audio is sent.
- **It has 15 s to send its first text,** and 15 s for each further piece. If it takes
  longer, the turn fails; `--time-limit` does not change that. A server that loads its
  model at the first request may need longer, so send it a request before the talk.
- **Its address** is refused at the start if it is not valid, for example without the
  name of a server or with a port above 65535.
- **The API key** is read from `VOCO_LLM_API_KEY` and nowhere else. There is no flag
  for it, because other users of a machine can often see the flags of a program.
  Without the variable no key is sent. A key with a character that is not printable
  ASCII, such as a line break or a curly quote, is refused at the start.
- **`voco` hides the key.** If the server repeats it word for word in an error,
  `[VOCO_LLM_API_KEY]` is shown in its place. `voco` does not look for it in a reply.
- **An `http://` address is not encrypted.** The key and the words can be read on
  the way, so use it only for a server on your own machine or network.

## voco talk

| Flag | Meaning |
|---|---|
| `--in FILE` | A recording of one user turn. Repeat the flag for more turns. |
| `--out FILE` | Write everything that was played to this WAV file (mono, 16-bit, 48 kHz). |
| `--stt-dir DIR` | The directory with the files of the WeNet speech-to-text model. |
| `--tts-dir DIR` | The directory with the files of the Phonon text-to-speech model. |
| `--mid echo` | Answer with what was heard. |
| `--llm-url URL` | The server that answers. `/chat/completions` is added to it. |
| `--llm-model NAME` | The model that the server should use. Needed with `--llm-url`. |
| `--system TEXT` | Instructions for that model. |
| `--time-limit SECONDS` | Stop the whole talk after this long: 1 to 3600, default 600. |

Either `--mid echo` or `--llm-url` is needed.

| Variable | Meaning |
|---|---|
| `VOCO_STT_WENET_DIR` | Used where there is no `--stt-dir`. |
| `VOCO_PHONON_DIR` | Used where there is no `--tts-dir`. |
| `VOCO_LLM_API_KEY` | The key for the server of `--llm-url`. |

A variable that is empty counts as not set.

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

`voco` downloads nothing, and uses the network only for the server of `--llm-url`.
It writes no file but `--out`.

## voco credits

Prints [NOTICE](../NOTICE): the licence notice of voco-rs, and the credits for
the models and the test data.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Every file got a whole reply. |
| 1 | The run failed: a file cannot be read or got no reply, a model cannot be loaded, a turn failed, a reply was empty, audio was lost, the time limit was reached, or the output cannot be written. |
| 2 | The command line is wrong, the API key cannot be sent, or `--out` is one of the input files. |

A reply without words is not a reply: the code is 1, also if the file got another
reply that was whole. A sound in which no words were heard needs no reply, so it is
reported but does not change the code if the file got a whole reply.

## Check it with the real models

The usual tests need no model. One holds a talk of two turns with both models and a
scripted server. It runs only in a release build, and when it is told where the files
are:

```bash
VOCO_STT_WENET_DIR=/path/to/wenet VOCO_PHONON_DIR=/path/to/phonon-31m-en \
  RUSTFLAGS="-C target-cpu=x86-64-v3" \
  cargo test --release -p voco-cli --test real_models -- --nocapture
```

The tests of the two model crates read the same two variables. They are slow in a debug
build, and those of the speech-to-text model also need the test clips. So if you have
exported the variables, unset them before you run the tests of the whole workspace.
