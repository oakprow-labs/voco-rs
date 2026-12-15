use voco_core::{Error, HeardTextTracker, PlayedUpTo};

const TEXT: &str = "one two three";

fn tracker() -> Result<HeardTextTracker, Error> {
    let mut tracker = HeardTextTracker::new();
    tracker.push_text(TEXT);
    tracker.push_audio(100, 0..4)?;
    tracker.push_audio(50, 4..8)?;
    tracker.push_audio(200, 8..13)?;
    Ok(tracker)
}

#[test]
fn a_new_tracker_has_heard_nothing() {
    let tracker = HeardTextTracker::new();
    assert_eq!(tracker.text(), "");
    assert_eq!(tracker.queued_frames(), 0);
    assert_eq!(tracker.heard_text(PlayedUpTo(0)), "");
    assert_eq!(tracker.heard_text(PlayedUpTo(u64::MAX)), "");
}

#[test]
fn text_and_queued_frames_accumulate() {
    let tracker = tracker().unwrap();
    assert_eq!(tracker.text(), TEXT);
    assert_eq!(tracker.queued_frames(), 350);
}

#[test]
fn nothing_is_heard_at_sample_zero() {
    assert_eq!(tracker().unwrap().heard_text(PlayedUpTo(0)), "");
}

#[test]
fn a_chunk_is_heard_only_once_its_last_sample_has_played() {
    let tracker = tracker().unwrap();
    assert_eq!(tracker.heard_text(PlayedUpTo(99)), "");
    assert_eq!(tracker.heard_text(PlayedUpTo(100)), "one ");
    assert_eq!(tracker.heard_text(PlayedUpTo(101)), "one ");
}

#[test]
fn later_chunk_boundaries_follow_the_same_rule() {
    let tracker = tracker().unwrap();
    assert_eq!(tracker.heard_text(PlayedUpTo(149)), "one ");
    assert_eq!(tracker.heard_text(PlayedUpTo(150)), "one two ");
    assert_eq!(tracker.heard_text(PlayedUpTo(151)), "one two ");
    assert_eq!(tracker.heard_text(PlayedUpTo(349)), "one two ");
    assert_eq!(tracker.heard_text(PlayedUpTo(350)), TEXT);
}

#[test]
fn playing_past_the_last_sample_hears_everything() {
    let tracker = tracker().unwrap();
    assert_eq!(tracker.heard_text(PlayedUpTo(351)), TEXT);
    assert_eq!(tracker.heard_text(PlayedUpTo(u64::MAX)), TEXT);
}

#[test]
fn text_without_audio_is_not_heard() {
    let mut tracker = tracker().unwrap();
    tracker.push_text(" four");
    assert_eq!(tracker.text(), "one two three four");
    assert_eq!(tracker.heard_text(PlayedUpTo(u64::MAX)), TEXT);
}

#[test]
fn heard_text_is_a_prefix_up_to_the_last_heard_range_end() {
    let mut tracker = HeardTextTracker::new();
    tracker.push_text("a, b");
    tracker.push_audio(10, 0..1).unwrap();
    tracker.push_audio(10, 3..4).unwrap();
    assert_eq!(tracker.heard_text(PlayedUpTo(10)), "a");
    assert_eq!(tracker.heard_text(PlayedUpTo(20)), "a, b");
}

#[test]
fn a_chunk_of_zero_frames_is_heard_with_the_audio_before_it() {
    let mut tracker = HeardTextTracker::new();
    tracker.push_text("ab");
    tracker.push_audio(0, 0..1).unwrap();
    tracker.push_audio(10, 1..2).unwrap();
    assert_eq!(tracker.heard_text(PlayedUpTo(0)), "");
    assert_eq!(tracker.heard_text(PlayedUpTo(1)), "a");
    assert_eq!(tracker.heard_text(PlayedUpTo(9)), "a");
    assert_eq!(tracker.heard_text(PlayedUpTo(10)), "ab");
}

#[test]
fn a_range_past_the_text_is_refused() {
    let mut tracker = HeardTextTracker::new();
    tracker.push_text("abc");
    assert!(tracker.push_audio(10, 0..3).is_ok());
    assert!(matches!(
        tracker.push_audio(10, 3..4),
        Err(Error::Backend(_))
    ));
    assert_eq!(tracker.queued_frames(), 10);
}

#[test]
fn a_reversed_range_is_refused() {
    let mut tracker = HeardTextTracker::new();
    tracker.push_text("abc");
    let reversed = std::ops::Range { start: 2, end: 1 };
    assert!(matches!(
        tracker.push_audio(10, reversed),
        Err(Error::Backend(_))
    ));
    assert_eq!(tracker.queued_frames(), 0);
}

#[test]
fn a_range_ending_inside_a_character_is_refused() {
    let mut tracker = HeardTextTracker::new();
    tracker.push_text("é!");
    assert!(matches!(
        tracker.push_audio(10, 0..1),
        Err(Error::Backend(_))
    ));
    assert!(tracker.push_audio(10, 0..2).is_ok());
    assert_eq!(tracker.heard_text(PlayedUpTo(10)), "é");
}

#[test]
fn a_range_ending_before_an_earlier_one_is_refused() {
    let mut tracker = HeardTextTracker::new();
    tracker.push_text("abcd");
    tracker.push_audio(10, 0..3).unwrap();
    assert!(matches!(
        tracker.push_audio(10, 1..2),
        Err(Error::Backend(_))
    ));
    assert!(tracker.push_audio(10, 3..3).is_ok());
    assert_eq!(tracker.queued_frames(), 20);
}

#[test]
fn clear_forgets_text_and_audio() {
    let mut tracker = tracker().unwrap();
    tracker.clear();
    assert_eq!(tracker.text(), "");
    assert_eq!(tracker.queued_frames(), 0);
    assert_eq!(tracker.heard_text(PlayedUpTo(u64::MAX)), "");
}

#[test]
fn a_chunk_of_zero_frames_after_audio_is_heard_with_that_audio() {
    let mut tracker = HeardTextTracker::new();
    tracker.push_text("abc");
    tracker.push_audio(10, 0..1).unwrap();
    tracker.push_audio(0, 1..2).unwrap();
    tracker.push_audio(10, 2..3).unwrap();
    assert_eq!(tracker.heard_text(PlayedUpTo(9)), "");
    assert_eq!(tracker.heard_text(PlayedUpTo(10)), "ab");
    assert_eq!(tracker.heard_text(PlayedUpTo(19)), "ab");
    assert_eq!(tracker.heard_text(PlayedUpTo(20)), "abc");
}
