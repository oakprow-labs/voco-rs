# Test changes

Why existing tests were changed. Newest last. Add an entry whenever a pull
request weakens an assertion, changes an expected value or removes a case, and
flag it at the top of the PR description.

The M1, M2 and M4 test suites were written before their implementations,
which made them pass without edits.

## M4a: two bundled-manifest tests moved behind `VOCO_REAL_DATA`

`lists_the_datasets_the_spec_names_for_use` and
`clips_carry_labelled_speech_for_the_vad_sets` moved from
`crates/voco-testdata/tests/bundled.rs` to `tests/bundled_real_data.rs`. Their
assertions are unchanged; each now starts with a guard that returns early,
printing a note, unless the environment variable `VOCO_REAL_DATA` is set. They
need a bundled manifest with real pinned clips, which needs a fetch tool and a
decided clip source; that work is the later real-data milestone in
[plan.md](plan.md) (GP, 2026-12-15: "split tests is fine"). A cargo feature was
not used as the gate because CI runs `--all-features`, which would turn it on.
The other three bundled tests stay in `bundled.rs`.

## M7 part 1: tests revised after the implementation started

These tests were committed failing and then changed on the same branch before
the pull request opened. None of them had merged.

- `crates/voco-audio/tests/far_end.rs`: the first version advanced the fake
  device by `STEP * n`, which fires `n + 1` ticks, and expected the tap to
  equal `device.output()`. The fake shows a buffer in `output()` only once the
  next tick is due, while the tap sees it when the callback runs, so the tap
  always held one buffer more. A `fire(device, ticks)` helper now fires
  exactly `ticks` ticks. In `at_the_capture_rate_...` the equality became
  `tapped.len() == 640`, `tapped[..480] == output`, `tapped[..400] == audio`
  and `tapped[400..]` all zero, which still pins all 640 samples. In
  `at_the_device_rate_...` a prefix and a length check first replaced the
  equality; a later commit fires one more tick after draining so `output()`
  holds every buffer the tap saw, and the test compares the whole tap again.
- `crates/voco-core/tests/{barge_in,full_duplex,heard_text}.rs`: helpers that
  unwrapped (`speaking`, `hello_world`, `tracker` and others) now return
  `Result` and are renamed `*_or_error`. clippy.toml's
  `allow-unwrap-in-tests` covers `#[test]` functions and `#[cfg(test)]`
  modules, not free helper functions in an integration test file, so the
  workspace's `unwrap_used = "deny"` refused them. Assertions are unchanged.
- `crates/voco-core/tests/heard_text.rs`,
  `a_chunk_of_zero_frames_is_heard_with_the_audio_before_it`: expected a
  leading zero-frame chunk heard at `PlayedUpTo(0)`; it now expects nothing
  there and the chunk heard at `PlayedUpTo(1)`. Nothing has played at sample
  0, and `nothing_is_heard_at_sample_zero` already states that rule; review
  found that the old expectation put unheard text into the history on an
  interruption at sample 0.

## M8: tests revised after the implementation started

These tests were committed failing and then changed on the same branch before
the pull request opened. None of them had merged.

- `crates/voco-core/tests/overlap_classifier.rs`: `classify` takes
  `stopped: bool, since_confirmed_ms` in place of `silence_ms: Option<u64>`,
  so every call changed shape (`None` became `false, 0`, `Some(t)` became
  `true, t`); the expected classes are unchanged. Review found that a
  wordless sound that never stopped held the pause for ever (spec 3.6 step 5
  counts the timeout from confirmation).
- `crates/voco-core/tests/overlap.rs` and `overlap_acceptance.rs`: the timeout
  cases now expect the resume 2000 ms after confirmation at 500 ms (at 2500
  ms, held at 2499) instead of 2000 ms after a stop at 800 or 900 ms (2800,
  2900). `the_timeout_counts_from_the_last_stop` became
  `the_timeout_counts_from_confirmation_across_a_restart`, which expects the
  resume at 2500 ms while the second segment is still voiced, where the old
  test expected nothing.
- `confirmation_in_a_later_segment_starts_the_timeout_there` was added and
  removed in the same review round: a stop before confirmation always
  decides the overlap, so the case cannot be reached.

## M5a part 1: one MCP test revised after the implementation started

Committed failing and changed on the same branch before the pull request
opened; it had not merged.

