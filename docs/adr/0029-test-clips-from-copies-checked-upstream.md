## PR #29 — 2026-12-15

Chosen: LibriSpeech test-clean (10 FLAC), LJSpeech 1.1 (10 WAV) and MUSAN `noise/free-sound` (10 WAV) clips pinned from third-party Hugging Face copies at fixed commits, each file's SHA-256 checked once against the matching member of the upstream archive, streamed and not kept. The check shows the bytes are upstream's, so upstream's licence governs whatever the copy's tag says (orchestrator's decision, provisional). Results:
- `test-clean.tar.gz` (OpenSLR 12): 10 of 10 match, 70 s;
- `LJSpeech-1.1.tar.bz2` (keithito.com): 10 of 10 match, 440 s;
- `musan.tar.gz` (OpenSLR 17, 11 GB, streamed whole because `noise/` comes late in it): 10 of 10 match, and so does `noise/free-sound/LICENSE`, 1878 s.

The check is `crates/voco-testdata/tools/check_upstream.py` (Python `tarfile` over the HTTPS stream, SHA-256 per member).

Rejected:
- the copies on trust: their tags are missing or say only `cc-by-4.0`;
- MUSAN's `sound-bible` folder: its LICENSE gives a licence per file (68 "Attribution 3.0", 21 "Public Domain"), each needing its own check, so only `free-sound` is used; its LICENSE marks every file public domain on Freesound, and its ANNOTATIONS file lists file ids only, no per-file source URL;
- VCTK and LibriTTS: no copy with upstream bytes was found. See `docs/enhancements.md`, "A VCTK or LibriTTS clip". `lists_the_datasets_the_spec_names_for_use` stays failing and unchanged.

MUSAN clips carry one `noise` segment over the whole clip, MUSAN's own category; LibriSpeech and LJSpeech clips carry no segments, since neither set ships timings.

Known limits: LJSpeech clips are 22.05 kHz while earshot takes 16 kHz only, so a VAD test must resample them or skip them; AMI's speech segments are the union of transcript segments, which includes short pauses inside an utterance, so they are coarse for a VAD tolerance check.

Revisit: if a copy disappears or its commit is rewritten, the fetch fails on status or checksum and nothing wrong is loaded. Repin from another copy and rerun the upstream check (`crates/voco-testdata/data/manifest.toml`). Cheap to reverse.

Sources:
- licences: https://www.openslr.org/12/ (LibriSpeech, "License: CC BY 4.0"), https://keithito.com/LJ-Speech-Dataset/ ("License: Public Domain"), https://www.openslr.org/17/ (MUSAN, "Attribution 4.0 International (CC BY 4.0)"), and MUSAN's `noise/free-sound/LICENSE`;
- copies: https://huggingface.co/datasets/JinchuanTian/librispeech-test-clean-plain-tts (4ce3c2c3), https://huggingface.co/datasets/flexthink/ljspeech (7367bcc3), https://huggingface.co/datasets/0x3/musan-noise (5a3a0ec8).

Edit (2026-12-26): "CC BY 4.0" for MUSAN is what [its page](https://www.openslr.org/17/) says
for the corpus as a whole. It is not true of the music: the `LICENSE` files of the music
folders in `musan.tar.gz` give a licence for each track, and some are CC BY-SA (share-alike),
as in `musan/music/fma/LICENSE`, or CC BY-ND (no derivatives), as in
`musan/music/jamendo/LICENSE`. No music file is pinned or fetched here, so the clips of this
decision are not affected.
