//! The ten v1 variants of docs/api-m3b-wire.md, one literal line each, written
//! by hand from its table. An independent JSON parser (a `python3` child, as in
//! voco-adapter's tests) reads the encoder's output back and its field set is
//! compared with the table.

use std::io::Write;
use std::process::{Command, Stdio};

use voco_core::{AudioFrame, Event, MidOutput, SttEvent, ToolCall, TtsOutput, TurnId, Usage};
use voco_wire::Encoder;

const HEAD_STT: &str = r#"{"v":1,"stage":"stt","turn_id":7,"seq":3,"kind":"#;
const HEAD_MID: &str = r#"{"v":1,"stage":"mid","turn_id":7,"seq":3,"kind":"#;
const HEAD_TTS: &str = r#"{"v":1,"stage":"tts","turn_id":7,"seq":3,"kind":"#;

const DESCRIBE: &str = r#"
import json, sys
for raw in sys.stdin.buffer.read().split(b"\n")[:-1]:
    o = json.loads(raw.decode("utf-8"))
    k = o["kind"]
    a = k.get("audio")
    print("v=%s stage=%s turn=%s seq=%s type=%s top=%s kind=%s audio=%s range=%s" % (
        o["v"], o["stage"], o["turn_id"], o["seq"], k["type"],
        ",".join(sorted(o)), ",".join(sorted(k)),
        ",".join(sorted(a)) if a else "-", json.dumps(k.get("covers_text_range"))))
"#;

const TEXT_CODE_POINTS: &str = r#"
import json, sys
for raw in sys.stdin.buffer.read().split(b"\n")[:-1]:
    t = json.loads(raw.decode("utf-8"))["kind"]["text"]
    print(",".join(str(ord(c)) for c in t))
"#;

const P_VALUE: &str = r#"
import json, sys
for raw in sys.stdin.buffer.read().split(b"\n")[:-1]:
    print(repr(json.loads(raw.decode("utf-8"))["kind"]["p"]))
"#;

