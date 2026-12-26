//! Keeps secrets out of `Debug` output and errors.

/// Stands where a secret is left out.
pub(crate) const HIDDEN: &str = "[hidden]";

/// `address` without what may be a secret: all before its last `@`, where a user name and a
/// password stand, and all after its first `?`.
pub(crate) fn address(address: &str) -> String {
    let is_scheme = |start: &str| start.bytes().all(|b| b.is_ascii_alphanumeric());
    let (scheme, rest) = match address.find("://") {
        Some(end) if is_scheme(&address[..end]) => address.split_at(end + "://".len()),
        _ => ("", address),
    };
    let server = rest.rfind('@').unwrap_or(0);
    let query = rest.find('?').unwrap_or(rest.len());
    let Some(shown) = rest.get(server..query) else {
        // The `@` is after the `?`, so it is not clear where a password would end.
        return format!("{scheme}{HIDDEN}");
    };
    let before = if server > 0 { HIDDEN } else { "" };
    let after = if query < rest.len() { "?[hidden]" } else { "" };
    format!("{scheme}{before}{shown}{after}")
}
