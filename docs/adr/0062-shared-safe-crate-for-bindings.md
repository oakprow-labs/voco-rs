## PR #62 — 2026-12-16

Chosen: a separate safe facade crate, `voco-ffi`, holding the scripted `Session` that was private in `voco-capi` (`crates/voco-capi/src/session.rs`, PR #21), so the Python and Node bindings and the C ABI share one unsafe-free implementation. The crate name follows GP's M3b answer of 2026-12-15, item 4 ("voco-ffi stays unsafe-free"), and the layering of the M3b bindings draft (section 2); the spec names no such crate. The behaviour is unchanged, including the blocking `futures::executor::block_on` in `finish`. `SessionError` becomes `#[non_exhaustive]` with `Display` and `std::error::Error`, per the rule that public enums that may grow are non-exhaustive; `voco-capi` maps an unknown variant to the existing `VOCO_ERR_BACKEND` with its `Display` text rather than adding an error code, and keeps the inner text for the two known variants so no C-visible message changes. `Session` gets a hand-written `Debug` that prints a state summary (flags and queue lengths), not the samples.

Rejected:
- Keeping the session private in `voco-capi` and copying it into each binding (the author's own alternative): the copies would drift and each would need its own golden test.
- Python and Node binding the C surface of `voco-capi` (M3b draft, section 3): loses typed errors and async iteration and costs a C round trip per event.
- Adding a tokio runtime, threads, a `next_event` timeout or callbacks now: already rejected in PR #21 until a real backend or async host needs them; not retried here.
- Putting the session in `voco-core` (the author's own alternative): it would add binding-shaped API (JSON lines, audio by id) to the core, which the bindings draft keeps runtime- and wire-free.
- `#[derive(Debug)]` on `Session` (the author's own alternative): it would print every queued input and output sample, which is useless in a binding's log and can be megabytes.
- Mapping a future `SessionError` variant to a new C error code now (the author's own alternative): error codes are add-only, so a code is added when a real variant needs one.

Revisit: when a real backend or an async host arrives, the runtime and the timeout-based pull go into `voco-ffi`, not `voco-capi`; the C names stay, and `voco-capi` gains new functions for any new signature (add-only). The crate and type names are working names; renaming is cheap until a publish, and nothing is published.

Sources: `crates/voco-capi/src/session.rs` at 8c30911 (the moved module); `docs/decisions/PR-21.md` (runtime, callbacks and blocking `finish`); GP's M3b "Approve all" answer of 2026-12-15, item 4; the M3b bindings draft of 2026-12-15, section 2 (layering) and section 3 (rejected approaches); `docs/spec.md:396` (M3b row); https://doc.rust-lang.org/reference/attributes/type_system.html#the-non_exhaustive-attribute; https://doc.rust-lang.org/std/error/trait.Error.html.

Edit (2026-12-24): the M3b bindings draft named above is a working note that is not in this repository; the decision is unchanged.
