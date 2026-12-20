mod common;

use common::{fake, instant};
use serde_json::json;

const TURN_EVENTS: u64 = 4;

async fn finished_turn(client: &mut common::TestClient) -> String {
    let session = client.start_session().await;
    client
        .ok("send_text", json!({"session_id": session, "text": "hello"}))
        .await;
    let page = client.wait_for_state(&session, "idle").await;
    assert_eq!(page["next_cursor"], json!(TURN_EVENTS));
    session
}

async fn cancel(client: &mut common::TestClient, session: &str) {
    client.ok("cancel", json!({"session_id": session})).await;
}

#[tokio::test]
async fn a_cancelled_session_read_to_its_end_is_gone() {
    let mut run = fake(instant()).await;
    let client = &mut run.client;
    let session = finished_turn(client).await;
    cancel(client, &session).await;

    let tail = client.events(&session, TURN_EVENTS).await;
    assert_eq!(tail["events"], json!([]));
    assert_eq!(tail["state"], json!("cancelled"));
    assert_eq!(tail["next_cursor"], json!(TURN_EVENTS));

    let args = json!({"session_id": session, "cursor": 0});
    assert_eq!(client.err("stream_events", args).await, "unknown_session");
    let text = json!({"session_id": session, "text": "again"});
    assert_eq!(client.err("send_text", text).await, "unknown_session");
    let id = json!({"session_id": session});
    assert_eq!(client.err("cancel", id).await, "unknown_session");
}

#[tokio::test]
async fn reading_the_events_then_the_end_drops_the_session_on_the_second_read() {
    let mut run = fake(instant()).await;
    let client = &mut run.client;
    let session = finished_turn(client).await;
    cancel(client, &session).await;

    let all = client.events(&session, 0).await;
    assert_eq!(all["next_cursor"], json!(TURN_EVENTS));
    assert_eq!(all["events"].as_array().map(Vec::len), Some(4));
    let next = all["next_cursor"].as_u64().unwrap();
    let tail = client.events(&session, next).await;
    assert_eq!(tail["events"], json!([]));
    let args = json!({"session_id": session, "cursor": 0});
    assert_eq!(client.err("stream_events", args).await, "unknown_session");
}

#[tokio::test]
async fn a_cancelled_session_with_no_events_is_gone_after_one_read_at_zero() {
    let mut run = fake(instant()).await;
    let client = &mut run.client;
    let session = client.start_session().await;
    cancel(client, &session).await;

    let page = client.events(&session, 0).await;
    assert_eq!(page["events"], json!([]));
    assert_eq!(page["state"], json!("cancelled"));
    let args = json!({"session_id": session, "cursor": 0});
    assert_eq!(client.err("stream_events", args).await, "unknown_session");
}

#[tokio::test]
async fn a_cancelled_session_not_read_yet_stays_readable() {
    let mut run = fake(instant()).await;
    let client = &mut run.client;
    let session = finished_turn(client).await;
    cancel(client, &session).await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    for _ in 0..3 {
        let page = client.events(&session, 0).await;
        assert_eq!(page["state"], json!("cancelled"));
        assert_eq!(page["next_cursor"], json!(TURN_EVENTS));
        assert_eq!(page["events"].as_array().map(Vec::len), Some(4));
    }
}

#[tokio::test]
async fn a_cancelled_session_read_partway_stays_readable() {
    let mut run = fake(instant()).await;
    let client = &mut run.client;
    let session = finished_turn(client).await;
    cancel(client, &session).await;

    for cursor in [1, 1, TURN_EVENTS - 1, TURN_EVENTS - 1] {
        let page = client.events(&session, cursor).await;
        assert_eq!(page["next_cursor"], json!(TURN_EVENTS));
        assert_eq!(
            page["events"].as_array().map(Vec::len),
            usize::try_from(TURN_EVENTS - cursor).ok()
        );
    }
    let again = client.events(&session, 0).await;
    assert_eq!(again["next_cursor"], json!(TURN_EVENTS));
}

#[tokio::test]
async fn a_cursor_past_the_end_does_not_drop_a_cancelled_session() {
    let mut run = fake(instant()).await;
    let client = &mut run.client;
    let session = finished_turn(client).await;
    cancel(client, &session).await;

    let past = json!({"session_id": session, "cursor": TURN_EVENTS + 1});
    assert_eq!(
        client.err("stream_events", past).await,
        "cursor_out_of_range"
    );
    let page = client.events(&session, 0).await;
    assert_eq!(page["next_cursor"], json!(TURN_EVENTS));
}

#[tokio::test]
async fn a_session_that_is_not_cancelled_is_kept_when_read_to_its_end() {
    let mut run = fake(instant()).await;
    let client = &mut run.client;
    let session = finished_turn(client).await;

    for _ in 0..2 {
        let tail = client.events(&session, TURN_EVENTS).await;
        assert_eq!(tail["state"], json!("idle"));
        assert_eq!(tail["events"], json!([]));
    }
    cancel(client, &session).await;
    let tail = client.events(&session, TURN_EVENTS).await;
    assert_eq!(tail["state"], json!("cancelled"));
}

#[tokio::test]
async fn a_dropped_session_frees_nothing_a_live_one_needs() {
    let mut run = fake(instant().max_sessions(1)).await;
    let client = &mut run.client;
    let first = client.start_session().await;
    cancel(client, &first).await;
    client.events(&first, 0).await;
    let second = client.start_session().await;
    assert_ne!(first, second);
    let args = json!({"session_id": first, "cursor": 0});
    assert_eq!(client.err("stream_events", args).await, "unknown_session");
    assert_eq!(client.events(&second, 0).await["state"], json!("idle"));
}
