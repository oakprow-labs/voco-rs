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
