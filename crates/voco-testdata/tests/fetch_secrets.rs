//! Neither `{:?}` nor an error of the fetcher shows the token, or a password in an address.
#![cfg(feature = "fetch")]
#![allow(clippy::expect_used, clippy::panic)]

mod common;
mod http_server;

use std::time::Duration;

use common::*;
use http_server::{Reply, Server};
use voco_testdata::{Error, Fetcher, HttpFetcher, Manifest};

const HUNDRED_MS: Duration = Duration::from_millis(100);

#[test]
fn the_token_is_hidden_but_not_whether_there_is_one() {
    let shown = |token: &str| {
        format!(
            "HttpFetcher {{ base_url: \"https://huggingface.co\", token: {token}, \
             max_bytes: 67108864, max_redirects: 5, timeout: 60s, idle_timeout: 15s, \
             header_timeout: None, retries: 0, retry_delay: 3s, max_retry_after: 30s }}"
        )
    };
    let fetcher = HttpFetcher::new();
    assert_eq!(format!("{fetcher:?}"), shown("None"));
    let fetcher = fetcher.with_token("hf_secret");
    assert_eq!(format!("{fetcher:?}"), shown("Some(\"[hidden]\")"));
}

#[test]
fn what_may_be_secret_in_the_base_address_is_hidden() {
    for (address, shown) in [
        ("https://hub.test/a", "https://hub.test/a"),
        ("https://me:secret@hub.test", "https://[hidden]@hub.test"),
        ("https://hub.test?key=secret", "https://hub.test?[hidden]"),
        ("https://me:secret@x@hub.test", "https://[hidden]@hub.test"),
        ("https://hub.test?key=secret?x", "https://hub.test?[hidden]"),
        ("https://me:secret?x@hub.test", "https://[hidden]"),
    ] {
        let debug = format!("{:?}", HttpFetcher::new().with_base_url(address));
        let shown = format!("HttpFetcher {{ base_url: {shown:?}, token: ");
        assert!(debug.starts_with(&shown), "{debug}");
    }
}

fn message(fetched: Result<Vec<u8>, Error>) -> String {
    match fetched {
        Err(Error::Fetch(message)) => message,
        other => panic!("expected a fetch error, got {other:?}"),
    }
}

/// The error of fetching a clip from `address`, or from the start of an archive there.
fn error(fetcher: HttpFetcher, address: &str, archive: bool) -> String {
    let clip = if archive {
        archive_clip_toml("u", "a.wav", &"0".repeat(64), address, "./a.wav", 10)
    } else {
        url_clip_toml("u", "a.wav", &"0".repeat(64), address)
    };
    let manifest = Manifest::parse(&manifest_text(&url_dataset_toml("direct", &clip)));
    let manifest = manifest.expect("manifest");
    let (dataset, clip) = manifest.clip("u").expect("clip");
    message(fetcher.fetch(dataset, clip))
}

/// Checks the error that starts with `GET`, an address and `why`, where `reply` answers a clip
/// whose address has two secrets.
fn hides(why: &str, archive: bool, fetcher: HttpFetcher, reply: fn() -> Reply) {
    let server = Server::start(move |_| reply());
    let port = server.port();
    let address = format!("http://me:secret@127.0.0.1:{port}/a?key=secret");
    let message = error(fetcher, &address, archive);
    let expected = format!("GET http://[hidden]@127.0.0.1:{port}/a?[hidden]: {why}");
    assert!(message.starts_with(&expected), "{message}");
    assert!(!message.contains("secret"), "{message}");
}

#[test]
fn an_error_of_a_download_hides_the_secrets_of_its_address() {
    let new = HttpFetcher::new;
    hides("status 404", false, new(), || Reply::Status(404));
    hides("redirect without", false, new(), || Reply::Status(302));
    hides("more than 0", false, new().with_max_redirects(0), || {
        Reply::Redirect(302, "/b".into())
    });
    hides("timed out", false, new().with_timeout(HUNDRED_MS), || {
        Reply::Hang
    });
    let impatient = new().with_header_timeout(HUNDRED_MS);
    hides("no response headers", false, impatient, || Reply::Hang);
    hides("status 200 to a Range", true, new(), || {
        Reply::Body(b"x".to_vec())
    });
    hides("bad Content-Range", true, new(), || Reply::Partial {
        content_range: None,
        body: b"x".to_vec(),
    });
    hides("body ended after 1 of 5", true, new(), || Reply::Partial {
        content_range: Some("bytes 0-4/5".into()),
        body: b"x".to_vec(),
    });
}

