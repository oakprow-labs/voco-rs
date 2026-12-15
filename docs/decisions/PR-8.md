## PR #8 — 2026-12-15

Chosen: rcad-kernel's docs layout, adapted to voco-rs. `docs/plan.md` is a checklist that points to spec section 8 for the full text; `docs/STATUS.md` and `CHANGELOG.md` are written only at release; decisions go one file per PR from here on. Rejected: renaming `docs/spec.md` to `design.md` to match rcad, because the links in api-m1 to api-m5 and on the in-flight branches would break. Also rejected: backfilling decisions files for #3, #4 and #6, because the api-m* "Chosen in" tables already hold those choices with the rejected alternatives. Layout source: rcad-kernel's `docs/` at origin/gpullela/dev.

Revisit: if voco gets a usable public API, add `docs/usage.md` and a README guide as rcad has. Both are new files, so this is cheap to add.