fn python_lines(script: &str, lines: &[String]) -> Option<Vec<String>> {
    let spawned = ["python3", "python"].into_iter().find_map(|name| {
        Command::new(name)
            .args(["-I", "-c", script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .ok()
    });
    let Some(mut child) = spawned else {
        eprintln!("skipped: python3 is not on PATH, so the independent parse did not run");
        return None;
    };
    let mut input = lines.join("\n").into_bytes();
    input.push(b'\n');
    child.stdin.take()?.write_all(&input).ok()?;
    let out = child.wait_with_output().ok()?;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some(
        String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect(),
    )
}

fn frame() -> AudioFrame {
    AudioFrame::new(vec![0.25; 4], 8_000)
}

fn e<T>(kind: T) -> Event<T> {
    Event::new(TurnId(7), 3, kind)
}

fn ten_events() -> Vec<String> {
    let mut enc = Encoder::new();
    let line = |json: Result<voco_wire::Encoded, voco_wire::WireError>| json.unwrap().json;
    vec![
        line(enc.encode(&e(SttEvent::Partial {
            text: "hi".into(),
            stable_prefix_len: 1,
        }))),
        line(enc.encode(&e(SttEvent::Final {
            text: "hi".into(),
            start_ms: 10,
            end_ms: 20,
        }))),
        line(enc.encode(&e(SttEvent::Revision { replaces_from: 4 }))),
        line(enc.encode(&e(SttEvent::SpeechStarted))),
        line(enc.encode(&e(SttEvent::SpeechStopped))),
        line(enc.encode(&e(SttEvent::EndOfTurnHint { p: 0.5 }))),
        line(enc.encode(&e(MidOutput::TextDelta { text: "yo".into() }))),
        line(enc.encode(&e(MidOutput::AudioFrame { frame: frame() }))),
        line(enc.encode(&e(MidOutput::ToolCall(ToolCall::new(
            "c1".into(),
            "weather".into(),
            r#"{"city":"Oslo"}"#.into(),
        ))))),
        line(enc.encode(&e(MidOutput::Done {
            usage: Usage::new(12, 34),
        }))),
        line(enc.encode(&e(MidOutput::Error {
            message: "boom".into(),
        }))),
        line(enc.encode(&e(TtsOutput::Audio {
            frame: frame(),
            covers_text_range: 2..9,
        }))),
        line(enc.encode(&e(TtsOutput::Done))),
    ]
}

fn expected_lines() -> Vec<String> {
    let stt = |kind: &str| format!("{HEAD_STT}{kind}}}");
    let mid = |kind: &str| format!("{HEAD_MID}{kind}}}");
    let tts = |kind: &str| format!("{HEAD_TTS}{kind}}}");
    vec![
        stt(r#"{"type":"partial","text":"hi","stable_prefix_len":1}"#),
        stt(r#"{"type":"final","text":"hi","start_ms":10,"end_ms":20}"#),
        stt(r#"{"type":"revision","replaces_from":4}"#),
        stt(r#"{"type":"speech_started"}"#),
        stt(r#"{"type":"speech_stopped"}"#),
        stt(r#"{"type":"end_of_turn_hint","p":0.5}"#),
        mid(r#"{"type":"text_delta","text":"yo"}"#),
        mid(r#"{"type":"audio","audio":{"id":0,"sample_rate":8000,"samples":4}}"#),
        mid(r#"{"type":"tool_call","id":"c1","name":"weather","arguments":"{\"city\":\"Oslo\"}"}"#),
        mid(r#"{"type":"done","input_tokens":12,"output_tokens":34}"#),
        mid(r#"{"type":"error","message":"boom"}"#),
        tts(
            r#"{"type":"audio","audio":{"id":1,"sample_rate":8000,"samples":4},"covers_text_range":[2,9]}"#,
        ),
        tts(r#"{"type":"done"}"#),
    ]
}

#[test]
fn every_v1_variant_matches_its_hand_written_line() {
    assert_eq!(ten_events(), expected_lines());
}

#[test]
fn an_independent_parser_finds_the_documented_fields() {
    let head = |stage: &str, ty: &str, kind: &str, audio: &str, range: &str| {
        format!(
            "v=1 stage={stage} turn=7 seq=3 type={ty} top=kind,seq,stage,turn_id,v kind={kind} audio={audio} range={range}"
        )
    };
    let expected = vec![
        head("stt", "partial", "stable_prefix_len,text,type", "-", "null"),
        head("stt", "final", "end_ms,start_ms,text,type", "-", "null"),
        head("stt", "revision", "replaces_from,type", "-", "null"),
        head("stt", "speech_started", "type", "-", "null"),
        head("stt", "speech_stopped", "type", "-", "null"),
        head("stt", "end_of_turn_hint", "p,type", "-", "null"),
        head("mid", "text_delta", "text,type", "-", "null"),
        head(
            "mid",
            "audio",
            "audio,type",
            "id,sample_rate,samples",
            "null",
        ),
        head("mid", "tool_call", "arguments,id,name,type", "-", "null"),
        head(
            "mid",
            "done",
            "input_tokens,output_tokens,type",
            "-",
            "null",
        ),
        head("mid", "error", "message,type", "-", "null"),
        head(
            "tts",
            "audio",
            "audio,covers_text_range,type",
            "id,sample_rate,samples",
            "[2, 9]",
        ),
        head("tts", "done", "type", "-", "null"),
    ];
    if let Some(parsed) = python_lines(DESCRIBE, &ten_events()) {
        assert_eq!(parsed, expected);
    }
}

#[test]
fn escaped_text_survives_an_independent_parser() {
    let texts = [
        "a\"b",
        "a\\b",
        "\u{0}\u{1}\u{8}\u{9}\u{a}\u{c}\u{d}\u{1f}",
        "\u{2028}\u{2029}",
        "\u{7f}é😀\u{10ffff}",
    ];
    let mut enc = Encoder::new();
    let lines: Vec<String> = texts
        .iter()
        .map(|t| {
            enc.encode(&Event::new(
                TurnId(7),
                3,
                MidOutput::TextDelta { text: (*t).into() },
            ))
            .unwrap()
            .json
        })
        .collect();
    assert!(lines.iter().all(|l| !l.contains('\n') && !l.contains('\r')));
    let expected: Vec<String> = texts
        .iter()
        .map(|t| {
            t.chars()
                .map(|c| u32::from(c).to_string())
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect();
    if let Some(parsed) = python_lines(TEXT_CODE_POINTS, &lines) {
        assert_eq!(parsed, expected);
    }
}

#[test]
fn non_finite_p_is_null_and_finite_p_is_a_number() {
    let mut enc = Encoder::new();
    let ps = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.5, 0.0, 1.0];
    let lines: Vec<String> = ps
        .iter()
        .map(|&p| {
            enc.encode(&Event::new(TurnId(7), 3, SttEvent::EndOfTurnHint { p }))
                .unwrap()
                .json
        })
        .collect();
    if let Some(parsed) = python_lines(P_VALUE, &lines) {
        assert_eq!(parsed, ["None", "None", "None", "0.5", "0", "1"]);
    }
}
