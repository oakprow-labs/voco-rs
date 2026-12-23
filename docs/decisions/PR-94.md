## PR #94 — 2026-12-18

Chosen (provisional; the crates are unpublished, so every name is cheap to rename):
- Both Mid crates take `history: Vec<HistoryEntry>` and `tools: Vec<serde_json::Value>` on their config, empty by default, with setters. They are a fixed snapshot per Mid.
- Tools are sent as given, in the given order, never sorted. The same tools in another order give a different body. This is the author's choice: the order is the caller's to set, and a silent sort would hide it.
- With history or tools, the body is written in a fixed order: options, tools, system, history, then the user message last. The body ends with the user text and `}]}`, so a speculative and a final request are equal before the text.
- With neither, the body is exactly the M5 body (keys alphabetical), with no breakpoint.
- Anthropic puts one `cache_control: {"type":"ephemeral"}` on the last block before the user text: the last history message, else the system block, else the last tool.
- The OpenAI-compatible crate sends no breakpoint, only the stable order.
- Entries with empty text are dropped, because the Anthropic docs say empty text blocks are not cacheable.
- An interrupted agent entry is sent as a plain assistant message.

Rejected:
- A `MidInput` variant carrying per-turn history: it is a core change and too large for this review; it is recorded in enhancements. It also reopens the M5 rule that the Mid does not own history (author's own alternative).
- A voco tool type: each provider spells tools differently, and the crates never read a tool's contents (author's own).
- Sorting tools by name (author's own).
- One layout for every request: it would change today's bodies and break the no-history guarantee.
- Anthropic top-level automatic `cache_control`: Bedrock answers 400 to it, and it moves the breakpoint onto the last block, which is the changing user text.
- Counting tokens to skip the breakpoint under the minimum: no tokenizer is available. A short prompt is processed uncached without an error.

Revisit: if `Conversation` needs per-turn history, add the `MidInput` variant and have the crates read it. The config fields can stay as the starting snapshot, and the change is cheap because the names are unpublished. Revisit the two body layouts, merging them into one, if no one depends on the M5 byte order; the change is in `plain_body` and `prefix_body` of each crate's lib.rs. Measure the hit rate once `cache_read_input_tokens` is read from `message_start` into `Usage` or a counter.

Sources:
- Anthropic prompt caching, read 2026-12-18 (about the first 100,000 of 166,405 characters): https://platform.claude.com/docs/en/build-with-claude/prompt-caching. It gives the prefix order tools, system, messages up to the block; the cache_control shape; placement on tool, system and content blocks; the Bedrock 400 for the top-level field; empty text blocks not cacheable; the 512-token minimum for Sonnet 5.5, Haiku 5.5 and Opus 5.5; and the hit signal.
- docs/spec.md section 3.4 item 7 (line 135) and the 6.4 prefix-cache notes (line 290).
- docs/api-m8b.md "Prefix-cache-friendly prompt".
- crates/voco-mid-anthropic/src/lib.rs `prefix_body` and crates/voco-mid-openai-compat/src/lib.rs `prefix_body`.
- crates/voco-core/src/history.rs:112-135 (`Role`, `HistoryEntry`).
