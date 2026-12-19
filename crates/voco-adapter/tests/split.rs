#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{Peer, PeerIo, tts_caps};
use futures::{StreamExt, stream};
use serde_json::{Value, json};
use voco_adapter::{AdapterOptions, AdapterTts, ChildCommand};
use voco_core::{CancelToken, Event, Tts, TtsInput, TtsOutput, TurnId};
use voco_wire::MAX_LINE_BYTES;

const GUARD: Duration = Duration::from_secs(600);

fn options() -> AdapterOptions {
    AdapterOptions::default()
        .reply_timeout(Duration::from_secs(30))
        .exit_grace(Duration::from_millis(50))
}

/// A child whose reader enforces the line limit as `voco-adapter`'s own
/// reader does: a line over `MAX_LINE_BYTES` bytes before the newline is an
/// error. It records every text message it accepts and answers a flush with
/// a `done` event carrying the flush's seq.
fn limited_child(seen: Arc<Mutex<Vec<Value>>>) -> Peer {
    Peer::new(move |_, mut io: PeerIo| {
        let seen = seen.clone();
        async move {
            if io.hello("tts", tts_caps()).await.is_none() {
                return;
            }
            while let Some(line) = io.reader.raw_line().await {
                if line.len() > MAX_LINE_BYTES {
                    io.writer
                        .send(json!({"v": 1, "type": "error", "message": "line too long"}))
                        .await;
                    return;
                }
                let message: Value = serde_json::from_str(&line).unwrap();
                match message["type"].as_str() {
                    Some("text") => seen.lock().unwrap().push(message),
                    Some("flush") => {
                        io.writer
                            .send(json!({
                                "v": 1, "stage": "tts", "turn_id": message["turn_id"],
                                "seq": message["seq"], "kind": {"type": "done"}
                            }))
                            .await;
                    }
                    Some("end") => return,
                    _ => {}
                }
            }
        }
    })
}

struct Sent {
    texts: Vec<Value>,
    flush_seq: u64,
    outputs: Vec<Event<TtsOutput>>,
}

async fn send(deltas: Vec<String>) -> Sent {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let tts = AdapterTts::start(limited_child(seen.clone()), options())
        .await
        .unwrap();
    let flush_seq = deltas.len() as u64;
    let mut events: Vec<Event<TtsInput>> = deltas
        .into_iter()
        .zip(0..)
        .map(|(delta, seq)| Event::new(TurnId(7), seq, TtsInput::Text { delta }))
        .collect();
    events.push(Event::new(TurnId(7), flush_seq, TtsInput::Flush));
    let outputs = tokio::time::timeout(
        GUARD,
        tts.run(stream::iter(events).boxed(), CancelToken::new())
            .collect::<Vec<_>>(),
    )
    .await
    .expect("the run must not hang");
    let outputs = outputs
        .into_iter()
        .map(|event| event.expect("the child accepted every line"))
        .collect();
    let texts = seen.lock().unwrap().clone();
    Sent {
        texts,
        flush_seq,
        outputs,
    }
}

fn deltas(texts: &[Value]) -> Vec<&str> {
    texts
        .iter()
        .map(|message| message["delta"].as_str().unwrap())
        .collect()
}

fn line_len(delta: &str) -> usize {
    json!({"v": 1, "type": "text", "turn_id": 7, "seq": 0, "delta": delta})
        .to_string()
        .len()
}

/// An ASCII delta that makes a text message of `len` bytes before the newline.
fn delta_for_line_len(len: usize) -> String {
    "a".repeat(len - line_len(""))
}

fn assert_done_after(sent: &Sent) {
    let last = sent.outputs.last().unwrap();
    assert_eq!(last.kind, TtsOutput::Done);
    assert_eq!((last.turn_id, last.seq), (TurnId(7), sent.flush_seq));
}

#[tokio::test]
async fn a_delta_over_one_mib_reaches_a_limited_child_as_several_lines() {
    let delta: String = "tell me about the weather, naïve café 😀. "
        .chars()
        .cycle()
        .take(2_500_000)
        .collect();
    let sent = send(vec![delta.clone(), "tail".into()]).await;
    assert!(sent.texts.len() >= 3, "{} lines", sent.texts.len());
    let pieces = deltas(&sent.texts);
    assert_eq!(pieces[..pieces.len() - 1].concat(), delta);
    assert_eq!(pieces[pieces.len() - 1], "tail");
    assert_done_after(&sent);
}

#[tokio::test]
async fn the_pieces_of_a_delta_keep_its_turn_and_seq_and_the_next_event_keeps_its_own() {
    let delta = "b".repeat(2 * MAX_LINE_BYTES);
    let sent = send(vec!["head".into(), delta.clone(), "tail".into()]).await;
    let seqs: Vec<u64> = sent
        .texts
        .iter()
        .map(|m| m["seq"].as_u64().unwrap())
        .collect();
    assert_eq!(seqs.first(), Some(&0));
    assert_eq!(seqs.last(), Some(&2));
    assert!(seqs.windows(2).all(|w| w[0] <= w[1]), "{seqs:?}");
    assert!(
        seqs[1..seqs.len() - 1].iter().all(|&seq| seq == 1),
        "{seqs:?}"
    );
    assert!(sent.texts.iter().all(|m| m["turn_id"] == 7));
    let pieces = deltas(&sent.texts);
    assert_eq!(pieces.concat(), format!("head{delta}tail"));
    assert_done_after(&sent);
}

