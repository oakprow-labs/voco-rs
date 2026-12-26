//! What `{:?}` shows of the settings: neither the key nor a password in the address.

use voco_mid_anthropic::AnthropicConfig;

#[test]
fn the_key_is_hidden_but_not_whether_there_is_one() {
    let shown = |key: &str| {
        format!(
            "AnthropicConfig {{ base_url: \"http://localhost/v1\", model: \"small\", \
             api_key: {key}, system: Some(\"Be brief.\"), max_tokens: 64, api_version: \"2026-10-21\", \
             can_speculate: true, history: [], tools: [], max_event_bytes: 1048576 }}"
        )
    };
    let config = AnthropicConfig::new("http://localhost/v1", "small")
        .system("Be brief.")
        .max_tokens(64)
        .can_speculate(true);
    assert_eq!(format!("{config:?}"), shown("None"));
    let config = config.api_key("sk-secret");
    assert_eq!(format!("{config:?}"), shown("Some(\"[hidden]\")"));
    assert!(!format!("{config:#?}").contains("sk-secret"));
    assert_eq!(config.api_key.as_deref(), Some("sk-secret"));
}

#[test]
fn what_may_be_secret_in_the_address_is_hidden() {
    for (address, shown) in [
        ("", ""),
        ("localhost", "localhost"),
        ("http://localhost:8080/v1", "http://localhost:8080/v1"),
        (
            "http://me:secret@[::1]:80/v1",
            "http://[hidden]@[::1]:80/v1",
        ),
        ("HTTPS://secret@localhost", "HTTPS://[hidden]@localhost"),
        ("me:secret@localhost/v1", "[hidden]@localhost/v1"),
        ("http://a/v1?key=secret", "http://a/v1?[hidden]"),
        ("http://a/v1?key=secret?x", "http://a/v1?[hidden]"),
        (
            "http://me:secret@a/?key=secret",
            "http://[hidden]@a/?[hidden]",
        ),
        // Passwords with characters that an address should not have as they are.
        ("http://me:secret/x@a/v1", "http://[hidden]@a/v1"),
        ("http://me:secret@x@a/v1", "http://[hidden]@a/v1"),
        ("http://me:secret?x@a/v1", "http://[hidden]"),
        ("me:secret://x@a/v1", "[hidden]@a/v1"),
        // Here the last `@` is not the end of a password.
        ("http://a/v1?me=b@c&key=secret", "http://[hidden]"),
    ] {
        let config = AnthropicConfig::new(address, "small");
        let shown = format!("AnthropicConfig {{ base_url: {shown:?}, model: ");
        let debug = format!("{config:?}");
        assert!(debug.starts_with(&shown), "{address}: {debug}");
        assert_eq!(config.base_url, address);
    }
}
