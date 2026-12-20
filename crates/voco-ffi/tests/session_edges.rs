use voco_core::AudioFrame;
use voco_ffi::{Session, SessionError};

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

#[test]
fn audio_is_the_same_frame_on_every_read_and_survives_event_consumption() {
    let mut session = finished_session();
    while session.peek_event().is_some() {
        session.pop_event();
    }
    let first = session.audio(0).map(|frame| frame.samples.len());
    assert_eq!(first, Some(272));
    assert_eq!(session.audio(0).map(|frame| frame.samples.len()), first);
}

#[test]
fn audio_ids_past_the_last_frame_and_at_the_extremes_are_unknown() {
    let session = finished_session();
    assert!(session.audio(0).is_some());
    for id in [1, 2, u64::from(u32::MAX), u64::MAX] {
        assert!(session.audio(id).is_none());
    }
}

#[test]
fn audio_before_finish_is_unknown() {
    assert!(Session::scripted().audio(0).is_none());
}

#[test]
fn cancel_drops_the_audio() {
    let mut session = finished_session();
    session.cancel();
    assert!(session.audio(0).is_none());
}

#[test]
fn a_zero_length_frame_is_accepted() {
    let mut session = Session::scripted();
    assert_eq!(session.feed(AudioFrame::new(Vec::new(), 16_000)), Ok(()));
    assert_eq!(session.finish(), Ok(()));
}

#[test]
fn every_call_after_a_cancel_before_finish_returns_a_result() {
    let mut session = Session::scripted();
    session.cancel();
    assert_eq!(session.feed(AudioFrame::new(vec![0.0], 16_000)), Ok(()));
    assert_eq!(session.finish(), Ok(()));
    assert_eq!(session.peek_event(), None);
    session.pop_event();
    assert!(session.audio(0).is_none());
}

#[test]
fn every_call_after_a_cancel_after_finish_returns_a_result() {
    let mut session = finished_session();
    session.cancel();
    assert!(matches!(
        session.feed(AudioFrame::new(vec![0.0], 16_000)),
        Err(SessionError::BadState(_))
    ));
    assert!(matches!(session.finish(), Err(SessionError::BadState(_))));
    assert_eq!(session.peek_event(), None);
    session.pop_event();
    assert!(session.audio(0).is_none());
}
