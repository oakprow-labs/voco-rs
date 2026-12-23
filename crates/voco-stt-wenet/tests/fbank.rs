use std::f64::consts::TAU;

use voco_stt_wenet::Fbank;

const FRAME: usize = 400;

fn tone(hz: f64, samples: usize) -> Vec<f32> {
    (0..samples)
        .map(|i| (0.5 * (TAU * hz * i as f64 / 16_000.0).sin()) as f32)
        .collect()
}

/// Repeatable noise in -0.5..0.5 with an offset, so the mean removal matters.
fn noise(samples: usize) -> Vec<f32> {
    let mut state = 0x9e37_79b9_u32;
    (0..samples)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 8) as f32 / (1 << 24) as f32 - 0.4
        })
        .collect()
}

fn mel(hz: f64) -> f64 {
    1127.0 * (1.0 + hz / 700.0).ln()
}

/// The definition of the features in double precision, with a plain Fourier sum.
fn by_definition(samples: &[f32]) -> Vec<f64> {
    let mut x: Vec<f64> = samples.iter().map(|&s| f64::from(s) * 32768.0).collect();
    let mean = x.iter().sum::<f64>() / FRAME as f64;
    x.iter_mut().for_each(|v| *v -= mean);
    let previous: Vec<f64> = std::iter::once(x[0]).chain(x.iter().copied()).collect();
    for (i, v) in x.iter_mut().enumerate() {
        let hann = 0.5 - 0.5 * (TAU * i as f64 / (FRAME - 1) as f64).cos();
        *v = (*v - 0.97 * previous[i]) * hann.powf(0.85);
    }
    let power: Vec<f64> = (0..256)
        .map(|k| {
            let (re, im) = x.iter().enumerate().fold((0.0, 0.0), |(re, im), (n, v)| {
                let (sin, cos) = (TAU * (k * n) as f64 / 512.0).sin_cos();
                (re + v * cos, im - v * sin)
            });
            re * re + im * im
        })
        .collect();
    let (low, high) = (mel(20.0), mel(8000.0));
    let step = (high - low) / 81.0;
    (0..80)
        .map(|bin| {
            let center = low + step * f64::from(bin + 1);
            let energy: f64 = power
                .iter()
                .enumerate()
                .map(|(k, p)| {
                    let distance = (mel(k as f64 * 31.25) - center).abs() / step;
                    p * (1.0 - distance).max(0.0)
                })
                .sum();
            energy.max(f64::from(f32::EPSILON)).ln()
        })
        .collect()
}

#[test]
fn a_frame_matches_the_definition() {
    let samples = noise(FRAME);
    let frames = Fbank::new().push(&samples);
    let expected = by_definition(&samples);
    assert_eq!(frames.len(), 1);
    for (bin, (got, want)) in frames[0].iter().zip(&expected).enumerate() {
        assert!(
            (f64::from(*got) - want).abs() < 1e-3,
            "bin {bin}: {got} against {want}"
        );
    }
}

#[test]
fn a_tone_peaks_in_the_bin_that_holds_it() {
    for (hz, bin) in [(440.0, 14), (1000.0, 27), (4000.0, 60)] {
        for frame in Fbank::new().push(&tone(hz, 1600)) {
            let loudest = (0..Fbank::BINS).max_by(|&a, &b| frame[a].total_cmp(&frame[b]));
            assert_eq!(loudest, Some(bin), "{hz} Hz");
        }
    }
}

#[test]
fn a_frame_takes_400_samples_and_the_next_160_more() {
    for (samples, frames) in [(0, 0), (399, 0), (400, 1), (401, 1), (559, 1), (560, 2)] {
        let got = Fbank::new().push(&noise(samples)).len();
        assert_eq!(got, frames, "{samples} samples");
    }
}

#[test]
fn the_split_of_the_audio_does_not_matter() {
    let samples = noise(4_000);
    let whole = Fbank::new().push(&samples);
    assert_eq!(whole.len(), 23);
    for size in [1, 159, 160, 161, 399, 400, 401, 1_600] {
        let mut fbank = Fbank::new();
        let split: Vec<_> = samples.chunks(size).flat_map(|s| fbank.push(s)).collect();
        assert!(split == whole, "pieces of {size}");
    }
}

#[test]
fn silence_gives_the_floor() {
    let frames = Fbank::new().push(&[0.0; FRAME]);
    assert_eq!(frames, [[f32::EPSILON.ln(); Fbank::BINS]]);
}

#[test]
fn frames_are_finite_whatever_the_samples() {
    for loud in [f32::MAX, 1e30, 1e15, 1e12, f32::INFINITY, f32::NAN] {
        let samples: Vec<f32> = noise(FRAME).iter().map(|s| s * loud).collect();
        let frames = Fbank::new().push(&samples);
        assert!(frames[0].iter().all(|bin| bin.is_finite()), "{loud}");
    }
}
