use voco_core::{AudioFrame, Event, MidOutput, SttEvent, ToolCall, TtsOutput, TurnId, Usage};
use voco_wire::{Encoder, WIRE_VERSION};

fn stt(kind: SttEvent) -> String {
    Encoder::new()
        .encode(&Event::new(TurnId(7), 3, kind))
        .map_or_else(|e| e.to_string(), |encoded| encoded.json)
}

#[test]
fn version_constant_is_one_and_leads_every_line() {
    assert_eq!(WIRE_VERSION, 1);
    assert!(stt(SttEvent::SpeechStarted).starts_with(r#"{"v":1,"#));
}

#[test]
fn stt_variants() {
    let head = r#"{"v":1,"stage":"stt","turn_id":7,"seq":3,"kind":"#;
    let cases = [
        (SttEvent::SpeechStarted, r#"{"type":"speech_started"}"#),
        (SttEvent::SpeechStopped, r#"{"type":"speech_stopped"}"#),
        (
            SttEvent::Revision { replaces_from: 4 },
            r#"{"type":"revision","replaces_from":4}"#,
        ),
        (
            SttEvent::EndOfTurnHint { p: 0.5 },
            r#"{"type":"end_of_turn_hint","p":0.5}"#,
        ),
    ];
    for (event, kind) in cases {
        assert_eq!(stt(event), format!("{head}{kind}}}"));
    }
}

#[test]
fn non_finite_floats_become_null() {
    let head = r#"{"v":1,"stage":"stt","turn_id":7,"seq":3,"kind":{"type":"end_of_turn_hint","p":"#;
    for p in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(
            stt(SttEvent::EndOfTurnHint { p }),
            format!("{head}null}}}}")
        );
    }
}

#[test]
fn text_is_escaped_as_json() {
    let json = stt(SttEvent::Partial {
        text: "a\"b\\c\nd\te\u{1}f\u{7f}é😀".into(),
        stable_prefix_len: 0,
    });
    assert!(json.contains(r#""text":"a\"b\\c\nd\te\u0001f"#));
    assert!(json.contains("\u{7f}é😀\""));
}

#[test]
fn u64_fields_keep_full_precision() {
    let json = Encoder::new()
        .encode(&Event::new(
            TurnId(u64::MAX),
            u64::MAX,
            SttEvent::SpeechStarted,
        ))
        .unwrap()
        .json;
    assert!(json.contains(&format!(r#""turn_id":{},"seq":{}"#, u64::MAX, u64::MAX)));
}

#[test]
fn mid_variants() {
    let mut enc = Encoder::new();
    let head = r#"{"v":1,"stage":"mid","turn_id":0,"seq":0,"kind":"#;
    let mut run = |kind| enc.encode(&Event::new(TurnId(0), 0, kind)).unwrap().json;
    assert_eq!(
        run(MidOutput::ToolCall(ToolCall::new(
            "c1".into(),
            "weather".into(),
            r#"{"city":"Oslo"}"#.into()
        ))),
        format!(
            r#"{head}{{"type":"tool_call","id":"c1","name":"weather","arguments":"{{\"city\":\"Oslo\"}}"}}}}"#
        )
    );
    assert_eq!(
        run(MidOutput::Done {
            usage: Usage::new(12, 34)
        }),
        format!(r#"{head}{{"type":"done","input_tokens":12,"output_tokens":34}}}}"#)
    );
    assert_eq!(
        run(MidOutput::Error {
            message: "boom".into()
        }),
        format!(r#"{head}{{"type":"error","message":"boom"}}}}"#)
    );
}

#[test]
fn audio_ids_count_up_per_encoder_and_the_frame_is_returned() {
    let mut enc = Encoder::new();
    let frame = AudioFrame::new(vec![0.25; 4], 8_000);
    let first = enc
        .encode(&Event::new(
            TurnId(1),
            0,
            TtsOutput::Audio {
                frame: frame.clone(),
                covers_text_range: 2..9,
            },
        ))
        .unwrap();
    assert_eq!(
        first.json,
        r#"{"v":1,"stage":"tts","turn_id":1,"seq":0,"kind":{"type":"audio","audio":{"id":0,"sample_rate":8000,"samples":4},"covers_text_range":[2,9]}}"#
    );
    assert_eq!(first.audio, Some(frame.clone()));
    let second = enc
        .encode(&Event::new(TurnId(1), 1, MidOutput::AudioFrame { frame }))
        .unwrap();
    assert!(second.json.contains(r#""audio":{"id":1,"#));
    let done = enc
        .encode(&Event::new(TurnId(1), 2, TtsOutput::Done))
        .unwrap();
    assert_eq!(done.audio, None);
}