- `crates/voco-mcp/tests/sessions.rs`: `missing_arguments_are_a_protocol_error`
  became `missing_arguments_are_a_tool_error_and_start_no_turn`. It expected a
  JSON-RPC `error` object for `send_text` without `text`; rmcp 3.14.0 reports
  argument errors as a tool result with `isError: true`, which is also what
  MCP clients show to the model. The test now asserts `isError` and that the
  session is still `idle` with no events, so it checks more than before. The
  choice is recorded in [api-m5a.md](api-m5a.md), "Errors".

## Retry-After: the example date is now a valid value

`only_delta_seconds_are_read` (inline in `crates/voco-testdata/src/http.rs`) and
`an_unusable_retry_after_falls_back_to_the_doubling_delay`
(`tests/http_fetch.rs`) used `Wed, 21 Oct 2015 07:28:00 GMT` as a value the
fetcher cannot use. It is a well-formed IMF-fixdate, which is now read, so both
tests use unreadable date forms instead (the RFC 850 form
`Wednesday, 21-Oct-15 07:28:00 GMT`, an asctime form and an IMF-fixdate with no
`GMT`). Their assertions are otherwise unchanged. The date itself is now tested
in `http::tests`.

## PR 92: resampler phase limits

`the_phase_limit_and_one_over_both_match_a_direct_windowed_sinc`
(`crates/voco-audio/tests/resampler.rs`, added in #88) used the pair 3 to 3000
as its far case. Upsampling now stops at 2560 phases, so that case is 3 to
2560. The assertion is unchanged. A new test,
`upsampling_of_up_to_2560_phases_is_accepted_and_one_over_is_invalid`, covers
the new limit at, and one over, its edge.

## AG-UI partial transcripts

Two tests in `crates/voco-agui/tests/transcript.rs` asserted that an Stt
partial produces nothing, which the new `voco.transcript` with `final: false`
reverses. `partials_and_other_stt_events_produce_nothing_and_open_no_run` is
now `other_stt_events_produce_nothing_and_open_no_run`: its two partial cases
are removed, the other four events and assertions are unchanged.
`partial_of_a_new_turn_does_not_cancel_the_open_run` is removed. Their
replacements are in `tests/partials.rs`: a partial of a new turn opens its run
(cancelling the open one), an empty partial emits nothing and does not cancel
the open run, and the cases for partials are otherwise those of the final.

## Peer-checked state: legend order and weights in `progress_map.rs` (PR #118)

`crates/voco-core/tests/progress_map.rs` gained a state, `peer-checked`
(weight ¾, mid green), between verified and unchecked. No assertion was
weakened and no existing expected value was edited in the test file; the new
tests are `peer_checked_sits_between_verified_and_unchecked` and one added
line in `score_weights_each_state`. What moved is the generated data the tests
compare: the legend of `docs/progress/map-dark.svg` and `map-light.svg` gains
the new colour, and five rows (both streaming middles, the C ABI, the wire
variants and the download client) go from verified to peer-checked, so the
overall score goes from 58% to 55%, `score.svg` follows, Middles goes from
Works to Mostly works in the README's status table, and the Test data,
Bindings and Middles area percentages in the treemaps fall (GP, 2026-12-20:
"keep with tweak").

## PR 65: `played_up_to` takes a turn id

`Conversation::played_up_to` gained a leading `TurnId` argument, so every
existing call in `crates/voco-core/tests` (`barge_in.rs`,
`conversation_speculation.rs`, `full_duplex.rs`, `full_duplex_rates.rs`,
`overlap.rs` and `overlap_acceptance.rs`) now passes the turn the position
belongs to. Expected values are unchanged, and no case was removed. All calls
pass `TurnId(0)` except three in `barge_in.rs`, in
`late_audio_of_the_cancelled_turn_is_not_played` and
`the_next_turn_starts_with_a_fresh_tracker`, which pass `TurnId(1)`: they report
a position in turn 1, and with `TurnId(0)` they would be the stale report that is
now dropped. New cases for the turn id are in `tests/played_turn.rs`.

## The engine's reply half: when a long talker's next turn starts

`speech_past_the_longest_utterance_goes_on_in_new_turns` in
`crates/voco-engine/tests/listening.rs` listed the start times of four turns. A
turn now has a middle and ends when its answer is over, up to one 10 ms tick
after the transcript, so those times moved. The test now checks the time of the
first transcript, which did not move, and that every turn starts 100 ms after
the one before it ended. The four turns and their outcomes are checked as before.

For the same reason, `speech_past_the_longest_utterance_goes_on_after_lost_audio`
in that file moved by one tick. Its first turn ends at 3050 ms, not at 3042 ms, so
the burst that loses audio before the engine looks again comes at 3055 ms (it was
3045 ms), and the next turn starts at 3160 ms (it was 3150 ms). At 3045 ms the
microphone would still be ignored and nothing would be lost. What the test checks
is unchanged: one `CaptureLost`, and the speech goes on in a new turn.

## The `voco` command: real models are no longer refused

`crates/voco-cli/tests/program.rs` lost
`real_models_are_refused_until_they_are_built_in`, which checked that `--stt-dir`,
`--tts-dir` and `--llm-url` ended the program. They work now; what they do is in
`tests/backends.rs` and `tests/real_models.rs`.

`voco_cli::run` takes a function that looks up environment variables, so the calls in
that file pass one. The help must also name the three variables. No other
expected value changed. The helpers `voco`, `binary` and `write_speech` moved to
`tests/support/mod.rs`; the first two now take the variables to set, so that those of
the person who runs the tests change nothing.

## The microphone test's guide deletes a third folder

`only_the_folders_of_the_test_are_deleted_and_without_a_question` in
`crates/voco-mic-test/tests/guide.rs` lists every command of `docs/mic-test.md`
that deletes something. The guide now also deletes `~/voco-recordings`, which its
new command with `--save` makes, so the list has that line too. It is still the
whole list, so any other such command fails the test.

## The full-duplex engine: the harness builds either engine

`Setup`, `build`, `a_middle_or_voice_that_does_not_fit_is_refused` in
`crates/voco-engine/tests/replying.rs` and
`a_new_call_starts_without_the_turns_of_the_last_one` in `tests/memory.rs` now
make their engine with `Engine::new` of `tests/support`, not with
`HalfDuplexEngine::new`. In every existing test file it still makes a
`HalfDuplexEngine`. The new `tests/full_duplex.rs` has those files as modules and
runs all their tests again on a `FullDuplexEngine`. No expected value changed and
no case was removed.

## The full-duplex engine listens during replies

Eight tests hold only for an engine that ignores the microphone during replies, so
they moved from the files that `crates/voco-engine/tests/full_duplex.rs` runs again to
the new `tests/half_duplex.rs`. They still run on the half-duplex engine:

- from `replying.rs`: `the_microphone_is_ignored_until_the_listen_delay_after_the_reply`,
  `an_endless_listen_delay_hears_one_turn` and
  `talk_during_a_reply_is_not_part_of_the_next_utterance`;
- from `failures.rs`: `the_microphone_is_ignored_after_a_failed_reply_that_was_heard`;
- from `listening.rs`: `talk_during_a_slow_transcript_is_ignored`,
  `talk_not_yet_read_when_the_transcript_comes_is_ignored`,
  `audio_lost_while_the_microphone_is_ignored_does_not_matter` and
  `speech_past_the_longest_utterance_goes_on_in_new_turns`.

Seven of them are unchanged. `audio_lost_while_the_microphone_is_ignored_does_not_matter`
differs in one line: it calls `out.capture_lost()` instead of `capture_lost(&out)`. The two
helpers `fails_late` and `capture_lost` moved to `tests/support/mod.rs`, as more than one
file uses them now. `fails_late` has shorter paths there and `capture_lost` is now a method.
Both do the same as before. Four tests that stayed in `listening.rs` have the same change of
call. None of these tests has a new expected value.

What the full-duplex engine does instead is in `tests/overlap.rs`.

Three cases of `tests/echo.rs` changed, as this engine now listens during replies:

- `a_gap_on_either_side_empties_both_and_starts_the_canceller_afresh`: audio lost during
  a reply is now reported, at 2960 ms. It was lost without a report.
- `a_refusal_once_the_user_is_done_harms_no_turn`: the refusal at the end of the reply is
  reported at 6650 ms, not at 6647 ms, because the microphone is read once every 10 ms
  and no longer also at the end of a turn.
- `the_agents_own_voice_is_taken_out`: with the canceller that takes nothing out, the
  engine would stop for its own voice. That case now asks for 300 ms of sound, more than
  the voice lasts. Its expected values are the same.

## An interruption becomes the next turn

`three_words_interrupt_at_once_and_two_when_they_have_lasted` in
`crates/voco-engine/tests/overlap.rs` expected the rest of the interrupting speech to be
ignored. It is now the next turn, so the test expects one more start, at the time of the
interruption, and one more outcome. That outcome is a failure of the speech-to-text stage,
because the stage of this test never gives a final. What it says about the interruption, the
history and the audio played is unchanged.

`overlaps`, a helper in that file, ignores the new fields of `EngineEvent::Overlap`.

## A short interruption is the next turn too

Four tests in `crates/voco-engine/tests/overlap.rs` expected that nobody answers an
interruption that is over by the time it is known to be one. It is now the next turn:

- `an_interrupted_reply_is_kept_as_far_as_it_was_heard`: one more outcome, `Completed`,
  and "stop" with its answer at the end of the history.
- `speech_that_waited_for_the_transcript_of_the_turn_can_interrupt`: it checked that
  `Interrupted` is the only outcome. It now checks that this is the first one, and when the
  next turn starts and with which words. How that turn ends is left out: the stage of this
  test never does.
- `a_second_sound_that_waited_leaves_the_stage_the_time_between_the_two`: the next turn starts
  with the interruption, 10 ms earlier than the second sound alone did, and has the words of
  both sounds.
- `what_the_user_says_after_an_interruption_and_a_pause_is_the_next_turn` has a pause of
  340 ms, which is shorter than the hold. "stop" and what follows are now one turn, with the
  id 1 and not 2, that starts with the interruption. The test is now called
  `what_the_user_says_after_an_interruption_and_a_short_pause_is_part_of_the_next_turn`. Its
  scripted stage gave the final the same number as the partial, so the engine refused it. That
  did not matter while the run was dropped; the test now uses the helper `words`, which numbers
  them right.

What these tests say about when and how a sound is judged, and about the audio of the first
reply, is unchanged.

Some helpers of `interruption.rs` and `overlap.rs` moved to
`crates/voco-engine/tests/support/interrupting.rs`, as `short_interruption.rs` uses them too.

## A refused command line hides what follows an `=`

`an_unknown_command_or_flag_is_refused_by_name` in `crates/voco-cli/tests/args.rs` expected
`unknown flag --in=q.wav`. It now expects `unknown flag --in=[hidden]`. `voco` no longer
repeats what follows an `=`, whatever the name before it, because it may be a key.

## A sound over a reply that fails is the next turn

`a_turn_that_fails_in_a_pause_ends_like_any_other` in `crates/voco-engine/tests/overlap.rs`
expected that nothing comes of a sound over the reply if the middle or the voice fails before
it is known what the sound is. This recorded a bug: a finished sentence was lost in the same
way. The sound is now the next turn, so three of the four cases expect one more outcome. It is
a timeout of the speech-to-text stage, because the stage of this test never gives a transcript.
The fourth case, in which the speech-to-text stage itself fails, is unchanged, and so is what
the test says about the time of the failure, the history and the audio played.

## A server address with a user name or a password is refused

Two tests had such an address as one that is accepted. The HTTP client leaves both out of
the request and writes them to its debug log, so the address is now refused.

- `an_address_that_names_a_server_is_taken` in
  `crates/voco-mid-openai-compat/tests/address.rs`: its two addresses with `me:secret@`
  are now in the new test `a_user_name_or_a_password_is_refused`.
- `an_address_that_is_not_valid_is_refused_before_the_talk` in
  `crates/voco-cli/tests/backends.rs`: the accepted address with the highest port, 65535,
  no longer has `me:secret@` in it. What the test says about the port is unchanged.

## The message of `voco bench` about clips without a reply

It said "got no whole reply", which did not say what had happened or where to look. Three tests
in `crates/voco-cli/tests/bench.rs` expect the new text:
`turns_that_were_not_completed_are_counted_and_named`,
`an_empty_reply_is_counted_as_not_completed_and_named` and `a_clip_without_speech_has_no_turn`.
The numbers in the message, the exit code and the rest of each test are unchanged.

## What `HttpFetcher` shows of an address with a broken server name

`an_error_without_an_answer_hides_the_secrets_of_the_base_address` in
`crates/voco-testdata/tests/fetch_secrets.rs` expected `bad URL "https://[hidden]@a b/datasets/`
for the address `https://me:secret@a b`. It now expects `bad URL "https://[hidden]"`: what
follows the last `@` is shown only if it is written as a server, because it may be a password
when two parts of an address have been swapped.

## The credits name the Apache License 2.0

The project's licence changed from the PolyForm Shield License 1.0.0 to the Apache License 2.0.
`the_built_program_prints_the_credits` in `crates/voco-cli/tests/program.rs` asserted that
`NOTICE` holds the `Required Notice:` line, which only the earlier licence asks for. It now
asserts that `NOTICE` names the Apache License, Version 2.0 and says that it covers the code
only. The assertion that the program prints `NOTICE` unchanged is as it was.
