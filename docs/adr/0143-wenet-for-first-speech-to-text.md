# 143. Use WeNet's streaming conformer as the first speech-to-text model

Status: proposed, 2026-12-23.

## Context

M6 needs a first speech-to-text backend, and [the spec](../spec.md) names
sherpa-onnx streaming. This pull request is `voco-stt-wenet` without its model
step: features, chunker, decoder and pinned files. It is provisional until the
project owner accepts the backend and the inferred licence of its model, and
says how the licence rule reads for MUSAN.

## Decision

- **Model.** WeNet's U2++ streaming conformer for LibriSpeech, in
  [this ONNX export](https://huggingface.co/csukuangfj/sherpa-onnx-en-wenet-librispeech),
  decoded with greedy CTC. WeNet says that a pretrained model follows the licence
  of its dataset, for LibriSpeech CC BY 4.0
  ([pretrained_models.md](https://github.com/wenet-e2e/wenet/blob/main/docs/pretrained_models.md),
  [LibriSpeech](https://www.openslr.org/12/)). The training configuration in its
  checkpoint names LibriSpeech only. The export has no licence tag and no licence
  file of its own, so CC BY 4.0 is inferred from WeNet's statement and from the
  weights: its 456 larger weight tensors are the checkpoint's, 346 identical and
  110 transposed.
- **Features.** Our own `Fbank`
  ([fbank.rs](../../crates/voco-stt-wenet/src/fbank.rs)), about 150 lines with a
  radix-2 transform, after the description of
  [Kaldi's features](https://kaldi-asr.org/doc/feat.html).
- **End of the audio.** Silence is added until the steps of the chunks cover all
  of the audio and 320 ms more, which takes one or two chunks
  ([chunker.rs](../../crates/voco-stt-wenet/src/chunker.rs)). The model often
  gives the last token some time after its sound. Measured with the 32-bit weights
  on 50 LibriSpeech clips, each cut after its last sound and started at eight
  places within a chunk (400 runs, 10,768 words):

  | Silence covered after the audio | Runs that miss the last word | Runs that end in an invented word | Words wrong |
  |---|---|---|---|
  | 0 ms | 41 | 4 | 683 |
  | 120 ms | 18 | 6 | 654 |
  | 200 ms | 11 | 8 | 646 |
  | 240 ms | 10 | 10 | 646 |
  | **320 ms** | 9 | 13 | 649 |
  | 480 ms | 9 | 16 | 652 |

  With 320 ms no run lost a spoken word that 1.28 s of silence would have brought;
  the last 9 misses are errors of the model. The price is a second chunk in half
  of the cases (about 17 ms), and sometimes a short word that nobody said.
- **Files.** Names, addresses at a fixed revision, sizes and SHA-256 digests are
  in the crate, and a file is loaded from the very bytes that were checked.

## Rejected

- The
  [streaming Zipformer](https://huggingface.co/csukuangfj/sherpa-onnx-streaming-zipformer-en-2023-06-26).
  It is more accurate (word error rate 2.8% against 4.9% on 50 clean LibriSpeech
  test-clean clips; 12% against 58% with white noise at 5 dB), but its training
  log shows that [MUSAN](https://www.openslr.org/17/) music was mixed in. MUSAN is
  labelled CC BY 4.0, while the `LICENSE` files of its music folders list CC BY-SA
  and CC BY-ND tracks, and [AGENTS.md](../../AGENTS.md) bars share-alike for
  training data too.
- [Moonshine](https://arxiv.org/abs/2410.15608): it does not stream, and its
  training data includes sets that the rule does not allow.
- [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx), which the spec names, as
  the runtime: it brings a C++ build and ONNX Runtime.
- An FFT crate, which is a dependency for 20 lines; and options for the number of
  bins, the window or dither, which nobody uses.
- Other padding at the end, all the author's own: covering only the audio itself,
  which was the first version and misses the last word in about one run of ten;
  200 or 240 ms, which make about as few errors in all but still cut off a word
  now and then, and a lost word is worse than an added "and"; always one more
  chunk, which gives between nothing and 640 ms of silence more than needed; and
  asking the caller for the silence, which every caller would have to know.
- Downloading in the library, because a library should not use the network
  unasked.
- Checking a file and then letting the runtime open it again, because it could
  change in between.

## Consequences

- Revisit: the owner does not accept the inferred licence, or the export comes to
  state another one; a model whose licence is stated with its files is pinned in
  [files.rs](../../crates/voco-stt-wenet/src/files.rs) and credited in
  [NOTICE](../../NOTICE).
- Revisit: the owner counts MUSAN by its overall label; the Zipformer takes over,
  with another chunker and decoder in `crates/voco-stt-wenet`, and `Fbank` stays.
- Revisit: a second model needs other features
  ([fbank.rs](../../crates/voco-stt-wenet/src/fbank.rs)).
- Revisit: another model, or a measured way to drop a last word that the model is
  unsure of; the padding is one constant in
  [chunker.rs](../../crates/voco-stt-wenet/src/chunker.rs).

## Sources

[spec.md](../spec.md) M6; [AGENTS.md](../../AGENTS.md);
[ONNX export](https://huggingface.co/csukuangfj/sherpa-onnx-en-wenet-librispeech),
[WeNet pretrained_models.md](https://github.com/wenet-e2e/wenet/blob/main/docs/pretrained_models.md),
[LibriSpeech](https://www.openslr.org/12/),
[Kaldi features](https://kaldi-asr.org/doc/feat.html),
[streaming Zipformer](https://huggingface.co/csukuangfj/sherpa-onnx-streaming-zipformer-en-2023-06-26),
[MUSAN](https://www.openslr.org/17/),
[Moonshine](https://arxiv.org/abs/2410.15608),
[sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx).

Edit (2026-12-23): the project owner decided that WeNet is the temporary
speech-to-text model, not the final pick. The crate stays out of releases until
the licence of the model files is confirmed and the owner's own test with a real
microphone looks good. This says more exactly what "provisional" means in the
context above. What it means for the next release is in
[stt-wenet.md](../stt-wenet.md#temporary-and-held-back-from-releases).
