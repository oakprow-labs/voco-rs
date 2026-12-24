mod common;

use std::time::Duration;

use common::{config, endpointer, pattern_frames, run, started, stopped};
use voco_vad::{Endpointer, EndpointerConfig, VadError, VadEvent};

const RATES: [u32; 2] = [8_000, 16_000];

fn s(n: usize) -> String {
    "S".repeat(n)
}

fn q(n: usize) -> String {
    ".".repeat(n)
}

#[test]
fn config_defaults_and_setters() {
    let default = EndpointerConfig::default();
    assert_eq!(default.threshold(), 0.5);
    assert_eq!(default.min_speech(), Duration::from_millis(96));
    assert_eq!(default.min_silence(), Duration::from_millis(320));

    let custom = EndpointerConfig::default()
        .with_threshold(0.8)
        .with_min_speech(Duration::from_millis(40))
        .with_min_silence(Duration::from_millis(70));
    assert_eq!(custom.threshold(), 0.8);
    assert_eq!(custom.min_speech(), Duration::from_millis(40));
    assert_eq!(custom.min_silence(), Duration::from_millis(70));
}

#[test]
fn rejects_threshold_outside_unit_range() {
    for threshold in [-0.01, 1.01, f32::NAN, f32::INFINITY] {
        let config = EndpointerConfig::default().with_threshold(threshold);
        let result = Endpointer::new(common::RmsVad::new(16_000), config);
        assert!(
            matches!(result, Err(VadError::InvalidConfig(_))),
            "threshold {threshold} was accepted"
        );
    }
}

#[test]
fn accepts_threshold_at_both_ends_of_the_unit_range() {
    for threshold in [0.0, 1.0] {
        let config = EndpointerConfig::default().with_threshold(threshold);
        assert!(Endpointer::new(common::RmsVad::new(16_000), config).is_ok());
    }
}

#[test]
fn speech_exactly_at_min_speech_starts() {
    for rate in RATES {
        let mut ep = endpointer(rate, config(5, 3)).unwrap();
        let pattern = format!("{}{}{}", q(4), s(5), q(10));
        let events = run(&mut ep, &pattern, rate).unwrap();
        assert_eq!(events[0], (8, started(4)), "rate {rate}");
    }
}

#[test]
fn speech_one_frame_under_min_speech_is_discarded() {
    for rate in RATES {
        let mut ep = endpointer(rate, config(5, 3)).unwrap();
        let pattern = format!("{}{}{}", q(4), s(4), q(10));
        assert_eq!(run(&mut ep, &pattern, rate).unwrap(), vec![], "rate {rate}");
        assert!(!ep.is_speaking());
    }
}

#[test]
fn speech_one_frame_over_min_speech_starts_on_the_same_frame() {
    for rate in RATES {
        let mut ep = endpointer(rate, config(5, 3)).unwrap();
        let pattern = format!("{}{}{}", q(4), s(6), q(10));
        let events = run(&mut ep, &pattern, rate).unwrap();
        assert_eq!(events[0], (8, started(4)), "rate {rate}");
        assert_eq!(events[1], (12, stopped(10)), "rate {rate}");
    }
}

#[test]
fn silence_exactly_at_min_silence_stops() {
    for rate in RATES {
        let mut ep = endpointer(rate, config(2, 3)).unwrap();
        let pattern = format!("{}{}{}", s(6), q(3), s(0));
        let events = run(&mut ep, &pattern, rate).unwrap();
        assert_eq!(
            events,
            vec![(1, started(0)), (8, stopped(6))],
            "rate {rate}"
        );
    }
}

#[test]
fn silence_one_frame_under_min_silence_is_bridged() {
    for rate in RATES {
        let mut ep = endpointer(rate, config(2, 3)).unwrap();
        let pattern = format!("{}{}{}{}", s(6), q(2), s(6), q(5));
        let events = run(&mut ep, &pattern, rate).unwrap();
        assert_eq!(
            events,
            vec![(1, started(0)), (16, stopped(14))],
            "rate {rate}"
        );
    }
}

#[test]
fn silence_one_frame_over_min_silence_stops_at_the_start_of_the_silence() {
    for rate in RATES {
        let mut ep = endpointer(rate, config(2, 3)).unwrap();
        let pattern = format!("{}{}{}", s(6), q(4), s(0));
        let events = run(&mut ep, &pattern, rate).unwrap();
        assert_eq!(
            events,
            vec![(1, started(0)), (8, stopped(6))],
            "rate {rate}"
        );
    }
}

