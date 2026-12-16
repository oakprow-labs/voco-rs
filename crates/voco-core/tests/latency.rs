use std::num::NonZeroUsize;
use std::time::Duration;

use voco_core::{
    Clock, LatencyReport, LatencyRow, LatencyTracer, ManualClock, Mark, MonotonicClock, TraceError,
    TurnId, percentile,
};

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn millis(values: &[u64]) -> Vec<Duration> {
    values.iter().copied().map(ms).collect()
}

fn capacity(value: usize) -> NonZeroUsize {
    assert_ne!(value, 0, "a tracer needs room for at least one turn");
    NonZeroUsize::new(value).unwrap_or(NonZeroUsize::MIN)
}

fn tracer(turns: usize) -> (ManualClock, LatencyTracer<ManualClock>) {
    let clock = ManualClock::new();
    (clock.clone(), LatencyTracer::new(clock, capacity(turns)))
}

fn record_at(
    clock: &ManualClock,
    tracer: &mut LatencyTracer<ManualClock>,
    turn: u64,
    mark: Mark,
    at_ms: u64,
) {
    clock.set(ms(at_ms));
    assert_eq!(tracer.record(TurnId(turn), mark), Ok(()));
}

fn full_turn(clock: &ManualClock, tracer: &mut LatencyTracer<ManualClock>, turn: u64, base: u64) {
    record_at(clock, tracer, turn, Mark::SpeechEnd, base);
    record_at(clock, tracer, turn, Mark::EndpointDecision, base + 300);
    record_at(clock, tracer, turn, Mark::SttFinal, base + 350);
    record_at(clock, tracer, turn, Mark::MidRequest, base + 350);
    record_at(clock, tracer, turn, Mark::FirstMidToken, base + 650);
    record_at(clock, tracer, turn, Mark::TtsRequest, base + 650);
    record_at(clock, tracer, turn, Mark::FirstTtsAudio, base + 800);
    record_at(clock, tracer, turn, Mark::FirstSpeakerSample, base + 820);
}

#[test]
fn percentile_of_no_samples_is_none() {
    assert_eq!(percentile(&[], 50), None);
    assert_eq!(percentile(&[], 90), None);
}

#[test]
fn percentile_of_one_sample_is_that_sample() {
    let samples = millis(&[42]);
    assert_eq!(percentile(&samples, 1), Some(ms(42)));
    assert_eq!(percentile(&samples, 50), Some(ms(42)));
    assert_eq!(percentile(&samples, 90), Some(ms(42)));
    assert_eq!(percentile(&samples, 100), Some(ms(42)));
}

#[test]
fn percentile_of_two_samples_uses_nearest_rank_on_unsorted_input() {
    let samples = millis(&[20, 10]);
    assert_eq!(percentile(&samples, 50), Some(ms(10)));
    assert_eq!(percentile(&samples, 51), Some(ms(20)));
    assert_eq!(percentile(&samples, 90), Some(ms(20)));
}

#[test]
fn percentile_of_ten_samples_rounds_the_rank_up() {
    let samples = millis(&[10, 9, 8, 7, 6, 5, 4, 3, 2, 1]);
    assert_eq!(percentile(&samples, 10), Some(ms(1)));
    assert_eq!(percentile(&samples, 11), Some(ms(2)));
    assert_eq!(percentile(&samples, 50), Some(ms(5)));
    assert_eq!(percentile(&samples, 90), Some(ms(9)));
    assert_eq!(percentile(&samples, 91), Some(ms(10)));
    assert_eq!(percentile(&samples, 100), Some(ms(10)));
}

