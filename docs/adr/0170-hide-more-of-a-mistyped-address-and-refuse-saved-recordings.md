# 170. Hide more of a mistyped address, and refuse saved recordings below 8000 Hz

Status: accepted, 2026-12-26.

## Context
`HttpFetcher` hid what stands before an `@` and after a `?` in an address. A mistyped address could still show a user name, a password or a token: the refusal of plain http named what it read as the host, and a missing `@` left nothing to hide by. What follows a `#` was not hidden in `Debug`; errors left it out only because they were made from the parsed address, which loses it. `voco-mic-test --from` took any sample rate, so a small file with a very low rate grew too large when converted for the model.

## Decision
- **The server** of an address, which is what follows the last `@`, or `://` without one, must be written as `host`, `host:port` or a bracketed IPv6 address. Otherwise only the scheme is shown. Without a scheme and an `@`, an address with a `:` is hidden whole.
- **What follows a `#`** is hidden. If an `@` follows the `#`, only the scheme is shown.
- **A plain-http address to another host**, which is never requested, is shown up to its server, in errors and in `Debug`.
- **Errors of a download** are made from the address as given, by the same rule as `Debug`.
- **A saved recording below 8000 Hz** is refused, the same limit as for `voco talk`.

## Rejected
These are the author's own.
- Changing the shared `hidden.rs` of five crates here: it changes what four other crates show, which this fix does not need. See `docs/enhancements.md`.
- Showing no address in the refusal: the reader could not tell which address was refused.
- Hiding the server name too: the same, for every correct address.
- Refusing such an address in `with_base_url`: it returns no error, so this would change a public signature.
- Limiting the rate in `Resampler`: it would change what the library accepts.

## Consequences
- A server name with other than ASCII letters, digits, `-`, `.` and `_` is hidden.
- The path of a refused plain-http address is no longer there to read.
- A user name or key where the server name belongs, and `name:1234` with a password of digits, cannot be told from a server and are shown.
- Over `https`, or to this host, a password or key that reads as part of the server name or the path, because an `@`, `?` or `#` is missing or mistyped, is shown.
- Revisit: the other crates should hide the same; move the rule into `hidden.rs` in all five copies. Cheap, no name changes.
- Revisit: a real microphone gives less than 8000 Hz; lower `LOWEST_RATE` in `recordings.rs`. Cheap.

## Sources
- [RFC 3986, section 3.2](https://www.rfc-editor.org/rfc/rfc3986#section-3.2), the parts of an authority.
- [http.rs](../../crates/voco-testdata/src/http.rs), [recordings.rs](../../crates/voco-mic-test/src/recordings.rs).
- [ADR 0160](0160-hide-secrets-in-debug-and-errors.md).
