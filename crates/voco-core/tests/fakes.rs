use futures::StreamExt;
use futures::executor::block_on;
use futures::stream::{self, BoxStream};
use voco_core::{
    AudioFrame, CancelToken, EchoMid, Event, LoopbackAudioMid, Mid, MidInput, MidOutput,
    ScriptedStt, ScriptedTts, Stt, SttEvent, TextKind, Tts, TtsInput, TtsOutput, TurnId, Usage,
};

const TURN: TurnId = TurnId(7);

fn frame(value: f32) -> AudioFrame {
    AudioFrame {
        samples: vec![value; 4],
        sample_rate: 16_000,
    }
}

fn input<T: Send + 'static>(items: Vec<T>) -> BoxStream<'static, Event<T>> {
    stream::iter(
        items
            .into_iter()
            .enumerate()
            .map(|(seq, kind)| Event::new(TURN, seq as u64, kind)),
    )
    .boxed()
}

fn collect<T: Send + 'static>(stream: voco_core::EventStream<T>) -> Vec<voco_core::Event<T>> {
    let items: Vec<_> = block_on(stream.collect());
    assert!(items.iter().all(Result::is_ok), "stream yielded an error");
    items.into_iter().flatten().collect()
}

fn script() -> Vec<SttEvent> {
    vec![
        SttEvent::SpeechStarted,
        SttEvent::Partial {
            text: "hel".into(),
            stable_prefix_len: 3,
        },
        SttEvent::Final {
            text: "hello".into(),
            start_ms: 0,
            end_ms: 900,
        },
        SttEvent::SpeechStopped,
    ]
}

#[test]
fn scripted_stt_replays_script_with_monotonic_seq() {
    let stt = ScriptedStt::new(TURN, script());
    let events = collect(stt.run(stream::empty().boxed(), CancelToken::new()));
    let kinds: Vec<_> = events.iter().map(|e| e.kind.clone()).collect();
    assert_eq!(kinds, script());
    let seqs: Vec<_> = events.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![0, 1, 2, 3]);
    assert!(events.iter().all(|e| e.turn_id == TURN));
}

#[test]
fn scripted_stt_declares_audio_in_text_out() {
    let caps = ScriptedStt::new(TURN, vec![]).capabilities();
    assert!(caps.takes_audio && caps.emits_text);
    assert!(!caps.takes_text && !caps.emits_audio);
}

#[test]
fn scripted_stt_emits_nothing_when_already_cancelled() {
    let cancel = CancelToken::new();
    cancel.cancel();
    let stt = ScriptedStt::new(TURN, script());
    assert!(collect(stt.run(stream::empty().boxed(), cancel)).is_empty());
}

#[test]
fn echo_mid_is_text_in_text_out() {
    let caps = EchoMid::new().capabilities();
    assert!(caps.takes_text && caps.emits_text);
    assert!(!caps.takes_audio && !caps.emits_audio);
}

#[test]
fn echo_mid_answers_a_final_text_then_done() {
    let user = MidInput::UserText {
        kind: TextKind::Final,
        text: "hello".into(),
        speculative: false,
    };
    let out = collect(EchoMid::new().run(input(vec![user]), CancelToken::new()));
    let kinds: Vec<_> = out.into_iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        vec![
            MidOutput::TextDelta {
                text: "echo: hello".into()
            },
            MidOutput::Done {
                usage: Usage::default()
            },
        ]
    );
}

#[test]
fn echo_mid_ignores_partial_text() {
    let partial = MidInput::UserText {
        kind: TextKind::Partial,
        text: "hel".into(),
        speculative: false,
    };
    let out = collect(EchoMid::new().run(input(vec![partial]), CancelToken::new()));
    assert!(
        out.iter()
            .all(|e| !matches!(e.kind, MidOutput::TextDelta { .. }))
    );
}

#[test]
fn echo_mid_output_seq_is_monotonic_and_keeps_turn_id() {
    let user = MidInput::UserText {
        kind: TextKind::Final,
        text: "hi".into(),
        speculative: false,
    };
    let out = collect(EchoMid::new().run(input(vec![user]), CancelToken::new()));
    let seqs: Vec<_> = out.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![0, 1]);
    assert!(out.iter().all(|e| e.turn_id == TURN));
}

#[test]
fn loopback_mid_is_audio_in_audio_out() {
    let caps = LoopbackAudioMid::new().capabilities();
    assert!(caps.takes_audio && caps.emits_audio);
    assert!(!caps.takes_text && !caps.emits_text);
}

#[test]
fn loopback_mid_returns_each_frame_then_done() {
    let frames = vec![frame(0.1), frame(0.2), frame(0.3)];
    let items = frames
        .iter()
        .map(|f| MidInput::UserAudio { frame: f.clone() })
        .collect();
    let out = collect(LoopbackAudioMid::new().run(input(items), CancelToken::new()));
    let mut expected: Vec<_> = frames
        .into_iter()
        .map(|frame| MidOutput::AudioFrame { frame })
        .collect();
    expected.push(MidOutput::Done {
        usage: Usage::default(),
    });
    let kinds: Vec<_> = out.into_iter().map(|e| e.kind).collect();
    assert_eq!(kinds, expected);
}

#[test]
fn scripted_tts_is_text_in_audio_out() {
    let caps = ScriptedTts::new().capabilities();
    assert!(caps.takes_text && caps.emits_audio);
    assert!(!caps.takes_audio && !caps.emits_text);
}

#[test]
fn scripted_tts_covers_each_delta_in_the_running_text() {
    let items = vec![
        TtsInput::Text {
            delta: "echo:".into(),
        },
        TtsInput::Text {
            delta: " hi".into(),
        },
        TtsInput::Flush,
    ];
    let out = collect(ScriptedTts::new().run(input(items), CancelToken::new()));
    let kinds: Vec<_> = out.into_iter().map(|e| e.kind).collect();
    assert_eq!(kinds.len(), 3);
    match (&kinds[0], &kinds[1]) {
        (
            TtsOutput::Audio {
                frame: first,
                covers_text_range: r0,
            },
            TtsOutput::Audio {
                frame: second,
                covers_text_range: r1,
            },
        ) => {
            assert_eq!((r0.clone(), r1.clone()), (0..5, 5..8));
            assert_eq!(first.samples.len(), 5 * 16);
            assert_eq!(second.samples.len(), 3 * 16);
            assert_eq!(first.sample_rate, 16_000);
        }
        other => panic!("expected two audio outputs, got {other:?}"),
    }
    assert_eq!(kinds[2], TtsOutput::Done);
}

#[test]
fn scripted_tts_emits_no_audio_after_cancel() {
    let items = vec![
        TtsInput::Text {
            delta: "before".into(),
        },
        TtsInput::Cancel { turn_id: TURN },
        TtsInput::Text {
            delta: "after".into(),
        },
        TtsInput::Flush,
    ];
    let out = collect(ScriptedTts::new().run(input(items), CancelToken::new()));
    let ranges: Vec<_> = out
        .iter()
        .filter_map(|e| match &e.kind {
            TtsOutput::Audio {
                covers_text_range, ..
            } => Some(covers_text_range.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(ranges, vec![0..6]);
    assert!(out.iter().all(|e| e.kind != TtsOutput::Done));
}
