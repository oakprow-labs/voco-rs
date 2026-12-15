use std::time::Duration;

use voco_vad::{
    HoldConfig, TextCue, TurnEndDecision, TurnEndDetector, TurnEndError, TurnEndModel,
    predict_completion, text_cue,
};

const NANO: Duration = Duration::from_nanos(1);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn detector() -> Result<TurnEndDetector, TurnEndError> {
    TurnEndDetector::new(HoldConfig::default())
}

fn custom() -> Result<TurnEndDetector, TurnEndError> {
    let config = HoldConfig::default()
        .with_complete_threshold(0.7)
        .with_incomplete_threshold(0.3);
    TurnEndDetector::new(config)
}

fn assert_ends_exactly_at(detector: &TurnEndDetector, tail: &str, p: Option<f32>, hold: Duration) {
    assert_eq!(detector.hold(tail, p), hold, "hold for {tail:?} {p:?}");
    assert_eq!(
        detector.decide(tail, p, hold - NANO),
        TurnEndDecision::Wait { remaining: NANO },
        "just under {hold:?} for {tail:?} {p:?}"
    );
    assert_eq!(
        detector.decide(tail, p, hold),
        TurnEndDecision::EndOfTurn,
        "exactly at {hold:?} for {tail:?} {p:?}"
    );
    assert_eq!(
        detector.decide(tail, p, hold + NANO),
        TurnEndDecision::EndOfTurn,
        "just over {hold:?} for {tail:?} {p:?}"
    );
}

#[test]
fn config_defaults_are_the_reference_values() {
    let config = HoldConfig::default();
    assert_eq!(config.base_hold(), ms(600));
    assert_eq!(config.shortened_hold(), ms(200));
    assert_eq!(config.extended_hold(), ms(3_000));
    assert_eq!(config.safety_timeout(), ms(5_000));
    assert_eq!(config.complete_threshold(), 0.5);
    assert_eq!(config.incomplete_threshold(), 0.5);
}

#[test]
fn config_setters() {
    let config = HoldConfig::default()
        .with_base_hold(ms(700))
        .with_shortened_hold(ms(100))
        .with_extended_hold(ms(2_000))
        .with_safety_timeout(ms(4_000))
        .with_complete_threshold(0.8)
        .with_incomplete_threshold(0.2);
    assert_eq!(config.base_hold(), ms(700));
    assert_eq!(config.shortened_hold(), ms(100));
    assert_eq!(config.extended_hold(), ms(2_000));
    assert_eq!(config.safety_timeout(), ms(4_000));
    assert_eq!(config.complete_threshold(), 0.8);
    assert_eq!(config.incomplete_threshold(), 0.2);
    assert_eq!(
        TurnEndDetector::new(config.clone()).unwrap().config(),
        &config
    );
}

#[test]
fn rejects_thresholds_outside_unit_range() {
    for t in [-0.01, 1.01, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let complete = HoldConfig::default().with_complete_threshold(t);
        assert!(
            matches!(
                TurnEndDetector::new(complete),
                Err(TurnEndError::InvalidConfig(_))
            ),
            "complete threshold {t}"
        );
        let incomplete = HoldConfig::default().with_incomplete_threshold(t);
        assert!(
            matches!(
                TurnEndDetector::new(incomplete),
                Err(TurnEndError::InvalidConfig(_))
            ),
            "incomplete threshold {t}"
        );
    }
    for t in [0.0, 1.0] {
        let config = HoldConfig::default()
            .with_complete_threshold(t)
            .with_incomplete_threshold(t);
        assert!(TurnEndDetector::new(config).is_ok(), "threshold {t}");
    }
}

#[test]
fn incomplete_threshold_may_equal_but_not_exceed_complete_threshold() {
    let equal = HoldConfig::default()
        .with_complete_threshold(0.6)
        .with_incomplete_threshold(0.6);
    assert!(TurnEndDetector::new(equal).is_ok());
    let over = HoldConfig::default()
        .with_complete_threshold(0.6)
        .with_incomplete_threshold(0.600_001);
    assert!(matches!(
        TurnEndDetector::new(over),
        Err(TurnEndError::InvalidConfig(_))
    ));
}

