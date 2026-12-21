## PR #122 — 2026-12-21

Crate metadata for crates.io readiness (GP asked for all three repositories). Added description, keywords, categories, repository and readme through the workspace; `publish = false` and all crate names unchanged. Rejected: adding `rust-version` now, since no older compiler was tried (author's own reasoning), and writing the README install section before the publish set and version are decided.
- Names: all 14 `voco-*` names were free on crates.io on 2026-12-21 (index lookups), so no rename is needed, unlike rcad-kernel.
  Revisit: if a name is taken before publish, the rename is the `name` line of that crate's Cargo.toml (dependents use `package =` or path keys).
