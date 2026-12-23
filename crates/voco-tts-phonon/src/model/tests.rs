use super::*;

#[test]
fn text_with_nothing_left_to_read_is_silent() {
    // Unicode counts all of these as letters or digits, but ptts removes them.
    for symbol in ["\u{1f170}\u{fe0f}", "\u{1f17f}", "\u{1f150}", "\u{2776}"] {
        assert!(symbol.chars().any(char::is_alphanumeric), "{symbol}");
        assert!(is_silent(symbol), "{symbol}");
        assert!(is_silent(&format!(" ({symbol})! ")), "{symbol}");
        assert!(!is_silent(&format!("{symbol} a")), "{symbol}");
    }
}

#[test]
fn text_that_can_be_read_is_not_silent() {
    for text in ["a", "7", "50%", "\u{e9}", "\u{4f60}", "\u{2460}", "\u{bd}"] {
        assert!(!is_silent(text), "{text}");
    }
}