#[test]
fn speech_after_a_stop_starts_a_second_segment() {
    for rate in RATES {
        let mut ep = endpointer(rate, config(2, 3)).unwrap();
        let pattern = format!("{}{}{}{}", s(4), q(5), s(4), q(5));
        let events = run(&mut ep, &pattern, rate).unwrap();
        assert_eq!(
            events,
            vec![
                (1, started(0)),
                (6, stopped(4)),
                (10, started(9)),
                (15, stopped(13)),
            ],
            "rate {rate}"
        );
    }
}

#[test]
fn speech_in_the_very_first_frame_starts_at_zero() {
    for rate in RATES {
        let mut ep = endpointer(rate, config(1, 3)).unwrap();
        let pattern = format!("{}{}", s(3), q(5));
        let events = run(&mut ep, &pattern, rate).unwrap();
        assert_eq!(events[0], (0, started(0)), "rate {rate}");
    }
}

#[test]
fn stop_on_the_last_pushed_frame_needs_no_finish() {
    for rate in RATES {
        let mut ep = endpointer(rate, config(2, 3)).unwrap();
        let frames = pattern_frames(&format!("{}{}", s(5), q(3)), rate);
        let mut events = Vec::new();
        for (index, frame) in frames.iter().enumerate() {
            if let Some(event) = ep.push(frame).unwrap() {
                events.push((index, event));
            }
        }
        assert_eq!(
            events,
            vec![(1, started(0)), (7, stopped(5))],
            "rate {rate}"
        );
        assert_eq!(ep.finish().unwrap(), None);
    }
}

#[test]
fn speech_through_the_last_frame_stops_at_finish() {
    for rate in RATES {
        let mut ep = endpointer(rate, config(2, 3)).unwrap();
        let events = run(&mut ep, &format!("{}{}", q(2), s(6)), rate).unwrap();
        assert_eq!(
            events,
            vec![(3, started(2)), (8, stopped(8))],
            "rate {rate}"
        );
    }
}

#[test]
fn partial_silence_at_the_end_stops_at_finish_when_under_min_silence() {
    for rate in RATES {
        let mut ep = endpointer(rate, config(2, 3)).unwrap();
        let events = run(&mut ep, &format!("{}{}", s(5), q(2)), rate).unwrap();
        assert_eq!(
            events,
            vec![(1, started(0)), (7, stopped(5))],
            "rate {rate}"
        );
    }
}

#[test]
fn finish_drops_a_pending_start() {
    for rate in RATES {
        let mut ep = endpointer(rate, config(5, 3)).unwrap();
        assert_eq!(
            run(&mut ep, &format!("{}{}", q(3), s(4)), rate).unwrap(),
            vec![]
        );
    }
}

#[test]
fn an_unvoiced_frame_resets_the_start_run() {
    for rate in RATES {
        let mut ep = endpointer(rate, config(5, 3)).unwrap();
        let pattern = format!("{}.{}{}", s(4), s(4), q(8));
        assert_eq!(run(&mut ep, &pattern, rate).unwrap(), vec![], "rate {rate}");
    }
}

#[test]
fn faint_noise_is_not_speech() {
    for rate in RATES {
        let mut ep = endpointer(rate, config(2, 3)).unwrap();
        let events = run(&mut ep, &"~".repeat(50), rate).unwrap();
        assert_eq!(events, vec![], "rate {rate}");
    }
}

#[test]
fn noise_between_words_counts_as_silence() {
    for rate in RATES {
        let mut ep = endpointer(rate, config(2, 3)).unwrap();
        let pattern = format!("{}~~~{}", s(4), q(3));
        let events = run(&mut ep, &pattern, rate).unwrap();
        assert_eq!(
            events,
            vec![(1, started(0)), (6, stopped(4))],
            "rate {rate}"
        );
    }
}

#[test]
fn zero_durations_need_one_frame() {
    for rate in RATES {
        let config = EndpointerConfig::default()
            .with_min_speech(Duration::ZERO)
            .with_min_silence(Duration::ZERO);
        let mut ep = endpointer(rate, config).unwrap();
        let events = run(&mut ep, "S.S.", rate).unwrap();
        assert_eq!(
            events,
            vec![
                (0, started(0)),
                (1, stopped(1)),
                (2, started(2)),
                (3, stopped(3)),
            ],
            "rate {rate}"
        );
    }
}

