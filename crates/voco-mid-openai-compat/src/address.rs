//! Refuses a server address that the HTTP client would not use as it is given.

use std::net::Ipv6Addr;

use hyper::Uri;
use voco_core::Error;

/// Checks the whole address of a request, `address`, with the path that was added to it. The error does not repeat it, because it may hold a password.
pub(crate) fn check(address: &str) -> Result<(), Error> {
    let refuse = |why: &str| Error::Unsupported(format!("the server address is not valid: {why}"));
    let uri = Uri::try_from(address).map_err(|e| refuse(&e.to_string()))?;
    let (Some("http" | "https"), Some(authority)) = (uri.scheme_str(), uri.authority()) else {
        return Err(refuse("it does not start with http:// or https://"));
    };
    let host = authority.host();
    if host.is_empty() {
        return Err(refuse("it names no server"));
    }
    // The path would be behind them. `uri` has no fragment, as the parser drops it.
    if address.contains(['?', '#']) {
        return Err(refuse(
            "it has a query or a fragment, which is not supported",
        ));
    }
    if host.contains(['[', ']']) && !is_ipv6(host) {
        return Err(refuse("it has brackets without an IPv6 address in them"));
    }
    let server = authority.as_str().rsplit('@').next().unwrap_or_default();
    // The client would use port 80 or 443 instead, or leave out text in front of the port.
    if !is_port(server.strip_prefix(host).unwrap_or_default()) {
        return Err(refuse("its port is not a number up to 65535"));
    }
    // The client would not send them, but write them to its debug log.
    if authority.as_str().contains('@') {
        return Err(refuse(
            "it has a user name or a password, which is not supported",
        ));
    }
    Ok(())
}

/// Whether `rest`, all that follows the host, is empty, `:`, or `:` and the digits of a port.
fn is_port(rest: &str) -> bool {
    let Some(port) = rest.strip_prefix(':') else {
        return rest.is_empty();
    };
    // `parse` alone would take a `+` too.
    port.is_empty() || port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok()
}

/// Whether `host` is an IPv6 address in brackets. The name of an interface may follow it after a `%`, as in `[fe80::1%eth0]`.
fn is_ipv6(host: &str) -> bool {
    let inside = host.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
    let address = inside.and_then(|inside| inside.split('%').next());
    address.is_some_and(|address| address.parse::<Ipv6Addr>().is_ok())
}
