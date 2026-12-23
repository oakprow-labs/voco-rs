## PR #77 — 2026-12-16
Docs on `voco-agui`'s event types follow docs/api-m5a.md and the AG-UI field names (camelCase JSON names are quoted in the docs next to the Rust field). Rejected: restating the AG-UI spec in the docs (it would drift; the docs say what the item is and link no external prose), and adding `#![warn(missing_docs)]` here (a lint change is a protected file and belongs to a separate decision). Rejected (author's own): documenting variants only, since fields are part of the wire surface.
Revisit: when `missing_docs` is enforced workspace-wide; add the lint in `[workspace.lints]` with GP's OK.

Sources: docs/api-m5a.md lines 55, 62-63, 65, 68 (types, usage, cancel, mid error, transcript); crates/voco-agui/src/event.rs serde attributes.
