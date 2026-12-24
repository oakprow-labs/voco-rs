use std::ffi::OsString;

use voco_mic_test::Options;

fn parse(line: &str) -> Option<Options> {
    Options::parse(line.split_whitespace().map(OsString::from))
}

#[test]
fn each_option_takes_a_directory_in_any_order() {
    assert_eq!(parse(""), Some(Options::default()));

    let options = parse("--save voice --model wenet").unwrap();
    assert_eq!(options.save, Some("voice".into()));
    assert_eq!(options.model, Some("wenet".into()));
    assert_eq!(options.from, None);

    let options = parse("--model wenet --from voice").unwrap();
    assert_eq!(options.save, None);
    assert_eq!(options.model, Some("wenet".into()));
    assert_eq!(options.from, Some("voice".into()));
}

#[test]
fn anything_else_is_refused() {
    for line in [
        "voice",
        "--save",
        "--save voice wenet",
        "--save=voice",
        "--save --model wenet",
        "--save --from",
        "--save voice --save voice",
        "--save voice --from voice",
        "--help",
    ] {
        assert_eq!(parse(line), None, "{line}");
    }
}
