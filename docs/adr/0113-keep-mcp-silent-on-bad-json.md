## PR #113 — 2026-12-20

Chose to pin the current behaviour for a malformed JSON line (no reply, session continues) and record the missing -32700 in docs/enhancements.md. Rejected: an `#[ignore]`d test asserting the spec behaviour (a skipped test is an alarm switched off) and a reader shim now (more than a small change; the shim is recorded as the option).
Revisit: a client that needs the parse error; wrap the transport in `McpServer::serve` and flip the pinned test.
