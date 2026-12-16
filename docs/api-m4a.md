# M4a API note: test data (manifest, loader, fetch)

Status: M4a, library implemented; the fetch binary and the pinned data are blocked (see "Implementation decisions"). Spec section 8 row M4a names `voco-fetch` ("in the CLI crate"), the `hf-hub` crate 1.0.0 (Apache-2.0), pinned dataset revisions, pinned small subsets, SHA-256 checksums in a manifest, a cache outside the repo, licence and URL per dataset, a test that fails if an avoided licence appears, and "PR CI uses only fake or tiny checked-in clips". Everything else below is chosen in M4a. voco-rs is unpublished, so each name is cheap to rename. Enums and structs that may grow are `#[non_exhaustive]`.

## Scope of this PR

The library half: manifest format and parser, licence allow list, cache layout, checksum-verifying loader, a `Fetcher` seam with a fake in tests, a fetch report, a synthetic clip generator and a tiny checked-in fixture. No network code and no `hf-hub` dependency yet: the real `Fetcher` and the `voco-fetch` binary come with the implementation, behind a feature so that default builds and PR CI never reach the network. No dataset is downloaded here, so the bundled manifest has no real checksums yet (open question 1).

## Named by the spec

`voco-fetch` (a command, 8 M4a), `hf-hub` 1.0.0, SHA-256, a manifest with dataset licence and URL, cache outside the repo, `HF_TOKEN` read-only in CI.

## Chosen in M4a

