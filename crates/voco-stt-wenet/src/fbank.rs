use std::f32::consts::TAU;

const BINS: usize = 80;
const FRAME: usize = 400;
const SHIFT: usize = 160;
const FFT: usize = 512;
const LOW_HZ: f32 = 20.0;
const HIGH_HZ: f32 = 8_000.0;
const PRE_EMPHASIS: f32 = 0.97;
/// The features are defined on 16-bit sample values.
const FULL_SCALE: f32 = 32_768.0;

/// Turns 16 kHz audio into 80-bin log-mel frames, the features Kaldi calls `fbank`.
///
/// A frame covers 25 ms and the next one starts 10 ms later. Each has its mean removed, is
/// pre-emphasised by 0.97 and weighted with the Povey window; the bins are triangles evenly
/// spaced on the mel scale from 20 Hz to 8 kHz. There is no dither, and no padding at the start
/// (Kaldi's `snip_edges`). The values are always finite. Nothing here depends on the model that
/// reads the frames.
#[derive(Clone, Debug)]
pub struct Fbank {
    window: Vec<f32>,
    filters: Vec<Filter>,
    /// The points of the unit circle the transform uses, clockwise from 1.
    circle: Vec<(f32, f32)>,
    /// Audio from the start of the next frame on.
    pending: Vec<f32>,
}

#[derive(Clone, Debug)]
struct Filter {
    first: usize,
    weights: Vec<f32>,
}

impl Fbank {
    /// Values in a frame.
    pub const BINS: usize = BINS;
    /// Sampling rate of the audio, in hertz.
    pub const SAMPLE_RATE: u32 = 16_000;

    /// Creates a feature extractor at the start of a stream of audio.
    pub fn new() -> Self {
        let window = (0..FRAME)
            .map(|i| {
                let hann = 0.5 - 0.5 * (TAU * i as f32 / (FRAME - 1) as f32).cos();
                hann.powf(0.85)
            })
            .collect();
        let circle = (0..FFT / 2)
            .map(|k| {
                let (sin, cos) = (TAU * k as f32 / FFT as f32).sin_cos();
                (cos, -sin)
            })
            .collect();
        Self {
            window,
            filters: filters(),
            circle,
            pending: Vec::new(),
        }
    }

    /// Adds `samples`, nominally in `-1.0..=1.0`, and returns the frames they complete.
    ///
    /// How the audio is split over calls does not change the frames.
    pub fn push(&mut self, samples: &[f32]) -> Vec<[f32; Self::BINS]> {
        self.pending.extend_from_slice(samples);
        let frames: Vec<_> = self
            .pending
            .windows(FRAME)
            .step_by(SHIFT)
            .map(|frame| self.frame(frame))
            .collect();
        self.pending.drain(..frames.len() * SHIFT);
        frames
    }

    fn frame(&self, samples: &[f32]) -> [f32; BINS] {
        let mean = samples.iter().sum::<f32>() / FRAME as f32;
        let mut wave = [(0.0, 0.0); FFT];
        let mut previous = samples[0] - mean;
        for ((point, sample), weight) in wave.iter_mut().zip(samples).zip(&self.window) {
            let sample = sample - mean;
            point.0 = (sample - PRE_EMPHASIS * previous) * weight * FULL_SCALE;
            previous = sample;
        }
        self.transform(&mut wave);
        let mut bins = [0.0; BINS];
        for (bin, filter) in bins.iter_mut().zip(&self.filters) {
            let energy: f32 = wave[filter.first..]
                .iter()
                .zip(&filter.weights)
                .map(|((re, im), weight)| weight * (re * re + im * im))
                .sum();
            *bin = energy.max(f32::EPSILON).ln().min(f32::MAX.ln());
        }
        bins
    }

    /// The radix-2 Fourier transform, in place.
    fn transform(&self, wave: &mut [(f32, f32); FFT]) {
        for i in 0..FFT {
            let j = i.reverse_bits() >> (usize::BITS - FFT.ilog2());
            if i < j {
                wave.swap(i, j);
            }
        }
        let mut half = 1;
        while half < FFT {
            for block in wave.chunks_exact_mut(2 * half) {
                let (low, high) = block.split_at_mut(half);
                let turns = self.circle.iter().step_by(FFT / 2 / half);
                for ((a, b), (cos, sin)) in low.iter_mut().zip(high).zip(turns) {
                    let turned = (b.0 * cos - b.1 * sin, b.0 * sin + b.1 * cos);
                    *b = (a.0 - turned.0, a.1 - turned.1);
                    *a = (a.0 + turned.0, a.1 + turned.1);
                }
            }
            half *= 2;
        }
    }
}

impl Default for Fbank {
    fn default() -> Self {
        Self::new()
    }
}

fn mel(hz: f32) -> f32 {
    1127.0 * (1.0 + hz / 700.0).ln()
}

fn filters() -> Vec<Filter> {
    let low = mel(LOW_HZ);
    let step = (mel(HIGH_HZ) - low) / (BINS + 1) as f32;
    let weight = |center: f32, k: usize| {
        let hz = k as f32 * Fbank::SAMPLE_RATE as f32 / FFT as f32;
        1.0 - (mel(hz) - center).abs() / step
    };
    (0..BINS)
        .map(|bin| {
            let center = low + step * (bin + 1) as f32;
            let first = (0..FFT / 2).find(|&k| weight(center, k) > 0.0).unwrap_or(0);
            let weights = (first..FFT / 2)
                .map(|k| weight(center, k))
                .take_while(|&w| w > 0.0)
                .collect();
            Filter { first, weights }
        })
        .collect()
}
