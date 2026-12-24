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
  name of a server or with a port above 65535. A user name, a password, a query (`?`) and
  a fragment (`#`) are not supported, so an address with one of them is refused too.
- **The API key** is read from `VOCO_LLM_API_KEY` and nowhere else. There is no flag
  for it, because other users of a machine can often see the flags of a program.
  Without the variable no key is sent. A key with a character that is not printable
  ASCII, such as a line break or a curly quote, is refused at the start.
- **`voco` hides the key.** If the server repeats it word for word in an error,
  `[VOCO_LLM_API_KEY]` is shown in its place. `voco` does not look for it in a reply.
  An error about the command line leaves out what stands before an `@` and after a
  `?` in an address. Of an argument with an `=`, such as `VOCO_LLM_API_KEY=...` after
  `voco talk`, it leaves out all that follows the `=`. An argument without these is
  shown as it is, even if it is a key. So is the name of a file that cannot be used.
- **An `http://` address is not encrypted.** The key and the words can be read on
  the way, so use it only for a server on your own machine or network.

## Measure how fast it answers

`voco bench` plays the ten LibriSpeech test clips to the same engine and prints how
long each step took between the end of your turn and the first sound of the reply.
Get the clips once (65 MB with the other test clips), then run it with the models set
up as above:

```bash
cargo run -p voco-testdata --features fetch --bin voco-fetch
cargo run --release -p voco-cli -- bench --mid echo
```

`voco-fetch` names each clip that it cannot get, goes on with the others and ends
with exit code 1. Some servers are at times too busy to answer, so run it again: what
it has is kept. `voco bench` needs only the ten clips whose names begin with `ls-`.

The clips play in real time, so one round takes about three minutes. The report is
Markdown. This one is from 2026-12-24, on a cloud machine that did other work at the same
time, so take the times as rough:

```text
# voco bench

- Program: voco 0.2.0, release build
- Hardware: AMD EPYC 9R45, 8 logical CPUs, linux x86_64
- Speech-to-text: WeNet on 1 thread
- Middle: scripted, it repeats the words at once, so its row is not that of a language model
- Text-to-speech: Phonon on 2 threads
- Speculation: off
- Sound card: none, so its own delay is not included
- Clips: LibriSpeech ASR corpus by Vassil Panayotov, ...

| Round | Clip | Turns | Not completed |
|---|---|---|---|
| 1 | ls-1089-134686-0000 | 1 | 0 |
| 1 | ls-1284-1180-0000 | 1 | 0 |
| 1 | ls-2094-142345-0000 | 3 | 0 |
...

13 turns, 0 not completed

| Stage | n | incomplete | p50 ms | p90 ms |
|---|---|---|---|---|
| VAD and endpointing | 13 | 0 | 608.0 | 608.0 |
| STT final after endpoint | 13 | 0 | 37.8 | 42.2 |
| LLM time to first token | 13 | 0 | 0.0 | 0.0 |
| TTS first audio | 13 | 0 | 11.0 | 45.9 |
| Total | 13 | 0 | 658.3 | 698.2 |
```

- **The rows** are those of the latency table in [spec.md](spec.md), section 4. `n` is
  the number of turns that a row is taken from. `incomplete` counts the turns that began
  the step and did not finish it; they are in no percentile. p50 and p90 are the times of
  real turns, not values in between: of 13 turns, p90 is the second slowest.
- **A clip can become several turns,** because a pause of 600 ms ends a turn. The part of
  the clip that is spoken during the reply is not heard, so with a shorter or longer
  reply a clip can have another number of turns.
- **"Not completed"** counts the turns without a reply that was played to its end, for
  example because no words were heard or the reply was empty. The standard error output
  says why.
- **Each clip is a conversation of its own.** The middle is not told what was said in
  earlier clips, so a language model gets short prompts in every round.
- **`--mid echo` has no language model.** Its row is then close to zero and the total is
  too low by the time that a model needs. With a server, name what it runs on too, for
  example `--hardware "Ryzen 7 5800X, model on an RTX 3090"`: `voco` knows only its own
  machine.
- **Instructions make every prompt longer,** and a longer prompt can take more time. So
  with `--system` the line about the middle ends in "with instructions". The report does
  not show their text.
- **A server may remember a prompt.** `--repeat` sends the same words again, which some
  servers then answer faster.
- **Without a model** a stand-in takes its place, and the report says so. Its row tells
  nothing about a model.

What the times leave out:

- **The sound card.** The audio goes to a simulated device that takes it every 10 ms. A
  real one adds a delay of its own.
- **The error of the voice detector.** The end of your speech is where the detector puts
  it, not where the last sound ends.
- **Speculation.** The engine asks the middle only when the turn is over.

**With a language model the rows do not add up to the total.** The voice waits for the
first whole phrase. So if the model sends its words one by one, the time from its first
word to the end of that phrase is in the total, but in no other row. `--mid echo` sends
everything at once and has no such wait. The p50 and p90 of each row can also come from
different turns.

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
  sample rate from 8000 Hz up. Anything else is refused before the talk starts.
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

## voco bench

It takes the variables of `voco talk`, its flags but `--in` and `--out`, and:

| Flag | Meaning |
|---|---|
| `--repeat COUNT` | Play all clips this many times: 1 to 10, default 1. |
| `--hardware NAME` | The name of the machine in the report. Without it the report has the CPU, the number of logical CPUs and the system. |
| `--time-limit SECONDS` | As for `voco talk`, but default 3600. The report then has the turns so far. |

- **The clips** are read from the cache that `voco-fetch` fills and are checked against
  their SHA-256. A clip that is missing or damaged stops the run before it starts.
- **The rows of the clips** appear as each clip ends, and the times at the end. A run
  that you stop with Ctrl-C has no times.
- **Linux on ARM** gives no name for the CPU. Use `--hardware` there.

## voco credits

Prints [NOTICE](../NOTICE): the licence notice of voco-rs, and the credits for
the models and the test data.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Every file or clip got a reply that was played to its end. |
| 1 | The run failed: a file or clip cannot be read or got no reply, a model cannot be loaded, a turn failed, a reply was empty, audio was lost, the time limit was reached, or the output cannot be written. `voco bench` still prints its report if a turn or a clip is all that failed. |
| 2 | The command line is wrong, the API key cannot be sent, or `--out` is one of the input files. |

A reply without words is not a reply: the code is 1, also if the file or clip got
another reply that was played to its end. A sound in which no words were heard needs no
reply, so it is reported but does not change the code if the file or clip got a reply
that was played to its end.

A reply can end too early without an error. If the model stopped at its length limit,
`voco` does not know that and takes the reply for whole
([enhancements.md](enhancements.md#a-reply-that-reached-its-length-limit-ends-like-a-whole-one)).
If the content filter of the server stopped it, the turn failed.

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