#[test]
fn holds_must_be_ordered_shortened_base_extended() {
    let base = ms(600);
    let at = HoldConfig::default().with_shortened_hold(base);
    assert!(TurnEndDetector::new(at).is_ok());
    let over = HoldConfig::default().with_shortened_hold(base + NANO);
    assert!(matches!(
        TurnEndDetector::new(over),
        Err(TurnEndError::InvalidConfig(_))
    ));

    let at = HoldConfig::default().with_extended_hold(base);
    assert!(TurnEndDetector::new(at).is_ok());
    let under = HoldConfig::default().with_extended_hold(base - NANO);
    assert!(matches!(
        TurnEndDetector::new(under),
        Err(TurnEndError::InvalidConfig(_))
    ));
}

#[test]
fn safety_timeout_must_not_be_shorter_than_the_shortened_hold() {
    let at = HoldConfig::default().with_safety_timeout(ms(200));
    assert!(TurnEndDetector::new(at).is_ok());
    let under = HoldConfig::default().with_safety_timeout(ms(200) - NANO);
    assert!(matches!(
        TurnEndDetector::new(under),
        Err(TurnEndError::InvalidConfig(_))
    ));
}

#[test]
fn neutral_text_without_probability_uses_the_base_hold() {
    assert_ends_exactly_at(&detector().unwrap(), "what time is it", None, ms(600));
}

#[test]
fn terminal_punctuation_uses_the_shortened_hold() {
    for tail in [
        "What time is it?",
        "Stop.",
        "Wow!",
        "今日は晴れです。",
        "你好吗？",
        "好！",
        "ok｡",
    ] {
        assert_eq!(text_cue(tail), TextCue::Complete, "{tail:?}");
        assert_ends_exactly_at(&detector().unwrap(), tail, None, ms(200));
    }
}

#[test]
fn trailing_whitespace_after_punctuation_is_ignored() {
    for tail in ["Done.  ", "Done.\n", "Done.\t ", "終わり。\u{3000}"] {
        assert_eq!(text_cue(tail), TextCue::Complete, "{tail:?}");
    }
    assert_eq!(text_cue("and   "), TextCue::Incomplete);
    assert_eq!(text_cue("one, "), TextCue::Incomplete);
}

#[test]
fn closing_quotes_and_brackets_after_punctuation_are_skipped() {
    for tail in ["He said \"yes.\"", "(really?)", "“Fine.”", "「はい。」"] {
        assert_eq!(text_cue(tail), TextCue::Complete, "{tail:?}");
    }
}

#[test]
fn comma_conjunction_or_ellipsis_uses_the_extended_hold() {
    for tail in [
        "I want a pizza,",
        "東京、",
        "我想要，",
        "I want a pizza and",
        "tea OR",
        "but",
        "because",
        "Well...",
        "Well…",
        "so; ",
        "the list:",
    ] {
        assert_eq!(text_cue(tail), TextCue::Incomplete, "{tail:?}");
        assert_ends_exactly_at(&detector().unwrap(), tail, None, ms(3_000));
    }
}

#[test]
fn conjunction_must_be_a_whole_word() {
    for tail in ["Android", "band", "ifs", "orbit", "butter"] {
        assert_eq!(text_cue(tail), TextCue::Neutral, "{tail:?}");
    }
}

#[test]
fn empty_and_whitespace_only_transcripts_are_neutral() {
    for tail in ["", " ", "\n\t", "\u{3000}"] {
        assert_eq!(text_cue(tail), TextCue::Neutral, "{tail:?}");
        assert_ends_exactly_at(&detector().unwrap(), tail, None, ms(600));
    }
}

#[test]
fn complete_threshold_is_strictly_greater() {
    let d = custom().unwrap();
    assert_ends_exactly_at(&d, "what time is it", Some(0.700_001), ms(200));
    assert_ends_exactly_at(&d, "what time is it", Some(0.7), ms(600));
    assert_ends_exactly_at(&d, "what time is it", Some(0.699_999), ms(600));
}

#[test]
fn incomplete_threshold_is_less_or_equal() {
    let d = custom().unwrap();
    assert_ends_exactly_at(&d, "what time is it", Some(0.299_999), ms(3_000));
    assert_ends_exactly_at(&d, "what time is it", Some(0.3), ms(3_000));
    assert_ends_exactly_at(&d, "what time is it", Some(0.300_001), ms(600));
}

#[test]
fn default_thresholds_split_at_one_half() {
    let d = detector().unwrap();
    assert_ends_exactly_at(&d, "what time is it", Some(0.500_001), ms(200));
    assert_ends_exactly_at(&d, "what time is it", Some(0.5), ms(3_000));
    assert_ends_exactly_at(&d, "what time is it", Some(0.499_999), ms(3_000));
    assert_ends_exactly_at(&d, "what time is it", Some(1.0), ms(200));
    assert_ends_exactly_at(&d, "what time is it", Some(0.0), ms(3_000));
}