/// A line of exactly `MAX_LINE_BYTES` bytes before the newline is accepted
/// (`<=`), so it is not split.
#[tokio::test]
async fn a_line_of_exactly_the_limit_is_one_line() {
    let delta = delta_for_line_len(MAX_LINE_BYTES);
    assert_eq!(line_len(&delta), MAX_LINE_BYTES);
    let sent = send(vec![delta.clone()]).await;
    assert_eq!(deltas(&sent.texts), [delta.as_str()]);
    assert_done_after(&sent);
}

#[tokio::test]
async fn a_line_one_byte_under_the_limit_is_one_line() {
    let delta = delta_for_line_len(MAX_LINE_BYTES - 1);
    let sent = send(vec![delta.clone()]).await;
    assert_eq!(deltas(&sent.texts), [delta.as_str()]);
    assert_done_after(&sent);
}

/// One byte over (`>`) is split: the first line is full, the rest follows.
#[tokio::test]
async fn a_line_one_byte_over_the_limit_is_two_lines() {
    let delta = delta_for_line_len(MAX_LINE_BYTES + 1);
    let sent = send(vec![delta.clone()]).await;
    let pieces = deltas(&sent.texts);
    assert_eq!(pieces.len(), 2, "{} lines", pieces.len());
    assert_eq!(line_len(pieces[0]), MAX_LINE_BYTES);
    assert_eq!(pieces[1], "a");
    assert_eq!(pieces.concat(), delta);
    assert_done_after(&sent);
}

#[tokio::test]
async fn a_character_that_would_cross_the_limit_moves_whole_to_the_next_line() {
    let room = MAX_LINE_BYTES - line_len("");
    for (character, width) in [('é', 2), ('€', 3), ('😀', 4)] {
        let filler = "a".repeat(room - (width - 1));
        let delta = format!("{filler}{character}{character}");
        let sent = send(vec![delta.clone()]).await;
        let pieces = deltas(&sent.texts);
        assert_eq!(pieces.len(), 2, "{character}: {pieces:?}");
        assert_eq!(pieces[0], filler, "{character}");
        assert_eq!(pieces[1], format!("{character}{character}"), "{character}");
        assert_done_after(&sent);
    }
}

#[tokio::test]
async fn a_character_that_ends_exactly_at_the_limit_stays_on_its_line() {
    let room = MAX_LINE_BYTES - line_len("");
    for (character, width) in [('é', 2), ('€', 3), ('😀', 4)] {
        let filler = "a".repeat(room - width);
        let delta = format!("{filler}{character}z");
        let sent = send(vec![delta.clone()]).await;
        let pieces = deltas(&sent.texts);
        assert_eq!(pieces.len(), 2, "{character}: {pieces:?}");
        assert_eq!(pieces[0], format!("{filler}{character}"), "{character}");
        assert_eq!(pieces[1], "z", "{character}");
        assert_done_after(&sent);
    }
}

#[tokio::test]
async fn escaped_characters_count_at_their_escaped_width() {
    let room = MAX_LINE_BYTES - line_len("");
    for (escaped, width) in [('"', 2), ('\\', 2), ('\n', 2), ('\u{1}', 6), ('\u{1f}', 6)] {
        let filler = "a".repeat(room - (width - 1));
        let delta = format!("{filler}{escaped}b");
        let sent = send(vec![delta.clone()]).await;
        let pieces = deltas(&sent.texts);
        assert_eq!(pieces.len(), 2, "{escaped:?}: {} lines", pieces.len());
        assert_eq!(pieces[0], filler, "{escaped:?}");
        assert_eq!(pieces[1], format!("{escaped}b"), "{escaped:?}");
        assert_done_after(&sent);
    }
}

#[tokio::test]
async fn a_delta_of_control_characters_splits_within_the_limit() {
    let delta: String = ('\u{0}'..='\u{1f}').cycle().take(400_000).collect();
    let sent = send(vec![delta.clone()]).await;
    assert!(sent.texts.len() >= 3);
    assert_eq!(deltas(&sent.texts).concat(), delta);
    assert_done_after(&sent);
}

#[tokio::test]
async fn a_child_process_gets_a_long_delta_as_several_lines() {
    let delta: String = "päivää, 😀 \"quoted\" "
        .chars()
        .cycle()
        .take(1_500_000)
        .collect();
    let command = ChildCommand::new(common::python())
        .arg("-B")
        .arg(common::fixture_path("limited.py"));
    let tts = AdapterTts::start(command, options()).await.unwrap();
    let events = vec![
        Event::new(
            TurnId(7),
            0,
            TtsInput::Text {
                delta: delta.clone(),
            },
        ),
        Event::new(TurnId(7), 1, TtsInput::Flush),
    ];
    let outputs: Vec<_> = tokio::time::timeout(
        GUARD,
        tts.run(stream::iter(events).boxed(), CancelToken::new())
            .collect(),
    )
    .await
    .expect("the run must not hang");
    let outputs: Vec<_> = outputs.into_iter().map(|e| e.unwrap()).collect();
    let TtsOutput::Audio {
        covers_text_range, ..
    } = &outputs[0].kind
    else {
        panic!("expected audio, got {outputs:?}");
    };
    assert_eq!(*covers_text_range, 0..delta.len());
    assert_eq!(outputs[1].kind, TtsOutput::Done);
}
