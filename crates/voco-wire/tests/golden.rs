use futures::executor::block_on;
use voco_core::{
    AudioFrame, CancelToken, EchoMid, LoopbackAudioMid, ScriptedStt, ScriptedTts, SttEvent, TurnId,
};
use voco_wire::conversation_log;

const GOLDEN: &str = include_str!("golden/fake_conversation.jsonl");

fn mic(frames: usize) -> Vec<AudioFrame> {
    (0..frames)
        .map(|i| AudioFrame::new(vec![i as f32 / 10.0; 160], 16_000))
        .collect()
}

fn scripted_stt() -> ScriptedStt {
    ScriptedStt::new(
        TurnId(1),
        vec![
            SttEvent::SpeechStarted,
            SttEvent::Partial {
                text: "hello th".into(),
                stable_prefix_len: 5,
            },
            SttEvent::Final {
                text: "hello there".into(),
                start_ms: 0,
                end_ms: 900,
            },
            SttEvent::SpeechStopped,
        ],
    )
}

#[test]
fn fake_conversation_matches_the_golden_log_byte_for_byte() {
    let log = block_on(conversation_log(
        &scripted_stt(),
        &EchoMid::new(),
        &ScriptedTts::new(),
        mic(3),
        CancelToken::new(),
    ))
    .unwrap();
    assert_eq!(log.to_jsonl(), GOLDEN);
}

#[test]
fn audio_is_sent_separately_and_referenced_by_index() {
    let log = block_on(conversation_log(
        &scripted_stt(),
        &EchoMid::new(),
        &ScriptedTts::new(),
        mic(3),
        CancelToken::new(),
    ))
    .unwrap();
    assert_eq!(log.audio.len(), 1);
    assert_eq!(log.audio[0].samples.len(), 272);
    assert_eq!(log.audio[0].sample_rate, 16_000);
}

#[test]
fn audio_mid_conversation_logs_one_mid_frame_per_input_frame() {
    let stt = ScriptedStt::new(TurnId(1), vec![]);
    let log = block_on(conversation_log(
        &stt,
        &LoopbackAudioMid::new(),
        &ScriptedTts::new(),
        mic(2),
        CancelToken::new(),
    ))
    .unwrap();
    let lines: Vec<&str> = log.lines.iter().map(String::as_str).collect();
    assert_eq!(
        lines,
        vec![
            r#"{"v":1,"stage":"mid","turn_id":0,"seq":0,"kind":{"type":"audio","audio":{"id":0,"sample_rate":16000,"samples":160}}}"#,
            r#"{"v":1,"stage":"mid","turn_id":0,"seq":1,"kind":{"type":"audio","audio":{"id":1,"sample_rate":16000,"samples":160}}}"#,
            r#"{"v":1,"stage":"mid","turn_id":0,"seq":2,"kind":{"type":"done","input_tokens":0,"output_tokens":0}}"#,
        ]
    );
    assert_eq!(log.audio, mic(2));
}

#[test]
fn a_cancelled_conversation_logs_nothing() {
    let cancel = CancelToken::new();
    cancel.cancel();
    let log = block_on(conversation_log(
        &scripted_stt(),
        &EchoMid::new(),
        &ScriptedTts::new(),
        mic(3),
        cancel,
    ))
    .unwrap();
    assert!(log.lines.is_empty());
    assert_eq!(log.to_jsonl(), "");
}