#[test]
fn a_decisive_probability_overrides_the_text_cue() {
    let d = custom().unwrap();
    assert_eq!(d.hold("I want a pizza and", Some(0.9)), ms(200));
    assert_eq!(d.hold("What time is it?", Some(0.1)), ms(3_000));
}

#[test]
fn between_the_thresholds_the_text_cue_decides() {
    let d = custom().unwrap();
    assert_eq!(d.hold("What time is it?", Some(0.5)), ms(200));
    assert_eq!(d.hold("I want a pizza and", Some(0.5)), ms(3_000));
    assert_eq!(d.hold("what time is it", Some(0.5)), ms(600));
}

#[test]
fn an_invalid_probability_is_treated_as_absent() {
    let d = detector().unwrap();
    for p in [f32::NAN, -0.01, 1.01, f32::INFINITY] {
        assert_eq!(d.hold("Stop.", Some(p)), ms(200), "{p}");
        assert_eq!(d.hold("and", Some(p)), ms(3_000), "{p}");
        assert_eq!(d.hold("what", Some(p)), ms(600), "{p}");
    }
}

#[test]
fn safety_timeout_caps_every_hold() {
    let config = HoldConfig::default()
        .with_extended_hold(ms(8_000))
        .with_safety_timeout(ms(4_000));
    let d = TurnEndDetector::new(config).unwrap();
    assert_ends_exactly_at(&d, "and", None, ms(4_000));
    assert_ends_exactly_at(&d, "what", Some(0.1), ms(4_000));

    let config = HoldConfig::default().with_safety_timeout(ms(400));
    let d = TurnEndDetector::new(config).unwrap();
    assert_ends_exactly_at(&d, "what time is it", None, ms(400));
    assert_ends_exactly_at(&d, "Stop.", None, ms(200));
}

#[test]
fn safety_timeout_equal_to_the_extended_hold() {
    let config = HoldConfig::default()
        .with_extended_hold(ms(5_000))
        .with_safety_timeout(ms(5_000));
    let d = TurnEndDetector::new(config).unwrap();
    assert_ends_exactly_at(&d, "and", None, ms(5_000));
}

#[test]
fn remaining_is_none_at_the_end_of_turn_and_the_rest_of_the_hold_while_waiting() {
    let d = detector().unwrap();
    assert_eq!(d.decide("what", None, ms(599)).remaining(), Some(ms(1)));
    assert_eq!(d.decide("what", None, ms(600)).remaining(), None);
    assert_eq!(d.decide("what", None, ms(601)).remaining(), None);
}

#[test]
fn wait_reports_the_remaining_hold() {
    let d = detector().unwrap();
    assert_eq!(
        d.decide("what", None, Duration::ZERO),
        TurnEndDecision::Wait { remaining: ms(600) }
    );
    assert_eq!(
        d.decide("what", None, ms(250)),
        TurnEndDecision::Wait { remaining: ms(350) }
    );
    assert_eq!(
        d.decide("what", None, Duration::MAX),
        TurnEndDecision::EndOfTurn
    );
}

struct FixedModel {
    reply: Result<f32, TurnEndError>,
    window_len: usize,
    seen: Vec<usize>,
}

impl FixedModel {
    fn new(reply: Result<f32, TurnEndError>) -> Self {
        Self {
            reply,
            window_len: 16_000 * 8,
            seen: Vec::new(),
        }
    }
}

impl TurnEndModel for FixedModel {
    fn sample_rate(&self) -> u32 {
        16_000
    }

    fn window_len(&self) -> usize {
        self.window_len
    }

    fn predict(&mut self, audio: &[f32]) -> Result<f32, TurnEndError> {
        self.seen.push(audio.len());
        self.reply.clone()
    }
}

#[test]
fn turn_end_model_is_object_safe() {
    let mut model: Box<dyn TurnEndModel> = Box::new(FixedModel::new(Ok(0.9)));
    assert_eq!(model.sample_rate(), 16_000);
    assert_eq!(model.window_len(), 128_000);
    assert_eq!(predict_completion(model.as_mut(), &[0.0; 160]), Some(0.9));
}

