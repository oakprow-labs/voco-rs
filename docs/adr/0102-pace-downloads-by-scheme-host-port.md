## PR #102 — 2026-12-19

Chosen: `host_key` (crates/voco-testdata/src/http.rs, used at the paced `get` loop) keys the archive Pacer on `scheme://lowercased-host:port`, with the scheme's default port (http 80, otherwise 443) filled in and userinfo, path and query dropped. So `https://h`, `https://h:443` and `https://user@H` share one gate; `https://h` and `http://h`, `h:443` and `h:8443`, and different hosts stay separate gates. Private function: no public API, wire format, dependency or existing-test change. This is the recommended option of the enhancements entry "The archive pacing key is the URL authority as written" (docs/enhancements.md, from PR #56, removed here as solved).

Rejected: (1) keying on the host alone, which would pace two services on different ports of one machine together (named in that enhancements entry). (2) Keeping the authority string as written (PR #56, docs/decisions/PR-56.md line 11, which kept it as low priority). (3) Keying on host:port without the scheme (the author's own variant, no source): `https://h:80` and `http://h:80` would then share a gate although they are different endpoints; the scheme costs nothing in the key.

Source for the 5 s host rule: docs/api-m4a.md host rules (OpenSLR robots.txt Crawl-delay 5). Default ports: RFC 9110 section 4.2.1 and 4.2.2 (https 443, http 80), https://www.rfc-editor.org/rfc/rfc9110. Host case-insensitivity: RFC 3986 section 3.2.2 and 6.2.2.1.

Edit (2026-12-19) to PR #56: its kept decision, "the pacing key stays the lowercased URL authority", is replaced by the key above; the text of that entry is unchanged.

Revisit: if a service genuinely needs per-IP pacing (two hostnames resolving to one machine would still get separate gates); key on the resolved address in `host_key`/`Pacer::gate`, cheap to change since the key is private. Hostname aliases are not detected.