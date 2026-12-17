use std::f64::consts::PI;

use crate::AudioError;

const ZERO_CROSSINGS: f64 = 8.0;
const MAX_PHASES: u64 = 1024;
const MAX_TABLE: u64 = 65_536;

#[derive(Debug)]
enum Mode {
    Passthrough,
    Filter(Box<Filter>),
}

#[derive(Debug)]
struct Filter {
    from: u64,
    to: u64,
    taps: usize,
    left: usize,
    kernels: Vec<f32>,
    scratch: Vec<f32>,
    pending: Vec<f32>,
    base: u64,
    next_out: u64,
    total_in: u64,
}

/// Streaming mono resampler from one sample rate to another, with exactly predictable output length.
///
/// Equal rates pass samples through unchanged and with no delay. Otherwise it is a polyphase windowed-sinc filter whose output lags the input by the filter delay; [`finish`](Resampler::finish) returns the tail, so that the total output over a stream is `round(total_in * to / from)` samples (half rounds up) however the input was split into chunks.
#[derive(Debug)]
pub struct Resampler {
    mode: Mode,
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    }
}

fn blackman(t: f64) -> f64 {
    0.42 + 0.5 * (PI * t).cos() + 0.08 * (2.0 * PI * t).cos()
}

fn scale(from: u64, to: u64) -> f64 {
    (to as f64 / from as f64).min(1.0)
}

fn half_taps(from: u64, to: u64) -> u64 {
    (ZERO_CROSSINGS / scale(from, to)).ceil() as u64
}

fn fill_kernel(kernel: &mut [f32], phase: u64, to: u64, scale: f64, half: usize) {
    let left = half - 1;
    let frac = phase as f64 / to as f64;
    for (k, weight) in kernel.iter_mut().enumerate() {
        let d = k as f64 - left as f64 - frac;
        *weight = (scale * sinc(scale * d) * blackman(d / half as f64)) as f32;
    }
    let sum: f32 = kernel.iter().sum();
    if sum != 0.0 {
        kernel.iter_mut().for_each(|w| *w /= sum);
    }
}

impl Filter {
    fn new(from: u64, to: u64) -> Self {
        let scale = scale(from, to);
        let half = half_taps(from, to) as usize;
        let taps = 2 * half;
        let left = half - 1;
        let mut kernels = Vec::new();
        let mut scratch = Vec::new();
        if to <= MAX_PHASES {
            kernels = vec![0.0; to as usize * taps];
            for (phase, kernel) in kernels.chunks_exact_mut(taps).enumerate() {
                fill_kernel(kernel, phase as u64, to, scale, half);
            }
        } else {
            scratch = vec![0.0; taps];
        }
        Self {
            from,
            to,
            taps,
            left,
            kernels,
            scratch,
            pending: vec![0.0; left],
            base: 0,
            next_out: 0,
            total_in: 0,
        }
    }

    fn target(&self) -> u64 {
        let total = u128::from(self.total_in) * u128::from(self.to);
        let from = u128::from(self.from);
        ((2 * total + from) / (2 * from)) as u64
    }

    fn emit(&mut self, out: &mut Vec<f32>) {
        let target = self.target();
        while self.next_out < target {
            let position = self.next_out * self.from;
            let index = position / self.to;
            let phase = (position % self.to) as usize;
            let start = (index - self.base) as usize;
            let Some(window) = self.pending.get(start..start + self.taps) else {
                break;
            };
            let kernel = if self.kernels.is_empty() {
                fill_kernel(
                    &mut self.scratch,
                    phase as u64,
                    self.to,
                    scale(self.from, self.to),
                    self.taps / 2,
                );
                &self.scratch[..]
            } else {
                &self.kernels[phase * self.taps..(phase + 1) * self.taps]
            };
            let sum: f32 = kernel.iter().zip(window).map(|(h, x)| h * x).sum();
            out.push(sum);
            self.next_out += 1;
        }
        let keep_from = ((self.next_out * self.from) / self.to).max(self.base);
        self.pending.drain(..(keep_from - self.base) as usize);
        self.base = keep_from;
    }
}

impl Resampler {
    /// Creates a resampler from `from_hz` to `to_hz`. Fails with [`AudioError::InvalidConfig`] for a rate of 0 Hz, for a downsampling ratio that needs more than 1024 filter phases, or for a ratio of up to 1024 phases whose filter table would hold more than 65536 coefficients. An upsampling ratio of more than 1024 phases is accepted and computes each filter phase when it is needed instead of holding a table.
    pub fn new(from_hz: u32, to_hz: u32) -> Result<Self, AudioError> {
        if from_hz == 0 || to_hz == 0 {
            return Err(AudioError::InvalidConfig(
                "sample rates must be non-zero".into(),
            ));
        }
        let divisor = gcd(u64::from(from_hz), u64::from(to_hz));
        let (from, to) = (u64::from(from_hz) / divisor, u64::from(to_hz) / divisor);
        let mode = if from == to {
            Mode::Passthrough
        } else if to > MAX_PHASES && from > to {
            return Err(AudioError::InvalidConfig(format!(
                "resampling {from_hz} Hz to {to_hz} Hz needs more than {MAX_PHASES} filter phases"
            )));
        } else if to <= MAX_PHASES && to.saturating_mul(2 * half_taps(from, to)) > MAX_TABLE {
            return Err(AudioError::InvalidConfig(format!(
                "resampling {from_hz} Hz to {to_hz} Hz needs a filter table of more than {MAX_TABLE} coefficients"
            )));
        } else {
            Mode::Filter(Box::new(Filter::new(from, to)))
        };
        Ok(Self { mode })
    }

