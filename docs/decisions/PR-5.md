## PR #5 — 2026-12-15

Chosen: a plan change in spec section 8 with four new milestones (M3b bindings, M4a test data, M5a agent integrations, M6a demo app), a "why not build on an existing framework" section, and a licence rule for dependencies, models and datasets: attribution is fine; non-commercial, share-alike and copyleft are out; Apache, MIT and BSD preferred. Under that rule UniFFI and cbindgen (MPL-2.0) are excluded even as build-time tools, which is why bindings use a hand-written C header and thin wrappers; spec question 18 asks whether that reading is intended. Rejected: building on Pipecat or LiveKit Agents (server-side Python with client-only SDKs), and TEN (its licence forbids running on end-user devices). The existing Rust crates are small and early.

Sources: [PR #5](https://github.com/oakprow-labs/voco-rs/pull/5); [spec.md](../spec.md) sections 2, 6.6, 8 and 9 (questions 16 to 22).

Revisit: the UniFFI and cbindgen exclusion, if the owner reads the rule as not covering build-time tools (spec question 18).
