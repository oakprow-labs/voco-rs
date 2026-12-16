use voco_core::AudioFrame;
use voco_ffi::{Session, SessionError};

const GOLDEN: &str = include_str!("../../voco-wire/tests/golden/fake_conversation.jsonl");

fn feed_input(session: &mut Session) {
    for _ in 0..3 {
        assert_eq!(
            session.feed(AudioFrame::new(vec![0.0; 160], 16_000)),
            Ok(())
        );
    }
}

fn finished_session() -> Session {
    let mut session = Session::scripted();
    feed_input(&mut session);
    assert_eq!(session.finish(), Ok(()));
    session
}

fn drain(session: &mut Session) -> Vec<String> {
    let mut lines = Vec::new();
    while let Some(line) = session.peek_event() {
        lines.push(line.to_owned());
        session.pop_event();
    }
    lines
}

fn field(object: &str, name: &str) -> Option<u64> {
    let key = format!("\"{name}\":");
    let start = object.find(&key)? + key.len();
    let digits: String = object[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

struct AudioRef {
    id: u64,
    sample_rate: u64,
    samples: u64,
}

fn audio_ref(line: &str) -> Option<AudioRef> {
    let start = line.find("\"audio\":{")? + "\"audio\":".len();
    let object = &line[start..start + line[start..].find('}')? + 1];
    Some(AudioRef {
        id: field(object, "id")?,
        sample_rate: field(object, "sample_rate")?,
        samples: field(object, "samples")?,
    })
}

#[test]
fn scripted_session_reproduces_the_golden_log() {
    let mut session = finished_session();
    let mut log = String::new();
    for line in drain(&mut session) {
        log.push_str(&line);
        log.push('\n');
    }
    assert_eq!(log, GOLDEN);
}

#[test]
fn peek_returns_the_same_line_until_pop() {
    let mut session = finished_session();
    let first = session.peek_event().map(str::to_owned);
    assert_eq!(first.as_deref(), GOLDEN.lines().next());
    assert_eq!(session.peek_event().map(str::to_owned), first);
    session.pop_event();
    assert_eq!(session.peek_event(), GOLDEN.lines().nth(1));
}

#[test]
fn no_events_before_finish() {
    let mut session = Session::scripted();
    feed_input(&mut session);
    assert_eq!(session.peek_event(), None);
    assert!(session.audio(0).is_none());
}

#[test]
fn feed_after_finish_is_a_state_error() {
    let mut session = finished_session();
    let result = session.feed(AudioFrame::new(vec![0.0; 160], 16_000));
    assert!(matches!(result, Err(SessionError::BadState(_))));
}

#[test]
fn finish_twice_is_a_state_error() {
    let mut session = finished_session();
    assert!(matches!(session.finish(), Err(SessionError::BadState(_))));
}

#[test]
fn cancel_before_finish_accepts_input_and_yields_no_events() {
    let mut session = Session::scripted();
    feed_input(&mut session);
    session.cancel();
    feed_input(&mut session);
    assert_eq!(session.finish(), Ok(()));
    assert_eq!(session.peek_event(), None);
    assert!(session.audio(0).is_none());
}

#[test]
fn cancel_after_finish_clears_events_and_audio() {
    let mut session = finished_session();
    assert!(session.peek_event().is_some());
    assert!(session.audio(0).is_some());
    session.cancel();
    assert_eq!(session.peek_event(), None);
    assert!(session.audio(0).is_none());
    let result = session.feed(AudioFrame::new(vec![0.0; 160], 16_000));
    assert!(matches!(result, Err(SessionError::BadState(_))));
}

#[test]
fn cancel_is_idempotent() {
    let mut session = finished_session();
    session.cancel();
    session.cancel();
    assert_eq!(session.peek_event(), None);
}

#[test]
fn audio_ids_end_at_the_last_referenced_frame() {
    let mut session = finished_session();
    let last = drain(&mut session)
        .iter()
        .filter_map(|line| audio_ref(line))
        .map(|reference| reference.id)
        .max()
        .expect("the golden log references audio");
    assert!(session.audio(last).is_some());
    assert!(session.audio(last + 1).is_none());
    assert!(session.audio(u64::MAX).is_none());
}

#[test]
fn audio_frames_match_their_event_references() {
    let mut session = finished_session();
    let references: Vec<AudioRef> = drain(&mut session)
        .iter()
        .filter_map(|line| audio_ref(line))
        .collect();
    assert!(!references.is_empty());
    for reference in references {
        let frame = session.audio(reference.id).expect("referenced frame");
        assert_eq!(u64::from(frame.sample_rate), reference.sample_rate);
        assert_eq!(frame.samples.len() as u64, reference.samples);
    }
}

#[test]
fn errors_display_their_text() {
    assert_eq!(
        SessionError::BadState("input already finished").to_string(),
        "bad state: input already finished"
    );
    assert_eq!(
        SessionError::Backend("stt failed".into()).to_string(),
        "backend error: stt failed"
    );
}

#[test]
fn errors_are_std_errors() {
    let error: Box<dyn std::error::Error> = Box::new(SessionError::BadState("x"));
    assert!(error.source().is_none());
}

#[test]
fn debug_summarises_state_without_samples() {
    let fresh = format!("{:?}", Session::scripted());
    assert!(fresh.starts_with("Session"), "{fresh}");
    assert!(fresh.contains("finished: false"), "{fresh}");
    assert!(fresh.contains("queued_events: 0"), "{fresh}");

    let finished = format!("{:?}", finished_session());
    assert!(finished.contains("finished: true"), "{finished}");
    assert!(!finished.contains("queued_events: 0"), "{finished}");
    assert!(!finished.contains("0.0"), "{finished}");
}