    /// Feeds `input` and returns the samples that are ready, which can be fewer than a proportional share while the filter fills.
    pub fn process(&mut self, input: &[f32]) -> Result<Vec<f32>, AudioError> {
        let mut out = Vec::new();
        self.process_into(input, &mut out)?;
        Ok(out)
    }

    /// Flushes the filter's tail, so the stream's total output reaches its exact length, and resets the resampler for a new stream.
    pub fn finish(&mut self) -> Result<Vec<f32>, AudioError> {
        let mut out = Vec::new();
        self.finish_into(&mut out)?;
        Ok(out)
    }

    /// Reserves the filter's pending input so that `process_into` never
    /// allocates for an input of up to `max_input` samples, and returns the
    /// most samples such a call can append to its output.
    pub(crate) fn reserve(&mut self, max_input: usize) -> usize {
        match &mut self.mode {
            Mode::Passthrough => max_input,
            Mode::Filter(filter) => {
                let (from, to) = (filter.from as usize, filter.to as usize);
                let backlog = filter.taps + from.div_ceil(to) + 1;
                let capacity = backlog + max_input + filter.taps;
                filter
                    .pending
                    .reserve(capacity.saturating_sub(filter.pending.len()));
                ((max_input + filter.taps + 1) * to).div_ceil(from) + 2
            }
        }
    }

    pub(crate) fn process_into(
        &mut self,
        input: &[f32],
        out: &mut Vec<f32>,
    ) -> Result<(), AudioError> {
        match &mut self.mode {
            Mode::Passthrough => out.extend_from_slice(input),
            Mode::Filter(filter) => {
                filter.total_in += input.len() as u64;
                filter.pending.extend_from_slice(input);
                filter.emit(out);
            }
        }
        Ok(())
    }

    pub(crate) fn finish_into(&mut self, out: &mut Vec<f32>) -> Result<(), AudioError> {
        if let Mode::Filter(filter) = &mut self.mode {
            let padding = filter.taps;
            filter.pending.resize(filter.pending.len() + padding, 0.0);
            filter.emit(out);
            filter.pending.clear();
            filter.pending.resize(filter.left, 0.0);
            filter.base = 0;
            filter.next_out = 0;
            filter.total_in = 0;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAIRS: [(u32, u32); 12] = [
        (8_000, 16_000),
        (11_025, 16_000),
        (16_000, 16_000),
        (22_050, 16_000),
        (44_100, 16_000),
        (48_000, 16_000),
        (96_000, 16_000),
        (192_000, 16_000),
        (16_000, 48_000),
        (16_000, 44_100),
        (1, 1_024),
        (1_024, 1),
    ];

    fn pending(r: &Resampler) -> Option<(*const f32, usize)> {
        match &r.mode {
            Mode::Passthrough => None,
            Mode::Filter(f) => Some((f.pending.as_ptr(), f.pending.capacity())),
        }
    }

    fn sizes(max: usize) -> impl Iterator<Item = usize> {
        let mut state = 0x9e37_79b9_u64;
        let random = (0..200).map(move |_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 33) as usize % (max + 1)
        });
        [0, 1, max, max, 1, max.saturating_sub(1)]
            .into_iter()
            .chain(random)
            .chain(std::iter::repeat_n(max, 50))
    }

    #[test]
    fn reserved_buffers_never_grow_for_inputs_up_to_the_reserved_size() -> Result<(), AudioError> {
        for (from, to) in PAIRS {
            for max in [1, 7, 48, 480, 4096] {
                let mut r = Resampler::new(from, to)?;
                let out_capacity = r.reserve(max);
                let mut out = Vec::with_capacity(out_capacity);
                let before = (pending(&r), out.as_ptr(), out.capacity());
                let input: Vec<f32> = (0..max).map(|i| (i as f32 * 0.37).sin()).collect();
                for n in sizes(max) {
                    out.clear();
                    r.process_into(&input[..n], &mut out)?;
                    assert!(out.len() <= out_capacity, "{from}->{to} max {max}");
                    assert_eq!(
                        (pending(&r), out.as_ptr(), out.capacity()),
                        before,
                        "{from}->{to} max {max} input {n}"
                    );
                }
            }
        }
        Ok(())
    }

    fn table_len(r: &Resampler) -> Option<usize> {
        match &r.mode {
            Mode::Passthrough => None,
            Mode::Filter(f) => Some(f.kernels.len()),
        }
    }

    #[test]
    fn the_cap_boundary_pairs_sit_at_and_just_under_the_cap() -> Result<(), AudioError> {
        assert_eq!(table_len(&Resampler::new(4_096, 1)?), Some(65_536));
        assert!(table_len(&Resampler::new(4_095, 1)?) < Some(65_536));
        assert_eq!(table_len(&Resampler::new(4_095, 1_024)?), Some(65_536));
        Ok(())
    }
}
