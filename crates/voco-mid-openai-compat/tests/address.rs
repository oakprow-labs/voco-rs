//! Which server addresses are refused when the middle is made, before any request.
#![allow(clippy::panic)]

use voco_core::Error;
use voco_mid_openai_compat::{OpenAiCompatConfig, OpenAiCompatMid};

fn refusal(address: &str) -> Option<Error> {
    OpenAiCompatMid::new(OpenAiCompatConfig::new(address, "m")).err()
}

/// Checks that `address` is refused, and that the reason ends with `why` and does not repeat it.
fn is_refused(address: &str, why: &str) {
    let Some(Error::Unsupported(text)) = refusal(address) else {
        panic!("{address:?} is not refused as unsupported");
    };
    assert!(
        text.starts_with("the server address is not valid: "),
        "{text}"
    );
    assert!(text.ends_with(why), "{address:?}: {text}");
    assert!(!text.contains("secret"), "{text}");
}

#[test]
fn an_address_that_names_a_server_is_taken() {
    // With https:// it also takes root certificates, which not every machine has.
    for address in [
        "http://localhost",
        "HTTP://localhost/v1/",
        "http://localhost:/v1",
        "http://localhost:65535/v1",
        "http://127.0.0.1:8080/v1",
        // An @ behind the name of the server is part of the path.
        "http://localhost/a@b/v1",
        "http://[::1]/v1",
        "http://[::1]:8080/v1",
        "http://[::ffff:127.0.0.1]/v1",
        // A server on the same link, with the name of the interface to it.
        "http://[fe80::1%eth0]:8080/v1",
    ] {
        assert_eq!(refusal(address), None, "{address}");
    }
}

#[test]
fn an_address_that_cannot_be_read_is_refused() {
    for address in [
        "localhost",
        "localhost:8080/v1",
        "http:/localhost",
        " http://localhost",
        "http://",
        "https://",
        "http:///v1",
        "http://me:secret@/v1",
        "http://me:secret@a b/v1",
        "http://localhost/v 1",
        "http://[::1",
        "http://localhost:80:80/v1",
    ] {
        is_refused(address, "");
    }
}

#[test]
fn an_address_without_http_or_https_is_refused() {
    for address in ["", "/v1", "ftp://me:secret@localhost", "httpss://localhost"] {
        is_refused(address, "it does not start with http:// or https://");
    }
}

#[test]
fn an_address_with_a_port_but_no_server_is_refused() {
    for address in ["http://:8080/v1", "https://me:secret@:8080/v1"] {
        is_refused(address, "it names no server");
    }
}

/// The client would send the request, and the key with it, to port 80 or 443 instead.
#[test]
fn a_port_that_does_not_exist_is_refused() {
    for address in [
        "http://localhost:65536/v1",
        "https://localhost:65536/v1",
        "http://localhost:port/v1",
        "http://[::1]:65536/v1",
        "http://[::1]8080/v1",
        "http://me:secret@localhost:65536/v1",
    ] {
        is_refused(address, "its port is not a number up to 65535");
    }
}

/// The client would leave out what is too much, and send the request to port 8080 of the host.
#[test]
fn anything_but_digits_between_the_host_and_the_path_is_refused() {
    for address in [
        "http://[::1]9:8080/v1",
        "http://[::1].example.com:8080/v1",
        "http://localhost:9[::1]:8080/v1",
        "http://localhost:+8080/v1",
    ] {
        is_refused(address, "its port is not a number up to 65535");
    }
}

#[test]
fn brackets_around_anything_but_an_ipv6_address_are_refused() {
    for address in [
        "http://[]/v1",
        "http://[]:8080/v1",
        "http://[%eth0]/v1",
        "http://[zz]/v1",
        "http://[localhost]:8080/v1",
        "http://[127.0.0.1]/v1",
        "http://[::1::2]/v1",
        "http://local[::1]/v1",
        "http://local[host]/v1",
        "http://me:secret@[zz]/v1",
    ] {
        is_refused(address, "it has brackets without an IPv6 address in them");
    }
}

/// The client would leave them out of the request, and write them to its debug log.
#[test]
fn a_user_name_or_a_password_is_refused() {
    for address in [
        "http://me:secret@localhost/v1",
        "http://me:secret@localhost:8080/v1",
        "http://me:secret@[::1]:8080/v1",
        "http://secret@localhost/v1",
        "http://:secret@localhost/v1",
        "http://me:%73secret@localhost/v1",
        "https://me:secret@localhost/v1",
    ] {
        is_refused(
            address,
            "it has a user name or a password, which is not supported",
        );
    }
}

/// The path of the request would end up behind them.
#[test]
fn a_query_or_a_fragment_is_refused() {
    for address in [
        "http://localhost?api-version=1",
        "http://localhost/v1?api-version=1",
        "http://localhost/v1/?key=secret",
        "http://localhost/v1?",
        "http://localhost#x",
        "http://localhost/v1#x",
        "http://localhost/v1/#",
        "http://localhost:65536/v1?api-version=1",
        "https://localhost/v1?api-version=1",
        // Here the rest of the password is one.
        "http://me:secret?x@localhost/v1",
        "http://me:secret#x@localhost/v1",
    ] {
        is_refused(
            address,
            "it has a query or a fragment, which is not supported",
        );
    }
}
