use futures::executor::block_on;
use voco_core::{
    AudioFrame, CancelToken, Error, Event, MidOutput, ScriptedMid, ScriptedStt, ScriptedTts,
    SttEvent, TurnId,
};
use voco_wire::{Encoded, Encoder, MAX_LINE_BYTES, WireError, conversation_log};

fn delta(text: String) -> Event<MidOutput> {
    Event::new(TurnId(1), 1, MidOutput::TextDelta { text })
}

/// A text delta whose line is `len` bytes long, made mostly of quotes, each of
/// which JSON escaping doubles.
fn escaped_delta_of_line_len(len: usize) -> Event<MidOutput> {
    let overhead = Encoder::new()
        .encode(&delta(String::new()))
        .map_or(0, |encoded| encoded.json.len());
    let body = len - overhead;
    let mut text = "\"".repeat(body / 2);
    text.push_str(&"a".repeat(body % 2));
    delta(text)
}

fn encode(event: &Event<MidOutput>) -> Result<Encoded, WireError> {
    Encoder::new().encode(event)
}

#[test]
fn the_limit_is_one_mebibyte() {
    assert_eq!(MAX_LINE_BYTES, 1 << 20);
}

#[test]
fn a_line_one_byte_under_the_limit_is_encoded() {
    let encoded = encode(&escaped_delta_of_line_len(MAX_LINE_BYTES - 1)).unwrap();
    assert_eq!(encoded.json.len(), MAX_LINE_BYTES - 1);
}

#[test]
fn a_line_exactly_at_the_limit_is_encoded() {
    let encoded = encode(&escaped_delta_of_line_len(MAX_LINE_BYTES)).unwrap();
    assert_eq!(encoded.json.len(), MAX_LINE_BYTES);
}

#[test]
fn a_line_one_byte_over_the_limit_is_refused() {
    let result = encode(&escaped_delta_of_line_len(MAX_LINE_BYTES + 1));
    assert!(
        matches!(result, Err(WireError::LineTooLong { bytes, .. }) if bytes == MAX_LINE_BYTES + 1),
        "{result:?}"
    );
}

#[test]
fn the_stress_case_of_600_000_quotes_is_refused() {
    let result = encode(&delta("\"".repeat(600_000)));
    assert!(
        matches!(result, Err(WireError::LineTooLong { bytes, .. }) if bytes == 1_200_080),
        "{result:?}"
    );
    let message = result.unwrap_err().to_string();
    assert!(message.contains("1200080"), "{message}");
    assert!(message.contains(&MAX_LINE_BYTES.to_string()), "{message}");
}

#[test]
fn a_refused_line_leaves_the_audio_ids_unchanged() {
    let mut encoder = Encoder::new();
    let too_long = escaped_delta_of_line_len(MAX_LINE_BYTES + 1);
    assert!(encoder.encode(&too_long).is_err());
    let frame = AudioFrame::new(vec![0.0; 4], 16000);
    let audio = encoder
        .encode(&Event::new(TurnId(1), 2, MidOutput::AudioFrame { frame }))
        .unwrap();
    assert!(audio.json.contains(r#""audio":{"id":0,"#), "{}", audio.json);
}

#[test]
fn a_conversation_log_with_an_overlong_reply_is_an_error_naming_the_limit() {
    let stt = ScriptedStt::new(
        TurnId(1),
        vec![SttEvent::Final {
            text: "hi".into(),
            start_ms: 0,
            end_ms: 100,
        }],
    );
    let mid = ScriptedMid::new(|_| vec!["\"".repeat(600_000)]);
    let result = block_on(conversation_log(
        &stt,
        &mid,
        &ScriptedTts::new(),
        Vec::new(),
        CancelToken::new(),
    ));
    let Err(Error::Unsupported(message)) = result else {
        panic!("expected an unsupported error, got {result:?}");
    };
    assert!(message.contains("1200080"), "{message}");
    assert!(message.contains(&MAX_LINE_BYTES.to_string()), "{message}");
}