| Item | Choice | Rejected alternative, and why |
|---|---|---|
| Crate | New `voco-testdata` (library): manifest, allow list, cache, loader, synth, WAV. No dependency on other voco crates; it moves `Vec<f32>` plus a rate | Putting it all in the CLI crate (spec 8 says `voco-fetch` lives there): `voco-cli` does not exist yet, and M4 and M7 tests in `voco-vad` and later crates need the loader as a dev-dependency, which a binary crate cannot give. `voco-fetch` stays a thin binary over this library; where it lives is open question 2 |
| Manifest file | TOML, `schema = 1`, `[[dataset]]` with nested `[[dataset.clip]]` and `[[dataset.clip.segment]]`. Bundled at `crates/voco-testdata/data/manifest.toml` and exposed as `Manifest::bundled()` | JSON: no comments, so a licence note or consent remark (AMI) cannot sit beside its entry. A Rust table in code: not editable by the fetch tool or by a reviewer without a rebuild |
| Dataset fields | `id`, `name`, `license` (SPDX id or `LicenseRef-*`), `license_url`, `source_url`, `repo` (Hugging Face repo id), `revision` (40 hex digits), `attribution` (the text that goes into NOTICE, M11). All required and non-blank | A branch or tag as revision: it can move, which defeats pinning (spec: "pinned dataset revisions"). Licence per clip: a dataset has one licence, and per-clip licences would let an avoided one hide inside a good dataset (a mixed set is excluded, as People's Speech is) |
| Clip fields | `id` (unique across the manifest), `path` (relative, inside the repo and the cache), `sha256` (64 lowercase hex digits), `sample_rate`, and `segment` entries. Paths with `..`, `.`, a leading `/`, a backslash or empty are `InvalidPath` | Absolute or escaping paths: a manifest could write outside the cache |
| Segments | `Segment { label: SegmentLabel, start, end: Duration }`, in the file `start_ms` and `end_ms` integers; `start < end` strictly. `SegmentLabel { Speech, Noise, Music, Overlap }` (`#[non_exhaustive]`); an unknown label is refused | Floating-point seconds: rounding differs by platform, and an exact boundary check (spec: VAD "within tolerance") needs exact ground truth. A free-text label: typos would pass silently |
| Licence rule | `LicenseAllowList::default()` allows `CC-BY-4.0`, `CC0-1.0`, `Apache-2.0`, `MIT`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Zlib`, `LicenseRef-PublicDomain` (GP's rule, 2026-12-15, and AGENTS.md). Match is exact on the whole string, case-insensitive as SPDX is; compound expressions (`A OR B`) are not allowed | A deny list of known-bad licences: a new unknown licence would pass. SPDX expression parsing: needs a crate, and the manifest can name the one licence we use |
| Where the rule bites | `Manifest::check_licenses` (whole manifest, names the dataset) and `Store::ensure`, `ensure_all` and `load` (before any fetch or file read, even for a file already cached) return `Error::LicenseNotAllowed { dataset, license }`. The bundled manifest has a test that every licence is allowed and no avoided dataset id appears | Checking only at fetch: a cached file of an avoided set would still load |
| Cache layout | `<root>/<dataset id>/<revision>/<clip path>`. `Cache::user_default()` is `$XDG_CACHE_HOME/voco/testdata`, else `~/.cache/voco/testdata` (Linux), `~/Library/Caches/voco/testdata` (macOS), `%LOCALAPPDATA%\voco\testdata` (Windows), or `None` when no home is known; it is never inside the repository | The `dirs` crate: ten lines of our own code do it (CLAUDE rule: few dependencies). Keying by checksum only: two datasets could share a name. Omitting the revision: a bumped pin would silently reuse old files |
| Fetch seam | `trait Fetcher { fn fetch(&self, &Dataset, &Clip) -> Result<Vec<u8>, Error> }`; `NoFetcher` always errs (offline use). The real fetcher comes in M4b, on our own small HTTPS client (GP, 2026-12-15: "Go with own client"), behind a cargo feature of this crate | Calling `hf-hub` directly from the loader: every test would need the network. A fetcher returning a path: the store must verify bytes before they reach the cache |
| Verify rule | `Store::ensure(clip) -> Result<FetchEntry>`: a cached file with the right SHA-256 is `Hit`; a missing one is `Fetched`; a present one with the wrong checksum (corrupt, truncated, empty) is replaced and reported `Refetched`. Fetched bytes whose checksum is wrong are `Error::ChecksumMismatch { clip, expected, actual }` and nothing is written | Trusting the file's size or mtime: a flipped byte would pass. Writing first and checking after: a bad file would sit in the cache |
| Load | `Store::load(clip) -> LoadedClip { clip, dataset, license, attribution, audio, segments }`, decoding PCM16 mono WAV only. It ensures first, so a corrupt cache file is repaired, then decodes | Returning bytes only: every test would decode on its own. A decoder for FLAC and other formats: see open question 3 |
| Fetch report | `Store::ensure_all() -> FetchReport { entries: Vec<FetchEntry { clip, path, outcome }> }` with `Display` one line per clip showing the outcome (`hit`, `fetched`, `refetched`); the whole manifest's licences are checked before the first fetch. This is the report format the Mac run and the nightly job share (8 M4a acceptance) | A per-clip `Result` list: one refused licence should stop the run before any download |
| Errors | `Error { InvalidManifest { reason }, InvalidPath, LicenseNotAllowed { dataset, license }, UnknownClip, ChecksumMismatch { clip, expected, actual }, InvalidWav, InvalidSynth, Fetch, Io }`, `#[non_exhaustive]`, own type. | Reusing `voco_core::Error`: no core dependency here |
| WAV | `write_wav(&Audio) -> Vec<u8>` and `read_wav(&[u8]) -> Result<Audio>`: 44-byte header, PCM16 mono only; stereo, 8-bit, float and truncated files are `InvalidWav`; writing clamps to the 16-bit range | The `hound` crate: about eighty lines of our own code do this and keep the dependency count down |
| Synthetic clips | `synthesize(&SynthSpec) -> Result<Synth { audio, segments }>`: deterministic (seeded xorshift, no `rand`) faint noise floor plus harmonic bursts over the requested ranges; ranges must satisfy `start < end <= total` (`end == total` allowed). `segments` are exactly the requested ranges, labelled `Speech`. One 3 s, 16 kHz clip with bursts at 0.5 to 1.2 s and 1.8 to 2.6 s is checked in as `tests/fixtures/tone-bursts-16k.wav` (96 KB) with `tests/fixtures/manifest.toml` (licence CC0-1.0: generated by us); a test requires the file to equal a fresh generation byte for byte | Committing downloaded audio: the task forbids it, and the licence and size questions go away with generated data. A binary blob nobody can regenerate: the byte-for-byte test makes drift visible |

## Implementation decisions (orchestrator, 2026-12-15, and the implementer)

| Item | Choice | Rejected alternative, and why |
|---|---|---|
| Where `voco-fetch` lives | In `voco-testdata` behind a cargo feature until `voco-cli` exists, then it moves. Not built in this PR; it comes in M4b on our own HTTPS client (see "hf-hub is blocked") | Creating `voco-cli` now for one binary: a crate with a single binary and no other content |
| Clip format | The fetch step converts each pinned clip once to 16 kHz mono PCM16 WAV; the manifest checksums the converted file, so the loader only reads WAV | Checksumming the source and decoding at load: it puts a decoder in every test run. Decoder crates (fetch feature only) must be MIT, Apache-2.0, BSD, ISC or Zlib; none is added yet |
| SHA-256 | `sha2` 0.11.3 | A hand-written SHA-256 (about sixty lines): the crate is MIT OR Apache-2.0, small, and its digests are what the checksums in the manifest must match |
| Invalid synth spec | New variant `Error::InvalidSynth(String)` for a zero rate or a range that breaks `start < end <= total` | Reusing `InvalidManifest`: a generator spec is not a manifest |
| Dataset id | Must be a plain name (letters, digits, `.`, `-`, `_`, not `.` or `..`), since it is a cache directory name. Clip paths also refuse `:` and NUL besides the rules above | Allowing any string: a dataset id of `../x` would leave the cache like a clip path would |
| Unknown manifest keys | Refused (`deny_unknown_fields`) | Ignoring them: a mistyped `sha256` key would pass as a missing one only by luck |
| Cache writes | Bytes go to `<file>.<pid>.<n>.part` (a name of its own per write, so two threads filling one clip do not share it), then rename over the file; the temp file is removed if the write or rename fails | Writing in place: a crash would leave a half file that the checksum would then repair, but readers would see it meanwhile. One fixed `<file>.part`: two writers at once rename the same file and the second fails |
| Fixture generator | `cargo run -p voco-testdata --example gen_fixtures` writes `tests/fixtures/tone-bursts-16k.wav`, `hiss-16k.wav` and `manifest.toml` (CC0-1.0); the byte-for-byte test guards drift | A test that rewrites the files: a test must not change the tree |
| Hiss clip (GP, 2026-12-15: keep earshot 2.0.0 for M4, add a hiss case) | `SynthSpec::noise_amplitude` (`f32`, default `0.002`, must lie in `0.0..=1.0`, else `InvalidSynth`) and `with_noise_amplitude`. `hiss-16k.wav`: 1.5 s of white noise at amplitude 0.1 (RMS about 0.058, fifty times the default floor), seed 11, no segments, so its expected label is no speech. `SynthSpec` loses `Eq` (an `f32` field) | A separate `hiss()` generator: a second entry point for what is one parameter. Labelling the hiss with a `Noise` segment: the generator only emits `Speech`, and no segments already means no speech to the VAD check |

### hf-hub is blocked

`hf-hub` 1.0.0 (Apache-2.0) pulls in 331 crates with default features. Checked with `cargo metadata --all-features` against `deny.toml`'s allow list on 2026-12-15, three fail: `colored` 3.1.1 (MPL-2.0, via `xet-runtime`), `option-ext` 0.2.0 (MPL-2.0, via `dirs` and `shellexpand` in `xet-runtime`) and `webpki-root-certs` 1.0.12 (CDLA-Permissive-2.0, via `rustls-platform-verifier` in `reqwest`). `hf-hub` has no feature that drops `hf-xet`. MPL-2.0 is on GP's avoided list and `deny.toml` is protected, so nothing was added. The `hf` feature, `HfFetcher` and the `voco-fetch` binary wait for a decision: a small own HTTPS client against the Hub's file URLs (pinned `resolve/<revision>/<path>`), or GP allowing these licences.

Decided (GP, 2026-12-15, "Go with own client"): the fetch tool uses our own small HTTPS client on the hyper and rustls crates M5 already uses; `hf-hub` is rejected for the licences above. It is built in M4b, not here.

### The bundled manifest has no data yet

Every source the spec names is stored in a form that `Fetcher` (one file per clip) cannot serve without more machinery:

- LibriSpeech `openslr/librispeech_asr`, AMI `edinburghcstr/ami`: parquet shards of 200 to 480 MB each, audio inside as FLAC. One shard is more than the 200 MB budget for the one-off download.
- LJSpeech `keithito/lj_speech` and VCTK `CSTR-Edinburgh/vctk`: only a loader script on `main`; the audio is on the `refs/convert/parquet` branch as 460 to 490 MB shards.
- MUSAN: no repository by its authors on Hugging Face (OpenSLR 17 hosts it); the Hub copies found are third-party, so their licence and provenance are not vetted.

Pinning a few dozen clips needs a parquet reader with range requests, a FLAC decoder and the converter, each with a licence check, and the HTTPS client above. That is a task of its own. The bundled manifest stays `schema = 1`. The two tests that need it filled, `lists_the_datasets_the_spec_names_for_use` and `clips_carry_labelled_speech_for_the_vad_sets`, moved to `tests/bundled_real_data.rs` and skip unless `VOCO_REAL_DATA` is set (GP, 2026-12-15: "split tests is fine"); M4b fills the manifest and makes them pass.

AMI terms, read 2026-12-15: the corpus page (https://groups.inf.ed.ac.uk/ami/corpus/license.shtml) says CC BY 4.0 and adds nothing; the Hugging Face card says `cc-by-4.0` with empty "Licensing" and "Terms of usage" sections. The page it links as "Ethics and consent forms" (https://groups.inf.ed.ac.uk/ami/corpus/ethicsandconsent.shtml) names ethics safeguards in the project contracts and links the contract text and a blank consent form as documents; those two were not read. AMI is therefore not yet shown to be "CC BY 4.0 with nothing extra", and is left out until they are.

## Dependencies

Checked with `cargo info` on 2026-12-15. `sha2`, `toml` and `serde` are added; `hf-hub` is not (see above).

| Crate | Version | Licence | Use |
|---|---|---|---|
| `sha2` | 0.11.3 | MIT OR Apache-2.0 | SHA-256. https://crates.io/crates/sha2 |
| `toml` | 1.2.3 | MIT OR Apache-2.0 | manifest. https://crates.io/crates/toml |
| `serde` (derive) | 1.0.230 | MIT OR Apache-2.0 | manifest. https://crates.io/crates/serde |
| `hf-hub` | 1.0.0 | Apache-2.0 | not added: its tree fails the licence rule; rejected for our own client (GP, 2026-12-15). https://crates.io/crates/hf-hub |

The new transitive crates of `sha2`, `toml` and `serde` are all MIT, Apache-2.0, Unicode-3.0 or a dual licence with one of those (checked with `cargo metadata`).

## Tests

All in `crates/voco-testdata/tests/`, none touches the network or downloads anything; a fake `Fetcher` serves bytes from memory. `hash.rs` (known vectors, padding boundaries), `wav.rs` (round trip within one PCM step, header size, clamp, each refusal), `synth.rs` (length, segments, loudness contrast, determinism and seed, range boundary `end == total` ok and `end > total` refused, noise level: hiss loudness, default floor, `0.0` and `1.0` allowed, just outside and NaN refused), `license.rs` (allowed and avoided lists, case, near misses, custom list), `manifest.rs` (parsing, schema, checksum shape at 63/64/65 digits, path escapes, duplicate ids, `start == end`, labels, revision shape, required fields, licence check), `store.rs` (cache path, first fetch then hit, corrupt, truncated and empty files refetched, wrong-checksum fetch not cached, licence refusal before fetch and with a warm cache, offline use, `ensure_all` twice and its report), `fixtures.rs` (checked-in tone-burst and hiss clips equal the generator, manifest matches, hiss has no speech segments, size cap), `bundled.rs` (licences allowed, no avoided id, URLs and attribution present, clips pinned), `bundled_real_data.rs` (the datasets the spec names, labelled speech present; skipped unless `VOCO_REAL_DATA` is set).

## Open questions for the owner

1. `hf-hub` 1.0.0 fails the licence allow list (see "hf-hub is blocked"). Own HTTPS client, or an exception for MPL-2.0 and CDLA-Permissive-2.0 crates (`deny.toml` is protected)? Answered (GP, 2026-12-15): own client, in M4b.
2. Which source for each dataset, given that none is a plain file per clip? Options: a parquet reader with range requests plus a FLAC decoder in the fetch tool (recommended only if the Hub is the required source); or take the originals from OpenSLR (LibriSpeech 12, LJSpeech from keithito.com, MUSAN 17), which are archives, so fetching a few clips needs the whole archive (hundreds of MB to 11 GB).
3. AMI: read the contract and consent form documents linked from the ethics page before adding it.

## M4b update: direct source URLs and retries

- A clip may carry `url = "https://..."`. `HttpFetcher` fetches it as given instead of the Hub path, under the same rules: HTTPS only (plain http only on loopback), the 64 MiB cap and the SHA-256 check. `Clip::url` is `Option<String>`.
- A dataset may leave out `repo` and `revision` together; then every clip must have a `url`, `Dataset::repo` and `Dataset::revision` are empty, and the cache path is `<root>/<dataset id>/<clip path>`.
- The Hub token goes only to the origin of the Hub base URL, never to a clip URL on another host.
- `HttpFetcher::with_retries(n)` and `with_retry_delay(d)`: up to `n` more attempts after a 429, 500, 502, 503 or 504, a dropped connection, a cut-off body or a timed-out attempt, waiting `d`, then twice as long each time. `new()` makes one attempt; `from_env()` (the `voco-fetch` tool) allows 5 retries from 3 s. The timeout applies to each attempt.
- `HttpFetcher::with_max_retry_after(max)`: a 429 or 503 whose `Retry-After` is a number of seconds waits that long instead of the doubling delay, but no longer than `max` (30 s by default; a value equal to `max` waits `max`). A missing, malformed or HTTP-date `Retry-After`, or one on a 500, 502 or 504, keeps the doubling delay. The doubling continues from where it was whichever wait was used.
- `HttpFetcher::with_idle_timeout(idle)`: a body that sends no data for `idle` (15 s by default) fails as a stalled transfer, which is retried like a timed-out attempt. The wait restarts on every received frame, so a slow but moving download is not cut; a gap of exactly `idle` counts as a stall. The per-attempt timeout still bounds the whole attempt, and the idle timeout does not cover the wait for the response headers.
- AMI is in the bundled manifest (answering question 3): two Mix-Headset meetings from Edinburgh's server, with `speech` and `overlap` segments from AMI's manual annotations, made by `tools/ami_labels.py`.
- FLAC: `read_flac(&[u8]) -> Result<Audio, Error>` decodes 16-bit mono FLAC through `claxon` 0.4.3 (Apache-2.0), and `read_audio` picks FLAC or WAV from the first four bytes; `Store::load` uses `read_audio`. Other widths and channel counts, and a stream whose frames hold fewer samples than its stream info promises, are the new `Error::InvalidFlac`. This replaces M4a's "convert every clip to WAV" choice for sets that ship FLAC, so a pinned file is byte for byte upstream's.

## M4b update: one LibriTTS clip from a tar.gz prefix (provisional)

Provisional until GP approves on GitHub. New public names, all provisional: `ArchiveMember { path, prefix_bytes }` (`#[non_exhaustive]`) and the field `Clip::archive: Option<ArchiveMember>`.

- A clip may carry `member` (the entry's name inside a gzip-compressed tar, exactly as the tar header gives it, for example `./LibriTTS/...`) and `prefix_bytes` (how many bytes from the start of the archive to request). Both or neither; they need the clip's `url` (the `.tar.gz`); `prefix_bytes` is at least 1; `member` is 1 to 256 bytes (a tar name and prefix field) with no NUL. Manifests without them parse as before, with `archive` `None`.
- `HttpFetcher` then sends one GET with `Range: bytes=0-<prefix_bytes - 1>` and accepts only a 206 whose `Content-Range` is `bytes 0-<end>/<total or *>` with `end` exactly `prefix_bytes - 1`, or the whole file when it is shorter (`total == end + 1`). A 200 (the server ignored `Range`) is refused before any body byte is read, and is not retried; a missing or wrong `Content-Range` is refused too. The body is capped at the prefix.
- The prefix is read as gzip (RFC 1952: magic, method 8, reserved flag bits refused, `FEXTRA`, `FNAME`, `FCOMMENT` skipped with names capped at 64 KiB, `FHCRC` checked), inflated with `miniz_oxide` 64 KiB at a time only until the member ends, and walked as tar: 512-byte headers, each header checksum checked, octal sizes (base-256 sizes refused), the POSIX `prefix` field joined to the name only under the `ustar\0` magic. The member must be a regular file. Nothing from the tar is written to disk except the member's bytes, at the clip's own cache path. Errors are `Error::Fetch` naming the cause (too short a prefix, not found, checksum, gzip, deflate).
- The SHA-256 in the manifest is of the extracted member, so the cache, the hit with no request, and the refetch of a corrupted file work as for other clips.
- Host rules: requests to the same archive host are spaced at least 5 s apart in a process (OpenSLR's `robots.txt` asks `Crawl-delay: 5`), and that includes retries. Each attempt opens one connection.
- Bundled: dataset `libritts` with one clip, `libritts-260-123440-000014-000002` (24 kHz PCM16 mono WAV, 421,484 bytes), from `https://www.openslr.org/resources/60/test-clean.tar.gz`, `prefix_bytes = 368640`. The member is the first WAV in the archive and ends 363,612 compressed bytes in (measured); 360 KiB leaves about 5 KB of margin.
