## PR # — 2026-12-20

Chose hand-written golden lines checked by a separate parser (python3 json.loads) over round-tripping through our own serde, which would agree with itself. Rejected: snapshot files (a regenerate hides a change).
Revisit: if python3 is not available in CI images; move the parse to a vendored second Rust parser.
