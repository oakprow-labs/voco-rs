# 138. Chunk reply text by rules over characters for a batch TTS

Status: proposed, 2026-12-23.

## Context

A batch text-to-speech backend takes whole phrases, while the middle streams its
reply as text deltas. [Spec 3.4 and 6.5](../spec.md) ask for a chunker between
`MidOutput::TextDelta` and `TtsInput::Text` that cuts at sentence or clause
boundaries, lets the first chunk be short and also flushes on a timeout. It is
pure logic that every batch TTS backend needs, like the turn manager and the
overlap classifier. [Section 7 of the spec](../spec.md) lists no crate for it.

## Decision

- The text chunker is `TextChunker` in voco-core. One phrase is one
  `TtsInput::Text`, so the byte ranges a backend reports (`TtsOutput::Audio` in
  [types.rs](../../crates/voco-core/src/types.rs), `HeardTextTracker` in
  [history.rs](../../crates/voco-core/src/history.rs)) follow from the phrase
  lengths, and `Phrase::range` states them. White space leads the next phrase,
  and no phrase is only white space.
- A sentence ends at `.!?…` followed by white space and a next word that does not
  start in lower case, at `。！？`, or at a line break. The Arabic and Devanagari
  marks that Unicode lists as Sentence_Terminal
  ([PropList.txt](https://www.unicode.org/Public/UCD/latest/ucd/PropList.txt):
  U+061D to U+061F, U+06D4, U+0964, U+0965) need the white space but not the case
  test: those scripts have no case, and a next word such as "iPhone" would hide
  the end. "——" ends one clause, not two.
- No sentence end after a listed abbreviation, a single capital other than "I",
  dotted letters ("e.g.", "U.S.") or a number of up to three digits that starts a
  line. A line starts after a line break, including one already sent, and at the
  start of a reply or of the text after a flush. "etc." is left to the lower-case
  rule.
- A clause cuts from 5 characters for a first phrase (also after `flush`) and
  from 60 later. No phrase is longer than 200 characters, save for the white
  space below. The numbers are ours and unmeasured.
- The timeout is 500 ms since the last delta, through `tick(now)`, and emits all
  waiting text.
- The chunker keeps no emitted text.
- White space that waits alone is neither sent nor dropped: it leads the next
  phrase, so ranges stay right. A run that would fill a phrase is not counted
  against the maximum, so that phrase can be longer than it.

## Rejected

- Cutting at the punctuation at once (the author's own): it splits "3.14" when a
  delta ends at the dot. The cost of the choice made is waiting for the next
  word's first character.
- Judging a list number by the waiting text alone (the author's own): after any
  cut it starts with white space, so "How many? 5." looked like a list.
- A sentence segmentation crate on
  [UAX #29](https://www.unicode.org/reports/tr29/) (the author's own): the choice
  made adds no dependency, and such a crate works on whole text, not on a stream.
- Counting tokens, which is how [the spec](../spec.md) words it ("after N
  tokens"): the chunker cannot count them.
- Timing the timeout from the phrase's first delta (the author's own): a slow
  model would have its sentences chopped.
- Holding back the last word when the timeout emits: it may wait as long as a
  tool call.
- A second copy of the unplayed text. [Spec 3.6](../spec.md) point 5 asks for
  unplayed text to be kept, and `HeardTextTracker` already holds the turn's text
  and the audio's ranges.
- For white space that waits alone (the author's own): sending it, dropping it
  (the ranges [history.rs](../../crates/voco-core/src/history.rs) reads count
  it), or counting it against the maximum, which would send it alone or split the
  word after it.

## Consequences

- The limits of the rules are in [enhancements.md](../enhancements.md), "Text
  chunker: splits are rules over characters, abbreviations are English".
- The maximum counts characters, while an engine may bound phonemes, as
  Kokoro's
  [config](https://huggingface.co/hexgrad/Kokoro-82M/blob/main/config.json) does.
- Revisit: measured first-audio latency or choppy speech with a real TTS; change
  the defaults in `ChunkerConfig::default`
  ([chunk.rs](../../crates/voco-core/src/chunk.rs)). Cheap.

## Sources

[spec.md](../spec.md) 3.4, 3.6, 6.5 and 7;
[chunk.rs](../../crates/voco-core/src/chunk.rs),
[types.rs](../../crates/voco-core/src/types.rs),
[history.rs](../../crates/voco-core/src/history.rs);
[Unicode PropList.txt](https://www.unicode.org/Public/UCD/latest/ucd/PropList.txt),
[UAX #29](https://www.unicode.org/reports/tr29/),
[Kokoro-82M config](https://huggingface.co/hexgrad/Kokoro-82M/blob/main/config.json).
