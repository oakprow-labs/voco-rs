use std::time::Duration;

use voco_audio::{
    AudioDevice, AudioEngine, AudioError, CAPTURE_SAMPLE_RATE, DeviceConfig, EngineConfig,
    FakeDevice, PlaybackBuffer, Resampler,
};

const TEN_MINUTES: Duration = Duration::from_secs(600);
const PREFILL_BUFFERS: usize = 4;

struct Loop {
    device: FakeDevice,
    engine: AudioEngine,
    playback: PlaybackBuffer,
    up: Resampler,
    captured: Vec<f32>,
    pushed: u64,
    pushed_short: u64,
    worst_gap: u64,
    buffer: u64,
}

impl Loop {
    fn start(rate: u32, buffer: usize) -> Result<Self, AudioError> {
        let mut device = FakeDevice::new(DeviceConfig::new(rate, buffer)).with_input_fn(move |i| {
            0.5 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / rate as f32).sin()
        });
        let engine = AudioEngine::start(&mut device, EngineConfig::default())?;
        let playback = engine.playback();
        let prefill = PREFILL_BUFFERS * buffer;
        assert_eq!(playback.push(&vec![0.0; prefill]), prefill);
        Ok(Self {
            device,
            engine,
            playback,
            up: Resampler::new(CAPTURE_SAMPLE_RATE, rate)?,
            captured: vec![0.0; 8192],
            pushed: prefill as u64,
            pushed_short: 0,
            worst_gap: 0,
            buffer: buffer as u64,
        })
    }

    fn step(&mut self, elapsed: Duration) -> Result<(), AudioError> {
        self.stall(elapsed);
        self.feed()
    }

    fn feed(&mut self) -> Result<(), AudioError> {
        let n = self.engine.read_capture(&mut self.captured);
        let frames = self.up.process(&self.captured[..n])?;
        let accepted = self.playback.push(&frames);
        if accepted != frames.len() {
            self.pushed_short += 1;
        }
        self.pushed += accepted as u64;
        Ok(())
    }

    fn stall(&mut self, elapsed: Duration) {
        self.device.advance(elapsed);
        self.check_gap();
    }

    fn check_gap(&mut self) {
        let gap = self
            .playback
            .played_frames()
            .abs_diff(self.device.frames_played());
        self.worst_gap = self.worst_gap.max(gap);
    }

    fn period(&self) -> Duration {
        let config = self.device_config();
        Duration::from_nanos(
            config.buffer_frames as u64 * 1_000_000_000 / u64::from(config.sample_rate),
        )
    }

    fn device_config(&self) -> DeviceConfig {
        self.device.config()
    }

    fn assert_clean(&self) {
        assert_eq!(self.playback.underruns(), 0);
        assert_eq!(self.pushed_short, 0);
        assert_eq!(self.engine.capture_dropped(), 0);
        assert!(
            self.worst_gap <= self.buffer,
            "worst gap {} > buffer {}",
            self.worst_gap,
            self.buffer
        );
        assert_eq!(
            self.playback.played_frames() + self.playback.len() as u64,
            self.pushed,
            "every pushed frame is either played or still queued"
        );
        assert!(self.playback.played_frames() >= self.device.frames_played());
        assert!(self.playback.played_frames() - self.device.frames_played() <= self.buffer);
    }
}

fn run_ten_minutes(rate: u32, buffer: usize, polls_ms: &[u64]) -> Result<Loop, AudioError> {
    let mut run = Loop::start(rate, buffer)?;
    let cycle: u64 = polls_ms.iter().sum();
    assert_eq!(TEN_MINUTES.as_millis() as u64 % cycle, 0);
    for _ in 0..TEN_MINUTES.as_millis() as u64 / cycle {
        for &ms in polls_ms {
            run.step(Duration::from_millis(ms))?;
        }
    }
    assert_eq!(run.device.now(), TEN_MINUTES);
    Ok(run)
}

#[test]
fn ten_minutes_at_44_1_khz_with_512_frame_buffers_and_unaligned_polls() -> Result<(), AudioError> {
    let run = run_ten_minutes(44_100, 512, &[3, 7, 11, 9])?;
    run.assert_clean();
    assert_eq!(run.worst_gap, 512);
    assert!(run.playback.played_frames() >= 600 * 44_100 - 2 * PREFILL_BUFFERS as u64 * 512);
    Ok(())
}

#[test]
fn ten_minutes_at_48_khz_with_1024_frame_buffers_and_unaligned_polls() -> Result<(), AudioError> {
    let run = run_ten_minutes(48_000, 1024, &[5, 13, 2, 17, 3])?;
    run.assert_clean();
    assert_eq!(run.worst_gap, 1024);
    assert!(run.playback.played_frames() >= 600 * 48_000 - 2 * PREFILL_BUFFERS as u64 * 1024);
    Ok(())
}

fn stalled_run(extra_periods: u32) -> Result<(Loop, usize), AudioError> {
    let mut run = Loop::start(48_000, 480)?;
    let period = run.period();
    assert_eq!(period, Duration::from_millis(10));
    for _ in 0..6_000 {
        run.step(period)?;
    }
    let top_up = (480 - run.playback.len() % 480) % 480;
    assert_eq!(run.playback.push(&vec![0.0; top_up]), top_up);
    run.pushed += top_up as u64;
    assert_eq!(run.playback.len() % 480, 0);
    let covered = run.playback.len() as u32 / 480;
    assert!(covered >= 1, "level {}", run.playback.len());
    for _ in 0..covered + extra_periods {
        run.stall(period);
    }
    let level_after_stall = run.playback.len();
    run.feed()?;
    for _ in 0..6_000 {
        run.step(period)?;
    }
    Ok((run, level_after_stall))
}

#[test]
fn a_stall_the_queued_audio_covers_exactly_is_not_an_underrun() -> Result<(), AudioError> {
    let (run, level_after_stall) = stalled_run(0)?;
    assert_eq!(level_after_stall, 0);
    run.assert_clean();
    Ok(())
}

#[test]
fn a_stall_one_period_longer_than_the_queued_audio_is_exactly_one_underrun()
-> Result<(), AudioError> {
    let (run, level_after_stall) = stalled_run(1)?;
    assert_eq!(level_after_stall, 0);
    assert_eq!(run.playback.underruns(), 1);
    assert!(run.worst_gap <= run.buffer, "worst gap {}", run.worst_gap);
    assert_eq!(
        run.playback.played_frames() + run.playback.len() as u64,
        run.pushed
    );
    Ok(())
}
