# 148. Send the middle the earlier turns as an input

Status: proposed, 2026-12-23.

## Context

`HalfDuplexEngine` holds one `Mid` for the whole conversation and sent it only
the transcript of each turn. The two Mid crates took earlier turns only from
their config, which is fixed when the `Mid` is built. So the model did not know
what was said before. ADR 0094 and ADR 0140 both named a history input in
`voco-core` as the way to change that.

This is provisional until the project owner accepts the new public name.

## Decision

- **Shape.** `MidInput::History(History)` wraps the existing opaque type, as
  `ToolResult(ToolResult)` does. It holds what was said before the user's text
  and not that text. A second one in the same run replaces the first.
- **Who writes it.** The engine, in `Session::answer`. It copies the history
  before `Conversation::end_of_turn`, which adds the current question to it.
- **When.** Only when there is something in it, so the first turn's input is
  what it was.
- **What was heard.** The history comes from `Conversation`, so a reply that
  failed or timed out is in it only as far as the user heard it. Each call of
  `run` starts with an empty history.
- **Order in a request.** System prompt, the config's history, the input's
  history, the user's text. A speculative request takes the history too, so it
  and the final one are equal up to the text.
- **Neighbours of one role.** The OpenAI-compatible crate joins them with a
  newline, the text to answer included: after a failed turn, the last entry and
  the new question are both the user's. Some chat templates refuse two messages
  of one role in a row. The config's history is sent as given. The Anthropic
  crate joins nothing, because that API combines such messages itself.
- **No empty tools list.** Both crates leave out the `tools` key when there are
  no tools. An empty list can break a request to vLLM, and with the history it
  would have been sent from the second turn on.
- A request with no history, from the config or the input, and no tools stays byte
  for byte as it was.

## Rejected

- `History { entries: Vec<HistoryEntry> }`: its fields could not grow later
  without breaking callers.
- `Conversation` writes the input, and it carries tools too, as
  `docs/enhancements.md` recommended. The engine runs no tools yet, and the
  engine can add the history without a change to what `ConversationStep` means
  for its other callers.
- Sending an empty history on the first turn: every Mid would see a new input
  that says nothing.
- Building the Mid again for each turn: it drops the HTTP client and its open
  connections.
- A wrapper around the Mid that collects the turns: it is never told how much of
  a reply was heard. It stays the fallback if the name is refused.
- A shared handle that the caller updates between turns: each Mid crate would
  need one of its own, and the engine, which knows what was heard, sees only the
  `Mid` trait and could not update it. It stays an option for the tools.
- Joining the config's history as well: an existing test pins that it is sent as
  given.
- Leaving neighbours of one role apart for OpenAI-compatible servers: the first
  failed reply would make every later request fail on a server with a strict
  template.

Four of these were options in `docs/enhancements.md` before this change:
`Conversation` as the writer, building the Mid again, the wrapper and the shared
handle. The others, and the reasons against all of them, are the author's own.

## Consequences

- The history has no length limit. In a conversation that outgrows the model's
  context, every later turn fails (`docs/enhancements.md`, "The conversation
  history has no length limit").
- `AdapterMid` leaves the input out, because the wire format has no message for
  it, and `voco-mcp` sessions still send only the user's text. Both are in
  `docs/enhancements.md`.
- A Mid that keeps the conversation itself now also gets it from the engine and
  should use only one of the two.
- When the engine starts to speculate, it has to send the history before the
  partial as well. The Mid crates already take it there.
- Section 3.7 of the spec does not list the input yet.
- `docs/known-limits.md` keeps the 0.2.0 wording, that history and tools are a
  fixed snapshot. The next release's section should name the tools only.
- Revisit: when an engine runs tools; add an input for them beside this one in
  `voco-core/src/types.rs`. That only adds.
- Revisit: if other callers of `Conversation` need the same input; move the few
  lines from `Session::answer` in `voco-engine/src/session.rs` into
  `Conversation::end_of_turn`. Cheap before a release; afterwards it changes what
  `ConversationStep::mid_input` holds.

## Sources

- ADR 0094 and ADR 0140, their `Revisit` lines.
- `crates/voco-core/src/duplex.rs` (`end_of_turn`, `handle`) and
  `crates/voco-core/src/history.rs`.
- Two messages of one role refused, a user's report:
  https://discuss.vllm.ai/t/problem-with-gemma3-and-vllm/2084 (read 2026-12-23).
- "Consecutive `user` or `assistant` turns in your request will be combined into
  a single turn": https://platform.claude.com/docs/en/api/messages (read
  2026-12-23).
- An empty `tools` list sent to vLLM:
  https://github.com/meta-llama/llama-stack/pull/1957 (read 2026-12-23).
