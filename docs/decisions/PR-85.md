## PR #85 — 2026-12-17

Chosen: three fixes in `crates/voco-testdata`, each the recommended option of its `docs/enhancements.md` entry.

1. `read_wav` accepts a `WAVE_FORMAT_EXTENSIBLE` header for mono 16-bit PCM. Rejected (from the entry): converting such files when they are added.
2. The member-name rule that refuses a name of only whitespace is now stated in the error message and in `docs/api-m4a.md`. Rejected (from the entry): dropping the `trim()`, because such a name cannot be a real tar member.
3. `HttpFetcher` reads `Retry-After` in its IMF-fixdate form with our own parser of about thirty lines, waiting against the system clock and capped by `max_retry_after`. Rejected (from the entry): a date crate such as `httpdate`, a dependency for a few lines. Rejected for now (author's own): reading the obsolete RFC 850 and asctime forms. RFC 9110 section 5.6.7 says "A recipient that parses a timestamp value in an HTTP field MUST accept all three HTTP-date formats", so this is a known non-conformance, recorded in `docs/enhancements.md`. Such a value falls back to the doubling delay, which is safe, and nothing here shows a host sending those forms.

Revisit: if a host sends RFC 850 or asctime dates, add those forms in `http.rs`. The parser is private, so this is cheap. The weekday name is not checked against the date; check it only if a malformed date ever matters.

Sources: RFC 9110 section 5.6.7 (https://www.rfc-editor.org/rfc/rfc9110#section-5.6.7, IMF-fixdate, and the rule that recipients accept the obsolete forms) and section 10.2.3 (Retry-After); Microsoft's WAVEFORMATEXTENSIBLE reference (https://learn.microsoft.com/en-us/windows/win32/api/mmreg/ns-mmreg-waveformatextensible, `cbSize` 22, the PCM sub-format GUID); `docs/enhancements.md` entries "WAV files with an extensible header are refused", "An archive member name of only whitespace is refused" and "Retry-After as an HTTP date".
