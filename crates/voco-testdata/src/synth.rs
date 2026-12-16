use std::time::Duration;

use crate::{Audio, Error, Segment, SegmentLabel};

const DEFAULT_NOISE_AMPLITUDE: f32 = 0.002;
const BURST_AMPLITUDE: f32 = 0.25;
const FUNDAMENTAL_HZ: f32 = 150.0;
const HARMONIC_WEIGHTS: [f32; 3] = [1.0, 0.5, 0.33];
const FADE_SECONDS: f32 = 0.01;

/// Describes a synthetic clip: white noise with tone bursts standing in for speech.
///
/// Build one with [`SynthSpec::new`] and the `with_*` setters. The struct is
/// `#[non_exhaustive]`.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct SynthSpec {
    /// Samples per second, in hertz. Must not be zero.
    pub sample_rate: u32,
    /// Length of the clip. The clip holds `total * sample_rate` samples, rounded.
    pub total: Duration,
    /// Where the bursts go, as `(start, end)` offsets from the start of the clip.
    /// Each range must satisfy `start < end <= total`; ranges may overlap, in
    /// which case their bursts add.
    pub speech: Vec<(Duration, Duration)>,
    /// Seed of the noise generator. The same spec and seed give the same samples.
    pub seed: u64,
    /// Peak of the uniform white noise under the whole clip, as a linear
    /// fraction of full scale (1.0), not decibels. Must lie in `0.0..=1.0`;
    /// defaults to 0.002.
    pub noise_amplitude: f32,
}

impl SynthSpec {
    /// A spec of `total` length with no speech, seed 0 and the default noise
    /// amplitude of 0.002.
    pub fn new(sample_rate: u32, total: Duration) -> Self {
        Self {
            sample_rate,
            total,
            speech: Vec::new(),
            seed: 0,
            noise_amplitude: DEFAULT_NOISE_AMPLITUDE,
        }
    }

    /// Adds a burst from `start` to `end`, as offsets from the start of the clip.
    pub fn with_speech(mut self, start: Duration, end: Duration) -> Self {
        self.speech.push((start, end));
        self
    }

    /// Sets [`SynthSpec::seed`].
    pub fn with_seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }

    /// Sets [`SynthSpec::noise_amplitude`]: linear, a fraction of full scale.
    pub fn with_noise_amplitude(mut self, amplitude: f32) -> Self {
        self.noise_amplitude = amplitude;
        self
    }
}

/// A synthesized clip and its ground truth.
#[derive(Debug, Clone, PartialEq)]
pub struct Synth {
    /// The samples, clamped to `-1.0..=1.0`.
    pub audio: Audio,
    /// One [`SegmentLabel::Speech`] segment per range in the spec, in the same
    /// order, with the range's own start and end.
    pub segments: Vec<Segment>,
}

/// Generates the clip `spec` describes.
///
/// The noise is uniform white noise of peak `noise_amplitude` from a seeded
/// xorshift generator. Each speech range adds a burst of the harmonics of
/// 150 Hz (weights 1, 0.5 and 0.33, peak about 0.25 of full scale before the
/// noise) with 10 ms fades at both ends. The output is identical on every
/// platform for a given spec.
///
/// # Errors
///
/// Returns [`Error::InvalidSynth`] for a zero sample rate, a noise amplitude
/// outside `0.0..=1.0` (including NaN), or a speech range that does not satisfy
/// `start < end <= total`.
pub fn synthesize(spec: &SynthSpec) -> Result<Synth, Error> {
    if spec.sample_rate == 0 {
        return Err(invalid("sample rate is zero"));
    }
    if !(0.0..=1.0).contains(&spec.noise_amplitude) {
        return Err(invalid("noise amplitude must lie in 0.0..=1.0"));
    }
    for &(start, end) in &spec.speech {
        if start >= end || end > spec.total {
            return Err(invalid("speech range must satisfy start < end <= total"));
        }
    }
    let rate = f64::from(spec.sample_rate);
    let index = |at: Duration| (at.as_secs_f64() * rate).round() as usize;
    let mut rng = XorShift::new(spec.seed);
    let mut samples: Vec<f32> = (0..index(spec.total))
        .map(|_| spec.noise_amplitude * rng.next_signed())
        .collect();
    for &(start, end) in &spec.speech {
        let (first, last) = (index(start), index(end).min(samples.len()));
        for (n, sample) in samples[first..last].iter_mut().enumerate() {
            *sample += burst(n, last - first, spec.sample_rate);
        }
    }
    for sample in &mut samples {
        *sample = sample.clamp(-1.0, 1.0);
    }
    Ok(Synth {
        audio: Audio {
            sample_rate: spec.sample_rate,
            samples,
        },
        segments: spec
            .speech
            .iter()
            .map(|&(start, end)| Segment {
                label: SegmentLabel::Speech,
                start,
                end,
            })
            .collect(),
    })
}

fn burst(n: usize, len: usize, sample_rate: u32) -> f32 {
    let rate = sample_rate as f32;
    let t = n as f32 / rate;
    let fade_len = (FADE_SECONDS * rate).max(1.0);
    let envelope = ((n as f32 + 1.0) / fade_len)
        .min((len - n) as f32 / fade_len)
        .min(1.0);
    let tone: f32 = HARMONIC_WEIGHTS
        .iter()
        .zip(1u8..)
        .map(|(weight, k)| {
            weight * (std::f32::consts::TAU * FUNDAMENTAL_HZ * f32::from(k) * t).sin()
        })
        .sum();
    BURST_AMPLITUDE * envelope * tone
}

struct XorShift(u64);

impl XorShift {
    fn new(seed: u64) -> Self {
        Self(seed ^ 0x9e37_79b9_7f4a_7c15)
    }

    fn next_signed(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    }
}

fn invalid(reason: &str) -> Error {
    Error::InvalidSynth(reason.into())
}
