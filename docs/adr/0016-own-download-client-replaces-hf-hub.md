## PR #16 — 2026-12-15

Chosen: document `noise_amplitude` as a linear fraction of full scale (the peak of uniform white noise), matching the code; GP kept the name (2026-12-15). Rejected: renaming it to `noise_peak` or taking decibels, which would change the public API of a just-merged crate for no gain (the author's own reasoning). Revisit: if callers want a level in dBFS, add a `with_noise_dbfs` setter beside it; additive.

Chosen: spec section 8 drops `hf-hub` and `voco-fetch` for M4a in favour of our own download client, and gains an M4b row (GP: "Do it now", 2026-12-15). M4b takes the download half of M4a's checks, since M4a (#14) shipped the manifest, loader and generated clips only. Rejected: rewriting M4a's acceptance column, which GP did not ask for. The `hf-hub` line in the licence list (section 14 of the questions) stays, as a record of what was read. Revisit: when M4b lands, tick it in plan.md; the spec row needs no change.
