## PR # — 2026-12-20

Chose a stdlib Python http.server fixture over a second Rust server (a Rust server would share our assumptions). Rejected: network downloads (flaky, offline CI).
Revisit: if CI images lack python3; replace the fixture with a tiny hyper test server.
