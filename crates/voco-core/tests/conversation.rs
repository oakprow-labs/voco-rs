use futures::executor::block_on;
use voco_core::{
    AudioFrame, EchoMid, Error, LoopbackAudioMid, ScriptedStt, ScriptedTts, Stage, SttEvent,
    TurnId, run_conversation,
};

fn mic(frames: usize) -> Vec<AudioFrame> {
    (0..frames)
        .map(|i| AudioFrame {
            samples: vec![i as f32 / 10.0; 160],
            sample_rate: 16_000,
        })
        .collect()
}

#[test]
fn text_mid_conversation_inserts_stt_and_tts() {
    let stt = ScriptedStt::new(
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
    );
    let report = block_on(run_conversation(
        &stt,
        &EchoMid::new(),
        &ScriptedTts::new(),
        mic(3),
    ))
    .unwrap();
    assert_eq!(report.stages, vec![Stage::Stt, Stage::Mid, Stage::Tts]);
    assert_eq!(report.user_text, vec!["hello there".to_string()]);
    assert_eq!(report.agent_text, "echo: hello there");
    let samples: usize = report.audio.iter().map(|f| f.samples.len()).sum();
    assert_eq!(samples, "echo: hello there".len() * 16);
}

#[test]
fn audio_mid_conversation_skips_stt_and_tts() {
    let input = mic(3);
    let stt = ScriptedStt::new(TurnId(1), vec![SttEvent::SpeechStarted]);
    let report = block_on(run_conversation(
        &stt,
        &LoopbackAudioMid::new(),
        &ScriptedTts::new(),
        input.clone(),
    ))
    .unwrap();
    assert_eq!(report.stages, vec![Stage::Mid]);
    assert!(report.user_text.is_empty());
    assert!(report.agent_text.is_empty());
    assert_eq!(report.audio, input);
}

#[test]
fn text_mid_conversation_with_no_final_transcript_says_nothing() {
    let stt = ScriptedStt::new(
        TurnId(1),
        vec![SttEvent::SpeechStarted, SttEvent::SpeechStopped],
    );
    let report = block_on(run_conversation(
        &stt,
        &EchoMid::new(),
        &ScriptedTts::new(),
        mic(1),
    ))
    .unwrap();
    assert_eq!(report.stages, vec![Stage::Stt, Stage::Mid, Stage::Tts]);
    assert!(report.user_text.is_empty());
    assert!(report.agent_text.is_empty());
    assert!(report.audio.is_empty());
}

#[test]
fn a_mid_with_no_declared_input_or_output_is_unsupported() {
    use futures::StreamExt;
    use futures::stream::BoxStream;
    use voco_core::{CancelToken, Capabilities, Event, EventStream, Mid, MidInput, MidOutput};

    struct Mute;
    impl Mid for Mute {
        fn capabilities(&self) -> Capabilities {
            Capabilities::default()
        }
        fn run(
            &self,
            _input: BoxStream<'static, Event<MidInput>>,
            _cancel: CancelToken,
        ) -> EventStream<MidOutput> {
            futures::stream::empty().boxed()
        }
    }
    let stt = ScriptedStt::new(TurnId(1), vec![]);
    let result = block_on(run_conversation(&stt, &Mute, &ScriptedTts::new(), mic(1)));
    assert!(matches!(result, Err(Error::Unsupported(_))));
}