#[test]
fn the_model_sees_at_most_its_window_and_the_latest_audio() {
    let mut model = FixedModel::new(Ok(0.2));
    model.window_len = 4;
    let audio = [0.0, 0.1, 0.2, 0.3, 0.4, 0.5];
    assert_eq!(predict_completion(&mut model, &audio), Some(0.2));
    assert_eq!(predict_completion(&mut model, &audio[..4]), Some(0.2));
    assert_eq!(predict_completion(&mut model, &audio[..3]), Some(0.2));
    assert_eq!(model.seen, vec![4, 4, 3]);

    struct Tail(Vec<f32>);
    impl TurnEndModel for Tail {
        fn sample_rate(&self) -> u32 {
            16_000
        }
        fn window_len(&self) -> usize {
            2
        }
        fn predict(&mut self, audio: &[f32]) -> Result<f32, TurnEndError> {
            self.0 = audio.to_vec();
            Ok(0.5)
        }
    }
    let mut tail = Tail(Vec::new());
    predict_completion(&mut tail, &audio);
    assert_eq!(tail.0, vec![0.4, 0.5]);
}

#[test]
fn a_model_error_falls_back_to_the_text_heuristic() {
    let d = detector().unwrap();
    let mut model = FixedModel::new(Err(TurnEndError::Backend("session failed".into())));
    let p = predict_completion(&mut model, &[0.0; 1_600]);
    assert_eq!(p, None);
    assert_ends_exactly_at(&d, "Stop.", p, ms(200));
    assert_ends_exactly_at(&d, "and", p, ms(3_000));
    assert_ends_exactly_at(&d, "what", p, ms(600));
}

#[test]
fn an_invalid_model_output_is_dropped() {
    for reply in [f32::NAN, -0.5, 1.5] {
        let mut model = FixedModel::new(Ok(reply));
        assert_eq!(predict_completion(&mut model, &[0.0; 16]), None, "{reply}");
    }
}

#[test]
fn turn_end_error_display() {
    assert_eq!(
        TurnEndError::InvalidConfig("x".into()).to_string(),
        "invalid configuration: x"
    );
    assert_eq!(
        TurnEndError::Backend("y".into()).to_string(),
        "backend error: y"
    );
    assert_eq!(
        TurnEndError::InvalidWindow { max: 4, got: 5 }.to_string(),
        "audio window has 5 samples, at most 4 allowed"
    );
}

struct SplitMix(u64);

impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

const TAILS: [&str; 14] = [
    "",
    " ",
    "Stop.",
    "and",
    "what",
    "Well...",
    "これ。",
    "吗？",
    "one,",
    "but ",
    "\"ok!\"",
    "Android",
    "…",
    "?",
];

#[test]
fn never_ends_before_the_shortest_hold_nor_waits_past_the_safety_timeout() {
    let mut rng = SplitMix(0x5EED);
    for case in 0..20_000 {
        let mut holds = [0u64; 4].map(|_| rng.below(6_000));
        holds.sort_unstable();
        let [shortened, base, extended, other] = holds.map(ms);
        let safety = if rng.below(2) == 0 { other } else { extended };
        let safety = safety.max(shortened);
        let (a, b) = (rng.unit(), rng.unit());
        let config = HoldConfig::default()
            .with_shortened_hold(shortened)
            .with_base_hold(base)
            .with_extended_hold(extended)
            .with_safety_timeout(safety)
            .with_incomplete_threshold(a.min(b))
            .with_complete_threshold(a.max(b));
        let d = TurnEndDetector::new(config).unwrap();
        let tail = TAILS[rng.below(TAILS.len() as u64) as usize];
        let p = match rng.below(5) {
            0 => None,
            1 => Some(f32::NAN),
            2 => Some(rng.unit() * 3.0 - 1.0),
            _ => Some(rng.unit()),
        };
        let silence = Duration::from_micros(rng.below(7_000_000));
        let decision = d.decide(tail, p, silence);
        let ctx = format!("case {case}: {tail:?} {p:?} {silence:?} {:?}", d.config());
        if silence < shortened {
            assert!(matches!(decision, TurnEndDecision::Wait { .. }), "{ctx}");
        }
        if silence >= safety {
            assert_eq!(decision, TurnEndDecision::EndOfTurn, "{ctx}");
        }
        let hold = d.hold(tail, p);
        assert!(hold >= shortened && hold <= safety, "{ctx}");
        match decision {
            TurnEndDecision::Wait { remaining } => {
                assert!(remaining > Duration::ZERO, "{ctx}");
                assert_eq!(silence + remaining, hold, "{ctx}");
            }
            TurnEndDecision::EndOfTurn => assert!(silence >= hold, "{ctx}"),
            _ => panic!("unexpected decision {decision:?}"),
        }
    }
}
