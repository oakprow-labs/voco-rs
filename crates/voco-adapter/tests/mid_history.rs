#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{Peer, PeerIo, mid_caps};
use futures::{StreamExt, stream};
use serde_json::json;
use voco_adapter::{AdapterMid, AdapterOptions};
use voco_core::{
    CancelToken, Event, History, HistoryEntry, Mid, MidInput, MidOutput, TextKind, TurnId,
};

/// The wire format has no message for the history yet.
#[tokio::test(start_paused = true)]
async fn a_history_is_left_out_and_the_text_after_it_is_answered() {
    let peer = Peer::new(|_, mut io: PeerIo| async move {
        if io.hello("mid", mid_caps()).await.is_none() {
            return;
        }
        let Some((message, _)) = io.reader.recv().await else {
            return;
        };
        let text = format!("{} {}", message["type"], message["text"]);
        let kind = json!({"type": "text_delta", "text": text});
        io.writer
            .send(json!({"v": 1, "stage": "mid", "turn_id": 7, "seq": 0, "kind": kind}))
            .await;
        io.reader.until("end").await;
    });
    let mid = AdapterMid::start(peer, AdapterOptions::default())
        .await
        .unwrap();
    let mut history = History::new();
    history.push(HistoryEntry::user("hi"));
    let question = MidInput::UserText {
        kind: TextKind::Final,
        text: "and you".into(),
        speculative: false,
    };
    let input = [
        Event::new(TurnId(7), 0, MidInput::History(history)),
        Event::new(TurnId(7), 1, question),
    ];
    let events: Vec<_> = mid
        .run(stream::iter(input).boxed(), CancelToken::new())
        .collect()
        .await;
    let answer = MidOutput::TextDelta {
        text: r#""user_text" "and you""#.into(),
    };
    assert_eq!(events, [Ok(Event::new(TurnId(7), 0, answer))]);
}