#[test]
fn an_error_without_an_answer_hides_the_secrets_of_the_base_address() {
    let manifest = good_manifest();
    let (dataset, clip) = manifest.clip("burst-a").expect("clip");
    for (address, start) in [
        (
            "http://me:secret@127.0.0.1:1",
            "GET http://[hidden]@127.0.0.1:1/datasets/",
        ),
        ("https://me:secret@a b", "bad URL \"https://[hidden]\""),
        (
            "ftp://me:secret@hub.test",
            "unsupported URL scheme in \"ftp://[hidden]@hub.test/datasets/",
        ),
    ] {
        let fetcher = HttpFetcher::new().with_base_url(address);
        let message = message(fetcher.fetch(dataset, clip));
        assert!(message.starts_with(start), "{message}");
        assert!(!message.contains("secret"), "{message}");
    }
}

/// A hub may answer with an address that is signed, so that it works without the token.
#[test]
fn an_error_after_a_redirect_hides_the_secrets_of_the_new_address() {
    for (location, start) in [
        ("/b?signature=secret", "GET http://127.0.0.1:"),
        (
            "ftp://me:secret@cdn.test/b",
            "unsupported URL scheme in \"ftp://[hidden]@cdn.test/b\"",
        ),
        (
            "b?signature=secret",
            "unsupported relative redirect \"b?[hidden]\"",
        ),
    ] {
        let server = Server::start(move |request| match request.path.as_str() {
            "/a" => Reply::Redirect(302, location.into()),
            _ => Reply::Status(403),
        });
        let message = error(HttpFetcher::new(), &format!("{}/a", server.url()), false);
        assert!(message.starts_with(start), "{message}");
        assert!(!message.contains("secret"), "{message}");
    }
}

/// The error of fetching from the base address `address`, checked to have neither the user name
/// nor the password in it, and the `Debug` text of the fetcher, checked the same way.
fn keeps_from(user: &str, password: &str, address: &str) -> String {
    let manifest = good_manifest();
    let (dataset, clip) = manifest.clip("burst-a").expect("clip");
    let fetcher = HttpFetcher::new().with_base_url(address);
    let debug = format!("{fetcher:?}");
    let message = message(fetcher.fetch(dataset, clip));
    for text in [&debug, &message] {
        assert!(!text.contains(user), "{address}: {text}");
        assert!(!text.contains(password), "{address}: {text}");
    }
    message
}

/// None of these reaches the network: each is refused as it stands.
#[test]
fn a_mistyped_address_shows_neither_user_name_nor_password() {
    for address in [
        "http://alice/secret@hub.test",
        "http://alice?secret@hub.test",
        "http://alice#secret@hub.test",
        "http://alice:12/secret@hub.test",
        "http://alice:secret.hub.test",
        "http://alice:secret",
        "http://alice:secret/path",
        "http://alice:secret#hub.test",
        "http://hub.test:alice:secret",
        "http://:alice:secret",
        "http://[alice:secret]",
        "http://alice%3Asecret%40hub.test",
        "http://alice;secret",
        "http:// alice:secret",
        "http:///alice:secret",
        "http:/alice:secret.hub.test",
        "http//alice:secret.hub.test",
        "http:\\\\alice:secret.hub.test",
        "alice:secret.hub.test",
        "alice:secret://hub.test",
    ] {
        keeps_from("alice", "secret", address);
    }
}

/// The error of fetching a clip from the base address `address`, checked to have no `secret` in
/// it or in the `Debug` text of the fetcher.
fn keeps_secret(address: &str) -> (String, String) {
    let manifest = good_manifest();
    let (dataset, clip) = manifest.clip("burst-a").expect("clip");
    let fetcher = HttpFetcher::new()
        .with_base_url(address)
        .with_timeout(HUNDRED_MS);
    let debug = format!("{fetcher:?}");
    let message = message(fetcher.fetch(dataset, clip));
    for text in [&debug, &message] {
        assert!(!text.contains("secret"), "{address}: {text}");
    }
    (debug, message)
}

#[test]
fn what_follows_a_hash_is_hidden_after_an_answer() {
    let server = Server::start(|_| Reply::Status(404));
    let address = format!("{}/a#access_token=secret", server.url());
    let message = error(HttpFetcher::new(), &address, false);
    let expected = format!("GET {}/a#[hidden]: status 404", server.url());
    assert_eq!(message, expected);
}

