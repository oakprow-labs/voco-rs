mod common;

use common::*;
use voco_testdata::{SegmentLabel, SynthSpec, synthesize};

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

fn at(ms_: u64) -> usize {
    (RATE as u64 * ms_ / 1000) as usize
}

#[test]
fn length_is_total_duration_times_rate() {
    let synth = synthesize(&fixture_spec()).expect("synth");
    assert_eq!(synth.audio.sample_rate, RATE);
    assert_eq!(synth.audio.samples.len(), 48_000);
}

#[test]
fn segments_are_the_requested_speech_ranges() {
    let synth = synthesize(&fixture_spec()).expect("synth");
    let got: Vec<_> = synth
        .segments
        .iter()
        .map(|s| (s.label, s.start, s.end))
        .collect();
    assert_eq!(
        got,
        vec![
            (SegmentLabel::Speech, ms(500), ms(1200)),
            (SegmentLabel::Speech, ms(1800), ms(2600)),
        ]
    );
}

#[test]
fn speech_regions_are_much_louder_than_background() {
    let synth = synthesize(&fixture_spec()).expect("synth");
    let s = &synth.audio.samples;
    let speech = rms(&s[at(600)..at(1100)]);
    let gap = rms(&s[at(1300)..at(1700)]);
    assert!(speech > 0.05, "speech rms {speech}");
    assert!(gap < speech / 10.0, "gap {gap} speech {speech}");
    assert!(gap > 0.0, "background is faint noise, not digital silence");
}

#[test]
fn same_spec_gives_identical_samples_and_a_different_seed_does_not() {
    let a = synthesize(&fixture_spec()).expect("a");
    let b = synthesize(&fixture_spec()).expect("b");
    let c = synthesize(&fixture_spec().with_seed(8)).expect("c");
    assert_eq!(a, b);
    assert_ne!(a.audio.samples, c.audio.samples);
}

#[test]
fn samples_stay_within_unit_range() {
    let synth = synthesize(&fixture_spec()).expect("synth");
    assert!(synth.audio.samples.iter().all(|s| s.abs() <= 1.0));
}

#[test]
fn rejects_zero_rate_and_ranges_outside_the_clip_or_reversed() {
    let base = || SynthSpec::new(RATE, ms(1000));
    assert!(synthesize(&SynthSpec::new(0, ms(1000))).is_err());
    assert!(synthesize(&base().with_speech(ms(500), ms(500))).is_err());
    assert!(synthesize(&base().with_speech(ms(600), ms(500))).is_err());
    assert!(synthesize(&base().with_speech(ms(500), ms(1001))).is_err());
    assert!(synthesize(&base().with_speech(ms(500), ms(1000))).is_ok());
}

#[test]
fn a_clip_with_no_speech_has_no_segments() {
    let synth = synthesize(&SynthSpec::new(RATE, ms(500))).expect("synth");
    assert!(synth.segments.is_empty());
    assert_eq!(synth.audio.samples.len(), 8_000);
}

#[test]
fn noise_amplitude_sets_a_loud_hiss_with_no_speech() {
    let synth = synthesize(&hiss_spec()).expect("synth");
    let level = rms(&synth.audio.samples);
    assert!(synth.segments.is_empty());
    assert!(level > 0.05 && level < 0.07, "hiss rms {level}");
    assert!(synth.audio.samples.iter().all(|s| s.abs() <= 0.1));
}

#[test]
fn default_noise_amplitude_is_the_faint_floor() {
    assert_eq!(SynthSpec::new(RATE, ms(10)).noise_amplitude, 0.002);
}

#[test]
fn noise_amplitude_must_lie_in_the_closed_unit_range() {
    let with = |a: f32| synthesize(&SynthSpec::new(RATE, ms(100)).with_noise_amplitude(a));
    assert!(with(0.0).is_ok());
    assert!(with(1.0).is_ok());
    assert!(with(-f32::EPSILON).is_err());
    assert!(with(1.0 + f32::EPSILON).is_err());
    assert!(with(f32::NAN).is_err());
}

#[test]
fn zero_noise_amplitude_gives_digital_silence_outside_speech() {
    let synth =
        synthesize(&SynthSpec::new(RATE, ms(100)).with_noise_amplitude(0.0)).expect("synth");
    assert!(synth.audio.samples.iter().all(|s| *s == 0.0));
}
