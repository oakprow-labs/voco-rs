#![cfg(feature = "sonora")]

use voco_aec::{Aec, AecError, SonoraAec};

struct Noise(u64);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32 - 0.5) * 2.0
    }
}

fn speech_like(len: usize, seed: u64, amplitude: f32) -> Vec<f32> {
    let mut noise = Noise(seed);
    let mut lowpassed = 0.0;
    (0..len)
        .map(|i| {
            lowpassed += 0.6 * (noise.next() - lowpassed);
            let syllable =
                0.55 + 0.45 * (i as f32 * 2.0 * std::f32::consts::PI * 4.0 / 16000.0).sin();
            amplitude * syllable * lowpassed * 1.6
        })
        .collect()
}

fn tone(len: usize, hz: f32, rate: f32, amplitude: f32) -> Vec<f32> {
    (0..len)
        .map(|i| amplitude * (2.0 * std::f32::consts::PI * hz * i as f32 / rate).sin())
        .collect()
}

fn echo_of(far: &[f32], delay: usize) -> Vec<f32> {
    (0..far.len())
        .map(|i| {
            let tap = |d: usize, g: f32| if i >= d { g * far[i - d] } else { 0.0 };
            tap(delay, 0.5) + tap(delay + 37, 0.2)
        })
        .collect()
}

fn run(aec: &mut SonoraAec, far: &[f32], near: &[f32]) -> Vec<f32> {
    let n = aec.frame_len();
    let mut out = vec![0.0; near.len()];
    for ((f, nr), o) in far
        .chunks_exact(n)
        .zip(near.chunks_exact(n))
        .zip(out.chunks_exact_mut(n))
    {
        assert_eq!(aec.push_far_end(f), Ok(()));
        assert_eq!(aec.process(nr, o), Ok(()));
    }
    out
}

fn energy(x: &[f32]) -> f64 {
    x.iter().map(|&v| f64::from(v) * f64::from(v)).sum()
}

fn db(ratio: f64) -> f64 {
    10.0 * ratio.log10()
}

const SECONDS: usize = 12;
const TAIL: usize = 3;
const MIN_ERLE_DB: f64 = 35.0;
const MAX_DISTORTION_DB: f64 = -40.0;
const MAX_GAIN_ERROR_DB: f64 = 1.0;

#[test]
fn the_default_rate_is_sixteen_kilohertz_with_ten_millisecond_frames() {
    let aec = SonoraAec::new(16_000).unwrap();
    assert_eq!(aec.sample_rate(), 16_000);
    assert_eq!(aec.frame_len(), 160);
}

#[test]
fn frames_are_ten_milliseconds_at_every_supported_rate() {
    for rate in [8_000, 16_000, 24_000, 32_000, 44_100, 48_000] {
        let aec = SonoraAec::new(rate).unwrap();
        assert_eq!(aec.sample_rate(), rate);
        assert_eq!(aec.frame_len(), rate as usize / 100, "rate {rate}");
    }
}

#[test]
fn rates_outside_the_supported_range_or_without_whole_ten_millisecond_frames_are_refused() {
    for rate in [0, 1, 7_900, 8_050, 16_001, 48_100, 96_000] {
        assert!(
            matches!(SonoraAec::new(rate), Err(AecError::InvalidConfig(_))),
            "rate {rate}"
        );
    }
}

#[test]
fn frames_of_the_wrong_length_are_refused() {
    let mut aec = SonoraAec::new(16_000).unwrap();
    for got in [0, 159, 161, 320] {
        assert_eq!(
            aec.push_far_end(&vec![0.0; got]),
            Err(AecError::InvalidFrameLength { expected: 160, got })
        );
        assert_eq!(
            aec.process(&vec![0.0; got], &mut [0.0; 160]),
            Err(AecError::InvalidFrameLength { expected: 160, got })
        );
        assert_eq!(
            aec.process(&[0.0; 160], &mut vec![0.0; got]),
            Err(AecError::InvalidFrameLength { expected: 160, got })
        );
    }
}

