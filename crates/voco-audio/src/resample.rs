use std::f64::consts::PI;

use crate::AudioError;

const ZERO_CROSSINGS: f64 = 8.0;
const MAX_PHASES: u64 = 1024;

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
    pending: Vec<f32>,
    base: u64,
    next_out: u64,
    total_in: u64,
}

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

impl Filter {
    fn new(from: u64, to: u64) -> Self {
        let scale = (to as f64 / from as f64).min(1.0);
        let half = (ZERO_CROSSINGS / scale).ceil() as usize;
        let taps = 2 * half;
        let left = half - 1;
        let mut kernels = Vec::with_capacity(to as usize * taps);
        for phase in 0..to {
            let frac = phase as f64 / to as f64;
            let start = kernels.len();
            for k in 0..taps {
                let d = k as f64 - left as f64 - frac;
                let weight = scale * sinc(scale * d) * blackman(d / half as f64);
                kernels.push(weight as f32);
            }
            let sum: f32 = kernels[start..].iter().sum();
            if sum != 0.0 {
                kernels[start..].iter_mut().for_each(|w| *w /= sum);
            }
        }
        Self {
            from,
            to,
            taps,
            left,
            kernels,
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
            let kernel = &self.kernels[phase * self.taps..(phase + 1) * self.taps];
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
        } else if to > MAX_PHASES {
            return Err(AudioError::InvalidConfig(format!(
                "resampling {from_hz} Hz to {to_hz} Hz needs more than {MAX_PHASES} filter phases"
            )));
        } else {
            Mode::Filter(Box::new(Filter::new(from, to)))
        };
        Ok(Self { mode })
    }

    pub fn process(&mut self, input: &[f32]) -> Result<Vec<f32>, AudioError> {
        let mut out = Vec::new();
        self.process_into(input, &mut out)?;
        Ok(out)
    }

    pub fn finish(&mut self) -> Result<Vec<f32>, AudioError> {
        let mut out = Vec::new();
        self.finish_into(&mut out)?;
        Ok(out)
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