#[test]
fn percentile_of_eleven_samples() {
    let samples = millis(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
    assert_eq!(percentile(&samples, 50), Some(ms(6)));
    assert_eq!(percentile(&samples, 90), Some(ms(10)));
}

#[test]
fn percentile_with_ties() {
    assert_eq!(percentile(&millis(&[5, 7, 5, 5]), 50), Some(ms(5)));
    assert_eq!(percentile(&millis(&[5, 7, 5, 5]), 75), Some(ms(5)));
    assert_eq!(percentile(&millis(&[5, 7, 5, 5]), 76), Some(ms(7)));
    assert_eq!(percentile(&millis(&[7, 7, 7, 7]), 90), Some(ms(7)));
}

#[test]
fn percentile_outside_one_to_hundred_is_none() {
    let samples = millis(&[1, 2, 3]);
    assert_eq!(percentile(&samples, 0), None);
    assert_eq!(percentile(&samples, 101), None);
}

#[test]
fn rows_follow_the_section_four_table_in_order() {
    assert_eq!(
        LatencyRow::ALL,
        [
            LatencyRow::Endpointing,
            LatencyRow::SttFinal,
            LatencyRow::MidFirstToken,
            LatencyRow::TtsFirstAudio,
            LatencyRow::Total,
        ]
    );
    assert_eq!(
        LatencyRow::Endpointing.span(),
        (Mark::SpeechEnd, Mark::EndpointDecision)
    );
    assert_eq!(
        LatencyRow::SttFinal.span(),
        (Mark::EndpointDecision, Mark::SttFinal)
    );
    assert_eq!(
        LatencyRow::MidFirstToken.span(),
        (Mark::MidRequest, Mark::FirstMidToken)
    );
    assert_eq!(
        LatencyRow::TtsFirstAudio.span(),
        (Mark::TtsRequest, Mark::FirstTtsAudio)
    );
    assert_eq!(
        LatencyRow::Total.span(),
        (Mark::SpeechEnd, Mark::FirstSpeakerSample)
    );
}

#[test]
fn a_turn_yields_each_row_from_its_marks() {
    let (clock, mut tracer) = tracer(4);
    full_turn(&clock, &mut tracer, 1, 1_000);
    let turn = tracer.turns().next().unwrap();
    assert_eq!(turn.turn_id(), TurnId(1));
    assert_eq!(turn.mark(Mark::SpeechEnd), Some(ms(1_000)));
    assert_eq!(turn.mark(Mark::SpeculationStart), None);
    assert_eq!(turn.row(LatencyRow::Endpointing), Some(ms(300)));
    assert_eq!(turn.row(LatencyRow::SttFinal), Some(ms(50)));
    assert_eq!(turn.row(LatencyRow::MidFirstToken), Some(ms(300)));
    assert_eq!(turn.row(LatencyRow::TtsFirstAudio), Some(ms(150)));
    assert_eq!(turn.row(LatencyRow::Total), Some(ms(820)));
}

#[test]
fn a_mark_recorded_twice_keeps_the_first_time() {
    let (clock, mut tracer) = tracer(1);
    record_at(&clock, &mut tracer, 1, Mark::MidRequest, 10);
    record_at(&clock, &mut tracer, 1, Mark::FirstMidToken, 20);
    record_at(&clock, &mut tracer, 1, Mark::FirstMidToken, 30);
    let turn = tracer.turns().next().unwrap();
    assert_eq!(turn.mark(Mark::FirstMidToken), Some(ms(20)));
    assert_eq!(turn.row(LatencyRow::MidFirstToken), Some(ms(10)));
}

#[test]
fn an_stt_final_before_the_endpoint_counts_as_zero() {
    let (clock, mut tracer) = tracer(1);
    record_at(&clock, &mut tracer, 1, Mark::SttFinal, 100);
    record_at(&clock, &mut tracer, 1, Mark::EndpointDecision, 400);
    let turn = tracer.turns().next().unwrap();
    assert_eq!(turn.row(LatencyRow::SttFinal), Some(Duration::ZERO));
}

#[test]
fn a_clock_at_the_same_time_is_accepted() {
    let (clock, mut tracer) = tracer(1);
    record_at(&clock, &mut tracer, 1, Mark::SpeechEnd, 500);
    assert_eq!(tracer.record(TurnId(1), Mark::EndpointDecision), Ok(()));
    let turn = tracer.turns().next().unwrap();
    assert_eq!(turn.row(LatencyRow::Endpointing), Some(Duration::ZERO));
}

#[test]
fn a_clock_going_backwards_is_rejected_and_records_nothing() {
    let (clock, mut tracer) = tracer(2);
    record_at(&clock, &mut tracer, 1, Mark::SpeechEnd, 500);
    clock.set(ms(500) - Duration::from_nanos(1));
    assert_eq!(
        tracer.record(TurnId(1), Mark::EndpointDecision),
        Err(TraceError::ClockWentBackwards {
            last: ms(500),
            now: ms(500) - Duration::from_nanos(1),
        })
    );
    assert_eq!(
        tracer.record(TurnId(2), Mark::SpeechEnd),
        Err(TraceError::ClockWentBackwards {
            last: ms(500),
            now: ms(500) - Duration::from_nanos(1),
        })
    );
    assert_eq!(tracer.turns().count(), 1);
    let turn = tracer.turns().next().unwrap();
    assert_eq!(turn.mark(Mark::EndpointDecision), None);
}

#[test]
fn memory_is_bounded_by_evicting_the_oldest_turn() {
    let (clock, mut tracer) = tracer(2);
    record_at(&clock, &mut tracer, 1, Mark::SpeechEnd, 10);
    record_at(&clock, &mut tracer, 2, Mark::SpeechEnd, 20);
    assert_eq!(tracer.evicted(), 0);
    record_at(&clock, &mut tracer, 3, Mark::SpeechEnd, 30);
    let ids: Vec<_> = tracer.turns().map(|turn| turn.turn_id()).collect();
    assert_eq!(ids, vec![TurnId(2), TurnId(3)]);
    assert_eq!(tracer.evicted(), 1);
}

#[test]
fn a_mark_for_an_evicted_turn_is_rejected_and_changes_nothing() {
    let (clock, mut tracer) = tracer(2);
    record_at(&clock, &mut tracer, 1, Mark::SpeechEnd, 10);
    record_at(&clock, &mut tracer, 2, Mark::SpeechEnd, 20);
    record_at(&clock, &mut tracer, 3, Mark::SpeechEnd, 30);
    assert_eq!(tracer.evicted(), 1);

    clock.set(ms(40));
    assert_eq!(
        tracer.record(TurnId(1), Mark::FirstSpeakerSample),
        Err(TraceError::TurnEvicted { turn_id: TurnId(1) })
    );
    assert_eq!(
        tracer.begin(TurnId(1)),
        Err(TraceError::TurnEvicted { turn_id: TurnId(1) })
    );
    let ids: Vec<_> = tracer.turns().map(|turn| turn.turn_id()).collect();
    assert_eq!(ids, vec![TurnId(2), TurnId(3)]);
    assert_eq!(tracer.evicted(), 1);
}

#[test]
fn the_turn_just_after_the_newest_evicted_one_is_still_live() {
    let (clock, mut tracer) = tracer(2);
    record_at(&clock, &mut tracer, 1, Mark::SpeechEnd, 10);
    record_at(&clock, &mut tracer, 2, Mark::SpeechEnd, 20);
    record_at(&clock, &mut tracer, 3, Mark::SpeechEnd, 30);
    record_at(&clock, &mut tracer, 2, Mark::FirstSpeakerSample, 40);
    let oldest = tracer.turns().next().unwrap();
    assert_eq!(oldest.turn_id(), TurnId(2));
    assert_eq!(oldest.row(LatencyRow::Total), Some(ms(20)));
    assert_eq!(tracer.evicted(), 1);
}

#[test]
fn a_new_turn_after_an_eviction_is_accepted() {
    let (clock, mut tracer) = tracer(1);
    record_at(&clock, &mut tracer, 1, Mark::SpeechEnd, 10);
    record_at(&clock, &mut tracer, 2, Mark::SpeechEnd, 20);
    assert_eq!(tracer.begin(TurnId(3)), Ok(()));
    let ids: Vec<_> = tracer.turns().map(|turn| turn.turn_id()).collect();
    assert_eq!(ids, vec![TurnId(3)]);
    assert_eq!(tracer.evicted(), 2);
}

#[test]
fn marks_of_an_earlier_live_turn_still_land_in_it() {
    let (clock, mut tracer) = tracer(2);
    record_at(&clock, &mut tracer, 1, Mark::SpeechEnd, 10);
    record_at(&clock, &mut tracer, 2, Mark::SpeechEnd, 20);
    record_at(&clock, &mut tracer, 1, Mark::FirstSpeakerSample, 30);
    let first = tracer.turns().next().unwrap();
    assert_eq!(first.turn_id(), TurnId(1));
    assert_eq!(first.row(LatencyRow::Total), Some(ms(20)));
    assert_eq!(tracer.evicted(), 0);
}

#[test]
fn a_stage_that_never_ends_is_counted_as_incomplete() {
    let (clock, mut tracer) = tracer(3);
    full_turn(&clock, &mut tracer, 1, 0);
    full_turn(&clock, &mut tracer, 2, 10_000);
    record_at(&clock, &mut tracer, 3, Mark::SpeechEnd, 20_000);
    record_at(&clock, &mut tracer, 3, Mark::EndpointDecision, 20_300);
    record_at(&clock, &mut tracer, 3, Mark::SttFinal, 20_350);
    record_at(&clock, &mut tracer, 3, Mark::MidRequest, 20_350);

    let turn = tracer.turns().nth(2).unwrap();
    assert_eq!(turn.row(LatencyRow::MidFirstToken), None);
    assert_eq!(turn.row(LatencyRow::Total), None);

    let report = tracer.report();
    let mid = report.row(LatencyRow::MidFirstToken).unwrap();
    assert_eq!(mid.samples, 2);
    assert_eq!(mid.incomplete, 1);
    assert_eq!(mid.p50, Some(ms(300)));
    let tts = report.row(LatencyRow::TtsFirstAudio).unwrap();
    assert_eq!(tts.samples, 2);
    assert_eq!(tts.incomplete, 0);
    let total = report.row(LatencyRow::Total).unwrap();
    assert_eq!(total.samples, 2);
    assert_eq!(total.incomplete, 1);
    let endpointing = report.row(LatencyRow::Endpointing).unwrap();
    assert_eq!(endpointing.samples, 3);
    assert_eq!(endpointing.incomplete, 0);
}

#[test]
fn an_empty_report_has_every_row_and_no_percentiles() {
    let report = LatencyReport::from_traces(std::iter::empty());
    let rows: Vec<_> = report.rows().iter().map(|summary| summary.row).collect();
    assert_eq!(rows, LatencyRow::ALL.to_vec());
    for summary in report.rows() {
        assert_eq!(summary.samples, 0);
        assert_eq!(summary.incomplete, 0);
        assert_eq!(summary.p50, None);
        assert_eq!(summary.p90, None);
    }
}

#[test]
fn the_report_prints_the_section_four_table() {
    let (clock, mut tracer) = tracer(2);
    full_turn(&clock, &mut tracer, 1, 0);
    record_at(&clock, &mut tracer, 2, Mark::SpeechEnd, 10_000);
    let expected = "\
| Stage | n | incomplete | p50 ms | p90 ms |
|---|---|---|---|---|
| VAD and endpointing | 1 | 1 | 300.0 | 300.0 |
| STT final after endpoint | 1 | 0 | 50.0 | 50.0 |
| LLM time to first token | 1 | 0 | 300.0 | 300.0 |
| TTS first audio | 1 | 0 | 150.0 | 150.0 |
| Total | 1 | 1 | 820.0 | 820.0 |
";
    assert_eq!(tracer.report().to_string(), expected);
}

#[test]
fn an_empty_report_prints_dashes() {
    let report = LatencyReport::from_traces(std::iter::empty());
    let text = report.to_string();
    assert!(text.contains("| Total | 0 | 0 | - | - |"), "{text}");
}

#[test]
fn manual_clock_advances_and_is_shared_between_clones() {
    let clock = ManualClock::new();
    assert_eq!(clock.now(), Duration::ZERO);
    let other = clock.clone();
    other.advance(ms(5));
    assert_eq!(clock.now(), ms(5));
    clock.set(ms(2));
    assert_eq!(other.now(), ms(2));
}

#[test]
fn monotonic_clock_never_goes_backwards() {
    let clock = MonotonicClock::new();
    let first = clock.now();
    let second = clock.now();
    assert!(second >= first);
}

const LATER_MARKS: [Mark; 7] = [
    Mark::SttFinal,
    Mark::SpeculationStart,
    Mark::MidRequest,
    Mark::FirstMidToken,
    Mark::TtsRequest,
    Mark::FirstTtsAudio,
    Mark::FirstSpeakerSample,
];

#[test]
fn a_second_speech_end_before_the_endpoint_replaces_the_first() {
    let (clock, mut tracer) = tracer(1);
    record_at(&clock, &mut tracer, 1, Mark::SpeechEnd, 100);
    record_at(&clock, &mut tracer, 1, Mark::SpeechEnd, 400);
    record_at(&clock, &mut tracer, 1, Mark::EndpointDecision, 700);
    record_at(&clock, &mut tracer, 1, Mark::FirstSpeakerSample, 1_000);
    let turn = tracer.turns().next().unwrap();
    assert_eq!(turn.mark(Mark::SpeechEnd), Some(ms(400)));
    assert_eq!(turn.row(LatencyRow::Endpointing), Some(ms(300)));
    assert_eq!(turn.row(LatencyRow::Total), Some(ms(600)));
}

#[test]
fn resuming_speech_clears_the_discarded_speculation_marks() {
    let (clock, mut tracer) = tracer(1);
    record_at(&clock, &mut tracer, 1, Mark::SpeechEnd, 100);
    record_at(&clock, &mut tracer, 1, Mark::SpeculationStart, 200);
    record_at(&clock, &mut tracer, 1, Mark::MidRequest, 200);
    record_at(&clock, &mut tracer, 1, Mark::FirstMidToken, 250);
    record_at(&clock, &mut tracer, 1, Mark::SpeechEnd, 400);
    let turn = tracer.turns().next().unwrap();
    assert_eq!(turn.mark(Mark::SpeechEnd), Some(ms(400)));
    assert_eq!(turn.mark(Mark::EndpointDecision), None);
    for mark in LATER_MARKS {
        assert_eq!(turn.mark(mark), None, "{mark:?}");
    }
    record_at(&clock, &mut tracer, 1, Mark::SpeculationStart, 500);
    let turn = tracer.turns().next().unwrap();
    assert_eq!(turn.mark(Mark::SpeculationStart), Some(ms(500)));
}

#[test]
fn resuming_speech_clears_an_earlier_stt_final() {
    let (clock, mut tracer) = tracer(1);
    record_at(&clock, &mut tracer, 1, Mark::SpeechEnd, 100);
    record_at(&clock, &mut tracer, 1, Mark::SttFinal, 150);
    record_at(&clock, &mut tracer, 1, Mark::SpeechEnd, 400);
    let turn = tracer.turns().next().unwrap();
    assert_eq!(turn.mark(Mark::SttFinal), None);
}

#[test]
fn a_speech_end_at_or_after_the_endpoint_is_ignored() {
    let (clock, mut tracer) = tracer(1);
    record_at(&clock, &mut tracer, 1, Mark::SpeechEnd, 100);
    record_at(&clock, &mut tracer, 1, Mark::SpeculationStart, 200);
    record_at(&clock, &mut tracer, 1, Mark::EndpointDecision, 400);
    for at in [400, 401] {
        record_at(&clock, &mut tracer, 1, Mark::SpeechEnd, at);
        let turn = tracer.turns().next().unwrap();
        assert_eq!(turn.mark(Mark::SpeechEnd), Some(ms(100)), "at {at}");
        assert_eq!(turn.mark(Mark::SpeculationStart), Some(ms(200)), "at {at}");
        assert_eq!(turn.mark(Mark::EndpointDecision), Some(ms(400)), "at {at}");
    }
}

#[test]
fn a_speech_end_just_before_the_endpoint_wins() {
    let (clock, mut tracer) = tracer(1);
    record_at(&clock, &mut tracer, 1, Mark::SpeechEnd, 100);
    record_at(&clock, &mut tracer, 1, Mark::SpeechEnd, 399);
    record_at(&clock, &mut tracer, 1, Mark::EndpointDecision, 399);
    let turn = tracer.turns().next().unwrap();
    assert_eq!(turn.mark(Mark::SpeechEnd), Some(ms(399)));
    assert_eq!(turn.row(LatencyRow::Endpointing), Some(Duration::ZERO));
}

#[test]
fn a_repeated_speech_end_at_the_same_time_clears_nothing() {
    let (clock, mut tracer) = tracer(1);
    record_at(&clock, &mut tracer, 1, Mark::SpeechEnd, 100);
    record_at(&clock, &mut tracer, 1, Mark::SpeculationStart, 100);
    record_at(&clock, &mut tracer, 1, Mark::SpeechEnd, 100);
    let turn = tracer.turns().next().unwrap();
    assert_eq!(turn.mark(Mark::SpeechEnd), Some(ms(100)));
    assert_eq!(turn.mark(Mark::SpeculationStart), Some(ms(100)));
}

#[test]
fn a_speech_end_going_backwards_is_rejected_and_changes_nothing() {
    let (clock, mut tracer) = tracer(1);
    record_at(&clock, &mut tracer, 1, Mark::SpeechEnd, 100);
    record_at(&clock, &mut tracer, 1, Mark::SpeculationStart, 500);
    clock.set(ms(400));
    assert_eq!(
        tracer.record(TurnId(1), Mark::SpeechEnd),
        Err(TraceError::ClockWentBackwards {
            last: ms(500),
            now: ms(400),
        })
    );
    let turn = tracer.turns().next().unwrap();
    assert_eq!(turn.mark(Mark::SpeechEnd), Some(ms(100)));
    assert_eq!(turn.mark(Mark::SpeculationStart), Some(ms(500)));
}
