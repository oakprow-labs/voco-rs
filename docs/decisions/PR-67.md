## PR #67 — 2026-12-16

Chosen: reword the two "spec question 22" citations for AEC alignment in `docs/api-m7.md` to say alignment is open and backend-dependent with no numbered question, and drop the timeout resume of section 3.6 step 5 from "Not in part 1" in favour of a pointer to `docs/api-m8.md` (M8 built it: the Confirmation and Timeout start rows). Also note in `docs/api-m2.md` that the timeout resume it defers was done in M8. Append an `Edit (2026-12-16)` paragraph to `docs/decisions/PR-45.md` instead of rewriting its text. Rejected: inventing a new spec question number for AEC alignment (the author's own alternative): it would change `docs/spec.md`, which is protected and needs GP's OK. Rejected: rewording PR-45.md in place: decisions entries are append-only. `docs/decisions/PR-66.md` "Deferred" is history of why this fix waited and is left as it is.

Revisit: if GP adds a numbered spec question for AEC alignment; point the two api-m7.md lines at it (a docs-only edit, cheap to reverse).

Sources: docs/api-m2.md:47; docs/spec.md:442 (question 22 is AMI consent); docs/api-m7.md:49,53; docs/api-m8.md:17,24; docs/decisions/PR-45.md:9,11; docs/decisions/PR-66.md:7.
