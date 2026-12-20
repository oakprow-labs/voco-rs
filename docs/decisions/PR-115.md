## PR #115 — 2026-12-20

Chose a stdlib Python http.server fixture over a second Rust server (it would share our assumptions). Rejected: network downloads (flaky, offline CI).
Revisit: if CI images lack python3; replace with a tiny hyper test server.