#[test]
fn a_delayed_attenuated_echo_is_reduced_by_the_stated_erle() {
    for (rate, delay_ms) in [(16_000_u32, 40_usize), (16_000, 120), (48_000, 40)] {
        let mut aec = SonoraAec::new(rate).unwrap();
        let len = rate as usize * SECONDS;
        let far = speech_like(len, 7, 0.4);
        let near = echo_of(&far, rate as usize * delay_ms / 1000);
        let out = run(&mut aec, &far, &near);
        let tail = len - rate as usize * TAIL;
        let erle = db(energy(&near[tail..]) / energy(&out[tail..]));
        assert!(
            erle >= MIN_ERLE_DB,
            "rate {rate}, delay {delay_ms} ms: ERLE {erle:.1} dB < {MIN_ERLE_DB} dB"
        );
    }
}

fn tone_fit(out: &[f32], hz: f32, rate: f32) -> (f64, f64) {
    let phase = |i: usize| 2.0 * std::f64::consts::PI * f64::from(hz) * i as f64 / f64::from(rate);
    let (mut sin_dot, mut cos_dot, mut sin_sq, mut cos_sq) = (0.0, 0.0, 0.0, 0.0);
    for (i, &o) in out.iter().enumerate() {
        let (s, c) = (phase(i).sin(), phase(i).cos());
        sin_dot += f64::from(o) * s;
        cos_dot += f64::from(o) * c;
        sin_sq += s * s;
        cos_sq += c * c;
    }
    let (a, b) = (sin_dot / sin_sq, cos_dot / cos_sq);
    let unexplained: f64 = out
        .iter()
        .enumerate()
        .map(|(i, &o)| (f64::from(o) - a * phase(i).sin() - b * phase(i).cos()).powi(2))
        .sum();
    ((a * a + b * b).sqrt(), db(unexplained / energy(out)))
}

#[test]
fn near_end_only_input_keeps_its_gain_and_adds_no_distortion() {
    for (rate, hz) in [(16_000_u32, 1000.0_f32), (16_000, 2000.0), (48_000, 1000.0)] {
        let amplitude = 0.3;
        let mut aec = SonoraAec::new(rate).unwrap();
        let len = rate as usize * SECONDS;
        let far = vec![0.0; len];
        let near = tone(len, hz, rate as f32, amplitude);
        let out = run(&mut aec, &far, &near);
        let tail = len - rate as usize * TAIL;
        let (out_amplitude, unexplained_db) = tone_fit(&out[tail..], hz, rate as f32);
        let gain_db = db((out_amplitude / f64::from(amplitude)).powi(2));
        assert!(
            unexplained_db <= MAX_DISTORTION_DB,
            "rate {rate}, {hz} Hz: {unexplained_db:.1} dB of the output is not the tone (limit {MAX_DISTORTION_DB} dB)"
        );
        assert!(
            gain_db.abs() <= MAX_GAIN_ERROR_DB,
            "rate {rate}, {hz} Hz: gain {gain_db:.2} dB"
        );
    }
}

#[test]
fn output_is_finite_and_bounded_for_full_scale_input() {
    let mut aec = SonoraAec::new(16_000).unwrap();
    let far = speech_like(16_000 * 2, 3, 1.0);
    let near = tone(16_000 * 2, 300.0, 16_000.0, 1.0);
    let out = run(&mut aec, &far, &near);
    assert!(out.iter().all(|v| v.is_finite() && v.abs() <= 1.5));
}

#[test]
fn reset_makes_the_canceller_behave_like_a_new_one() {
    let rate = 16_000;
    let len = rate as usize * 2;
    let far = speech_like(len, 5, 0.4);
    let near = echo_of(&far, 640);
    let mut used = SonoraAec::new(rate).unwrap();
    let _ = run(&mut used, &far, &near);
    let continued = run(&mut used, &far, &near);
    used.reset();
    let after_reset = run(&mut used, &far, &near);
    let fresh = run(&mut SonoraAec::new(rate).unwrap(), &far, &near);
    assert_eq!(after_reset, fresh);
    assert_ne!(
        continued, fresh,
        "the second pass should differ without a reset"
    );
}