#[test]
fn what_follows_a_hash_is_hidden_in_a_redirect_that_is_refused() {
    let server =
        Server::start(|_| Reply::Redirect(302, "http://cdn.test/b#access_token=secret".into()));
    let message = error(HttpFetcher::new(), &format!("{}/a", server.url()), false);
    let expected = "refusing plain http to http://cdn.test: only loopback may use http";
    assert_eq!(message, expected);
}

#[test]
fn what_follows_a_hash_is_hidden_in_the_base_address() {
    let (debug, message) = keeps_secret("http://alice#secret");
    assert!(debug.contains("\"http://alice\""), "{debug}");
    let expected = "refusing plain http to http://alice: only loopback may use http";
    assert_eq!(message, expected);
    let debug = format!(
        "{:?}",
        HttpFetcher::new().with_base_url("https://hub.test?a=b#secret")
    );
    assert!(
        debug.contains("\"https://hub.test?[hidden]#[hidden]\""),
        "{debug}"
    );
}

/// The `@` may belong to what follows the `#`, so what follows the `@` is not the server.
#[test]
fn an_at_after_a_hash_hides_all_but_the_scheme() {
    let debug = format!(
        "{:?}",
        HttpFetcher::new().with_base_url("https://hub.test/a#token=abc@secret")
    );
    assert!(debug.contains("\"https://[hidden]\""), "{debug}");
}

#[test]
fn a_refusal_of_plain_http_shows_no_more_than_the_server() {
    let (debug, message) = keeps_secret("http://alice:12/secret.hub.test");
    assert!(debug.contains("\"http://alice:12\""), "{debug}");
    let expected = "refusing plain http to http://alice:12: only loopback may use http";
    assert_eq!(message, expected);
}

#[test]
fn what_follows_the_last_at_is_shown_only_if_it_is_written_as_a_server() {
    for address in [
        "http://hub.test@alice:secret/x",
        "https://hub.test@alice:secret/x",
        "http://hub.test@alice;secret",
        "hub.test@alice:secret",
    ] {
        let (debug, message) = keeps_secret(address);
        assert!(!debug.contains("alice"), "{address}: {debug}");
        assert!(!message.contains("alice"), "{address}: {message}");
    }
}

#[test]
fn a_scheme_in_capitals_is_refused_without_its_path_too() {
    let (debug, message) = keeps_secret("HTTP://alice:12/secret.hub.test");
    assert!(debug.contains("\"HTTP://alice:12\""), "{debug}");
    let expected = "refusing plain http to HTTP://alice:12: only loopback may use http";
    assert_eq!(message, expected);
}

#[test]
fn a_server_without_a_host_name_is_hidden() {
    let (debug, _) = keeps_secret("https://:12/secret.hub.test");
    assert!(debug.contains("\"https://[hidden]\""), "{debug}");
}

/// A redirect makes the new address the one that the error names.
#[test]
fn an_error_after_a_redirect_names_the_new_address() {
    let server = Server::start(|request| match request.path.as_str() {
        "/a" => Reply::Redirect(302, "/b?signature=secret".into()),
        _ => Reply::Status(403),
    });
    let message = error(HttpFetcher::new(), &format!("{}/a", server.url()), false);
    let expected = format!("GET {}/b?[hidden]: status 403", server.url());
    assert_eq!(message, expected);
}

#[test]
fn a_refusal_of_plain_http_still_shows_an_address_that_can_hold_no_secret() {
    for (address, shown) in [
        ("http://hub.test", "http://hub.test"),
        ("http://hub.test:8080", "http://hub.test:8080"),
        ("http://[2001:db8::1]:80", "http://[2001:db8::1]:80"),
        ("http://me:secret@hub.test", "http://[hidden]@hub.test"),
    ] {
        let manifest = good_manifest();
        let (dataset, clip) = manifest.clip("burst-a").expect("clip");
        let fetcher = HttpFetcher::new().with_base_url(address);
        let message = message(fetcher.fetch(dataset, clip));
        let expected = format!("refusing plain http to {shown}: only loopback may use http");
        assert_eq!(message, expected);
    }
}

/// The address is read without what follows a `#`, which here is where the `@` stands.
#[test]
fn an_error_of_a_download_hides_what_stands_before_an_at_after_a_hash() {
    let server = Server::start(|_| Reply::Status(404));
    let port = server.port().to_string();
    let address = format!("http://localhost:{port}#secret@hub.test");
    let message = keeps_from(&port, "secret", &address);
    assert_eq!(message, "GET http://[hidden]: status 404");
}
