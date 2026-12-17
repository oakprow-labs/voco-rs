use std::fmt;
use std::time::Duration;

use crate::{AudioDevice, AudioError, DeviceConfig, InputCallback, OutputCallback};

const NANOS_PER_SECOND: u128 = 1_000_000_000;
const PADDING_BITS: u32 = 0x7FC0_0001;

fn padding() -> f32 {
    f32::from_bits(PADDING_BITS)
}

fn is_padding(sample: f32) -> bool {
    sample.to_bits() == PADDING_BITS
}

type InputFn = Box<dyn FnMut(u64) -> f32 + Send>;

/// A device on a virtual clock, for tests that need no sound card and no waiting.
///
/// The clock moves only through [`advance`](FakeDevice::advance). Tick `k` fires when `k * buffer_frames / sample_rate` is not after the clock, so the callbacks run in the caller's thread. Like the cpal device, it refuses a second `start` with [`AudioError::Device`]. The input callback is fed from a function of the sample index, and the output can be recorded. Audible output frames are counted by marking the buffer before each output callback with a NaN of a fixed payload and counting the samples that no longer carry it. A callback that writes that exact bit pattern is counted as padding; any other NaN is audio.
pub struct FakeDevice {
    config: DeviceConfig,
    input_fn: InputFn,
    recording: bool,
    recorded: Vec<f32>,
    callbacks: Option<(OutputCallback, InputCallback)>,
    now: Duration,
    first_tick: u64,
    fired: u64,
    settled_frames: u64,
    last_tick_frames: u64,
    input_index: u64,
    output_scratch: Vec<f32>,
    input_scratch: Vec<f32>,
}

impl fmt::Debug for FakeDevice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeDevice")
            .field("config", &self.config)
            .field("now", &self.now)
            .field("fired", &self.fired)
            .finish_non_exhaustive()
    }
}

impl FakeDevice {
    /// Creates a device with the given format. Its input is silence and it records no output until configured otherwise.
    pub fn new(config: DeviceConfig) -> Self {
        Self {
            config,
            input_fn: Box::new(|_| 0.0),
            recording: false,
            recorded: Vec::new(),
            callbacks: None,
            now: Duration::ZERO,
            first_tick: 0,
            fired: 0,
            settled_frames: 0,
            last_tick_frames: 0,
            input_index: 0,
            output_scratch: vec![padding(); config.buffer_frames],
            input_scratch: vec![0.0; config.buffer_frames],
        }
    }

    /// Replaces the input source. `input` maps the index of a captured sample, counted from 0 across the whole run, to its value.
    pub fn with_input_fn(mut self, input: impl FnMut(u64) -> f32 + Send + 'static) -> Self {
        self.input_fn = Box::new(input);
        self
    }

    /// Records the output so that [`output`](FakeDevice::output) returns it. Unrecorded output is not kept, to save memory in long runs.
    pub fn with_recording(mut self) -> Self {
        self.recording = true;
        self
    }

    /// Moves the clock forward by `elapsed` and runs every tick that has become due, each calling the output callback and then the input callback. Does nothing visible before the device has started.
    pub fn advance(&mut self, elapsed: Duration) {
        self.now += elapsed;
        while self.callbacks.is_some() && self.tick_is_due(self.fired) {
            self.fire_tick();
        }
    }

    /// Returns the virtual time elapsed since the device was created.
    pub fn now(&self) -> Duration {
        self.now
    }

    /// Returns the number of audible frames in ticks that have ended by the current time. Padding the output callback left unwritten is not counted, so this tracks what a speaker has played, and it trails the playback buffer's counter by up to one period.
    pub fn frames_played(&self) -> u64 {
        if self.fired > 0 && self.tick_has_ended(self.fired - 1) {
            self.settled_frames + self.last_tick_frames
        } else {
            self.settled_frames
        }
    }

    /// Returns the recorded output of the ticks that have ended by the current time, with unwritten frames as 0.0. Empty unless [`with_recording`](FakeDevice::with_recording) was called.
    pub fn output(&self) -> &[f32] {
        let ended = match self.fired {
            fired if fired <= self.first_tick => 0,
            fired if self.tick_has_ended(fired - 1) => fired - self.first_tick,
            fired => fired - 1 - self.first_tick,
        };
        let end = (ended as usize * self.config.buffer_frames).min(self.recorded.len());
        &self.recorded[..end]
    }

    fn tick_start_scaled(&self, tick: u64) -> u128 {
        u128::from(tick) * self.config.buffer_frames as u128 * NANOS_PER_SECOND
    }

    fn now_scaled(&self) -> u128 {
        self.now.as_nanos() * u128::from(self.config.sample_rate)
    }

    fn tick_is_due(&self, tick: u64) -> bool {
        self.tick_start_scaled(tick) <= self.now_scaled()
    }

    fn tick_has_ended(&self, tick: u64) -> bool {
        self.tick_is_due(tick + 1)
    }

    fn fire_tick(&mut self) {
        let Some((output, input)) = self.callbacks.as_mut() else {
            return;
        };
        self.settled_frames += self.last_tick_frames;
        self.output_scratch.fill(padding());
        output(&mut self.output_scratch);
        self.last_tick_frames = self
            .output_scratch
            .iter()
            .filter(|s| !is_padding(**s))
            .count() as u64;
        if self.recording {
            self.recorded.extend(
                self.output_scratch
                    .iter()
                    .map(|s| if is_padding(*s) { 0.0 } else { *s }),
            );
        }
        for sample in &mut self.input_scratch {
            *sample = (self.input_fn)(self.input_index);
            self.input_index += 1;
        }
        input(&self.input_scratch);
        self.fired += 1;
    }
}

impl AudioDevice for FakeDevice {
    fn config(&self) -> DeviceConfig {
        self.config
    }

    fn start(&mut self, output: OutputCallback, input: InputCallback) -> Result<(), AudioError> {
        if self.callbacks.is_some() {
            return Err(AudioError::Device("device already started".into()));
        }
        if self.config.buffer_frames == 0 || self.config.sample_rate == 0 {
            return Err(AudioError::InvalidConfig(
                "device sample rate and buffer must be non-zero".into(),
            ));
        }
        let period = self.tick_start_scaled(1);
        self.fired = self.now_scaled().div_ceil(period) as u64;
        self.first_tick = self.fired;
        self.callbacks = Some((output, input));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_padding_marker_is_a_nan_that_arithmetic_does_not_produce() {
        let zero = std::hint::black_box(0.0_f32);
        assert!(padding().is_nan());
        assert!(!is_padding(f32::NAN));
        assert!(!is_padding(-f32::NAN));
        assert!(!is_padding(zero / zero));
        assert!(!is_padding(f32::INFINITY - f32::INFINITY));
    }

    #[test]
    fn a_callback_that_writes_the_marker_is_counted_as_padding() {
        let mut device = FakeDevice::new(DeviceConfig::new(48_000, 4)).with_recording();
        let started = device.start(
            Box::new(|buf| buf.fill(f32::from_bits(PADDING_BITS))),
            Box::new(|_| {}),
        );
        assert!(started.is_ok());
        device.advance(Duration::from_millis(1));
        assert_eq!(device.frames_played(), 0);
        assert!(device.output().iter().all(|s| *s == 0.0));
    }
}
