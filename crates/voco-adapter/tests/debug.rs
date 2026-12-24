//! Neither `{:?}` nor an error shows a password in an address, or the environment of a child.
#![allow(clippy::panic)]

use std::fs;
use std::path::Path;

use voco_adapter::{AdapterOptions, AdapterStt, ChildCommand, WebSocketLaunch};
use voco_core::Error;

#[test]
fn what_may_be_secret_in_an_address_is_hidden() {
    for (url, shown) in [
        ("ws://127.0.0.1:9000/voice", "ws://127.0.0.1:9000/voice"),
        ("ws://me:secret@[::1]:9000", "ws://[hidden]@[::1]:9000"),
        ("me:secret@localhost", "[hidden]@localhost"),
        ("ws://localhost/?token=secret", "ws://localhost/?[hidden]"),
        (
            "ws://me:secret@a/?token=secret",
            "ws://[hidden]@a/?[hidden]",
        ),
        ("ws://me:secret/x@a", "ws://[hidden]@a"),
        ("ws://me:secret@x@a", "ws://[hidden]@a"),
        ("ws://a/?token=secret?x", "ws://a/?[hidden]"),
        ("ws://me:secret?x@a", "ws://[hidden]"),
    ] {
        let launch = WebSocketLaunch::new(url);
        let shown = format!("WebSocketLaunch {{ url: {shown:?}, connect_timeout: 5s }}");
        assert_eq!(format!("{launch:?}"), shown);
        assert_eq!(launch.url, url);
    }
}

#[tokio::test]
async fn an_error_hides_what_may_be_secret_in_the_address() {
    for (url, shown) in [
        (
            "ws://me:secret@127.0.0.1:1/?token=secret",
            "ws://[hidden]@127.0.0.1:1/?[hidden]",
        ),
        ("wss://me:secret@localhost", "wss://[hidden]@localhost"),
        ("ws://me:secret@a b", "ws://[hidden]@a b"),
    ] {
        let launch = WebSocketLaunch::new(url);
        let started = AdapterStt::start(launch, AdapterOptions::default()).await;
        let Err(Error::Backend(message)) = started.map(|_| ()) else {
            panic!("{url} is not refused");
        };
        let start = format!("adapter: connecting to {shown}: ");
        assert!(message.starts_with(&start), "{message}");
        assert!(!message.contains("secret"), "{message}");
    }
}

#[test]
fn the_values_of_the_environment_are_hidden_but_not_the_names() {
    let command = ChildCommand::new("backend")
        .arg("--fast")
        .env("API_KEY", "secret")
        .env("EMPTY", "");
    assert_eq!(
        format!("{command:?}"),
        "ChildCommand { program: \"backend\", args: [\"--fast\"], \
         envs: [(\"API_KEY\", \"[hidden]\"), (\"EMPTY\", \"[hidden]\")] }"
    );
}

/// `src/hidden.rs` is a private file in five crates, and its copies are changed together.
#[test]
fn the_copies_of_the_file_that_hides_are_the_same() {
    let own = Path::new(env!("CARGO_MANIFEST_DIR"));
    // Cargo adds this file to a packaged crate, which is without the others.
    if own.join("Cargo.toml.orig").exists() {
        return;
    }
    for other in [
        "voco-cli",
        "voco-mid-anthropic",
        "voco-mid-openai-compat",
        "voco-testdata",
    ] {
        let copy = fs::read_to_string(own.join("..").join(other).join("src/hidden.rs"));
        let same = copy.is_ok_and(|copy| copy == include_str!("../src/hidden.rs"));
        assert!(same, "the copy in {other} differs");
    }
}