#[test]
fn a_duration_between_frames_rounds_up_to_whole_frames() {
    for rate in RATES {
        let config = EndpointerConfig::default()
            .with_min_speech(Duration::from_millis(41))
            .with_min_silence(Duration::from_millis(21));
        let mut under = endpointer(rate, config.clone()).unwrap();
        assert_eq!(
            run(&mut under, &format!("{}{}", s(4), q(6)), rate).unwrap(),
            vec![]
        );

        let mut at = endpointer(rate, config).unwrap();
        let events = run(&mut at, &format!("{}{}", s(5), q(6)), rate).unwrap();
        assert_eq!(
            events,
            vec![(4, started(0)), (7, stopped(5))],
            "rate {rate}"
        );
    }
}

#[test]
fn threshold_is_inclusive() {
    for rate in RATES {
        let frame_len = (rate / 100) as usize;
        let level = vec![0.25_f32; frame_len];
        let config = config(1, 1).with_threshold(0.5);
        let mut ep = endpointer(rate, config).unwrap();
        assert_eq!(
            ep.push(&level).unwrap(),
            Some(started(0)),
            "score equal to the threshold is voiced, rate {rate}"
        );

        let config = common::config(1, 1).with_threshold(0.5000001);
        let mut ep = endpointer(rate, config).unwrap();
        assert_eq!(ep.push(&level).unwrap(), None, "just above, rate {rate}");
    }
}

#[test]
fn is_speaking_follows_the_events() {
    let rate = 16_000;
    let mut ep = endpointer(rate, config(2, 3)).unwrap();
    let frames = pattern_frames(&format!("{}{}", s(3), q(3)), rate);
    let seen: Vec<bool> = frames
        .iter()
        .map(|frame| {
            ep.push(frame).unwrap();
            ep.is_speaking()
        })
        .collect();
    assert_eq!(seen, vec![false, true, true, true, true, false]);
}

#[test]
fn a_silence_that_may_still_end_the_speech_is_told() {
    for rate in RATES {
        let mut ep = endpointer(rate, config(2, 3)).unwrap();
        // Silence before speech, a gap that voice closes, and the end of the speech.
        let frames = pattern_frames("..SSS..S~~..SS.", rate);
        let seen: Vec<Duration> = frames
            .iter()
            .map(|frame| {
                ep.push(frame).unwrap();
                ep.pending_silence()
            })
            .collect();
        let expected = [0, 0, 0, 0, 0, 1, 2, 0, 1, 2, 0, 0, 0, 0, 1];
        assert_eq!(seen, expected.map(common::frames_to_duration));
        ep.reset();
        assert_eq!(ep.pending_silence(), Duration::ZERO);
    }
}

#[test]
fn wrong_frame_length_is_an_error_and_leaves_state_unchanged() {
    let rate = 16_000;
    let mut ep = endpointer(rate, config(2, 3)).unwrap();
    let frames = pattern_frames("SS", rate);
    ep.push(&frames[0]).unwrap();

    for bad in [0, 159, 161, 320] {
        let result = ep.push(&vec![0.0; bad]);
        assert_eq!(
            result,
            Err(VadError::InvalidFrameLength {
                expected: 160,
                got: bad
            })
        );
    }

    assert_eq!(ep.push(&frames[1]).unwrap(), Some(started(0)));
}

#[test]
fn reset_restarts_the_stream_clock_and_closes_speech() {
    let rate = 16_000;
    let mut ep = endpointer(rate, config(2, 3)).unwrap();
    let first = run(&mut ep, &format!("{}{}", q(2), s(4)), rate).unwrap();
    assert_eq!(first, vec![(3, started(2)), (6, stopped(6))]);

    ep.reset();
    assert!(!ep.is_speaking());
    let second = run(&mut ep, &format!("{}{}", q(1), s(3)), rate).unwrap();
    assert_eq!(second, vec![(2, started(1)), (4, stopped(4))]);
}

#[test]
fn stream_time_is_exact_over_a_long_stream() {
    for rate in RATES {
        let mut ep = endpointer(rate, config(2, 3)).unwrap();
        let pattern = format!("{}{}{}", q(60_000), s(10), q(5));
        let events = run(&mut ep, &pattern, rate).unwrap();
        assert_eq!(
            events,
            vec![(60_001, started(60_000)), (60_012, stopped(60_010))],
            "rate {rate}"
        );
    }
}

#[test]
fn event_kinds_are_distinct() {
    assert_ne!(started(1), stopped(1));
    assert!(matches!(started(1), VadEvent::SpeechStarted { .. }));
}
