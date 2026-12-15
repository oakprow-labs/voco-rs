//! M3 loopback check: microphone to 16 kHz capture, back up to the device rate,
//! into the playback buffer, for a set time. Prints a report and exits non-zero
//! on a failure.
//!
//! `cargo run -p voco-audio --example loopback -- --device fake` runs on the fake
//! device's virtual clock. `cargo run --release -p voco-audio --features cpal
//! --example loopback -- --device cpal` runs on the default sound devices in
//! real time; see docs/manual-validation.md.

use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use voco_audio::{
    AudioDevice, AudioEngine, AudioError, CAPTURE_SAMPLE_RATE, DeviceConfig, EngineConfig,
    FakeDevice, InputCallback, OutputCallback, Resampler,
};

const POLL: Duration = Duration::from_millis(5);
const PREFILL_BUFFERS: usize = 4;

#[derive(Debug, Default)]
struct Requested {
    frames: AtomicU64,
    largest: AtomicU64,
}

struct Tap<D> {
    inner: D,
    requested: Arc<Requested>,
}

impl<D: AudioDevice> AudioDevice for Tap<D> {
    fn config(&self) -> DeviceConfig {
        self.inner.config()
    }

    fn start(
        &mut self,
        mut output: OutputCallback,
        input: InputCallback,
    ) -> Result<(), AudioError> {
        let requested = Arc::clone(&self.requested);
        self.inner.start(
            Box::new(move |out| {
                output(out);
                let frames = out.len() as u64;
                requested.frames.fetch_add(frames, Ordering::Relaxed);
                requested.largest.fetch_max(frames, Ordering::Relaxed);
            }),
            input,
        )
    }
}

struct Args {
    device: String,
    seconds: u64,
    buffer: usize,
    rate: u32,
}

impl Args {
    fn parse() -> Result<Self, String> {
        let mut args = Self {
            device: "fake".into(),
            seconds: 600,
            buffer: 480,
            rate: 48_000,
        };
        let mut it = std::env::args().skip(1);
        while let Some(flag) = it.next() {
            let value = it.next().ok_or(format!("{flag} needs a value"))?;
            let bad = |e: std::num::ParseIntError| format!("{flag} {value}: {e}");
            match flag.as_str() {
                "--device" => args.device = value,
                "--seconds" => args.seconds = value.parse().map_err(bad)?,
                "--buffer" => args.buffer = value.parse().map_err(bad)?,
                "--rate" => args.rate = value.parse().map_err(bad)?,
                _ => return Err(format!("unknown flag {flag}")),
            }
        }
        Ok(args)
    }
}

#[derive(Debug, Default)]
struct Report {
    sample_rate: u32,
    buffer_frames: usize,
    seconds: f64,
    underruns: u64,
    capture_dropped: u64,
    pushed_short: u64,
    played_frames: u64,
    requested_frames: u64,
    largest_callback: u64,
    worst_counter_gap: u64,
    rate_offset_ppm: f64,
    stream_errors: Option<u64>,
}

impl Report {
    fn passed(&self) -> bool {
        self.underruns == 0
            && self.capture_dropped == 0
            && self.pushed_short == 0
            && self.stream_errors.unwrap_or(0) == 0
            && self.worst_counter_gap <= self.largest_callback.max(1)
    }

    fn print(&self, device: &str) {
        println!("device: {device}");
        println!("sample_rate: {}", self.sample_rate);
        println!("buffer_frames: {}", self.buffer_frames);
        println!("largest_callback_frames: {}", self.largest_callback);
        println!("seconds: {:.1}", self.seconds);
        println!("underruns: {}", self.underruns);
        println!("capture_dropped: {}", self.capture_dropped);
        println!("pushed_short: {}", self.pushed_short);
        match self.stream_errors {
            Some(errors) => println!("stream_errors: {errors}"),
            None => println!("stream_errors: n/a"),
        }
        println!("played_frames: {}", self.played_frames);
        println!("requested_frames: {}", self.requested_frames);
        println!("worst_counter_gap: {}", self.worst_counter_gap);
        println!("rate_offset_ppm: {:.0}", self.rate_offset_ppm);
        println!("result: {}", if self.passed() { "PASS" } else { "FAIL" });
    }
}

fn run<D: AudioDevice>(
    tap: &mut Tap<D>,
    seconds: u64,
    mut wait: impl FnMut(&mut D, Duration),
    elapsed: impl Fn(&D) -> Duration,
) -> Result<Report, AudioError> {
    let config = tap.config();
    let mut engine = AudioEngine::start(tap, EngineConfig::default())?;
    let playback = engine.playback();
    let mut up = Resampler::new(CAPTURE_SAMPLE_RATE, config.sample_rate)?;
    let mut captured = vec![0.0; 16_384];
    let prefill = vec![0.0; PREFILL_BUFFERS * config.buffer_frames];
    let mut report = Report {
        sample_rate: config.sample_rate,
        buffer_frames: config.buffer_frames,
        ..Report::default()
    };
    if playback.push(&prefill) != prefill.len() {
        report.pushed_short += 1;
    }
    let unfed = tap.requested.frames.load(Ordering::Relaxed);
    let fed_at = elapsed(&tap.inner);
    let total = Duration::from_secs(seconds);
    let mut next_minute = 60;
    while elapsed(&tap.inner) < total {
        wait(&mut tap.inner, POLL);
        let n = engine.read_capture(&mut captured);
        let frames = up.process(&captured[..n])?;
        if playback.push(&frames) != frames.len() {
            report.pushed_short += 1;
        }
        let played = playback.played_frames();
        let requested = tap.requested.frames.load(Ordering::Relaxed) - unfed;
        let gap = played.abs_diff(requested);
        report.worst_counter_gap = report.worst_counter_gap.max(gap);
        if elapsed(&tap.inner).as_secs() >= next_minute {
            eprintln!(
                "minute {}: underruns {}, worst gap {}",
                next_minute / 60,
                playback.underruns(),
                report.worst_counter_gap
            );
            next_minute += 60;
        }
    }
    report.seconds = elapsed(&tap.inner).as_secs_f64();
    report.underruns = playback.underruns();
    report.capture_dropped = engine.capture_dropped();
    report.played_frames = playback.played_frames();
    report.requested_frames = tap.requested.frames.load(Ordering::Relaxed) - unfed;
    report.largest_callback = tap.requested.largest.load(Ordering::Relaxed);
    let expected = (elapsed(&tap.inner) - fed_at).as_secs_f64() * f64::from(config.sample_rate);
    if expected > 0.0 {
        report.rate_offset_ppm = (report.requested_frames as f64 - expected) / expected * 1e6;
    }
    Ok(report)
}

fn run_fake(args: &Args) -> Result<Report, String> {
    let rate = args.rate;
    let device = FakeDevice::new(DeviceConfig::new(rate, args.buffer)).with_input_fn(move |i| {
        0.5 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / rate as f32).sin()
    });
    let mut tap = Tap {
        inner: device,
        requested: Arc::default(),
    };
    run(&mut tap, args.seconds, FakeDevice::advance, FakeDevice::now).map_err(|e| format!("{e:?}"))
}

#[cfg(feature = "cpal")]
fn run_cpal(args: &Args) -> Result<Report, String> {
    let device = voco_audio::CpalDevice::new()
        .map_err(|e| format!("{e:?}"))?
        .with_buffer_frames(args.buffer);
    let mut tap = Tap {
        inner: device,
        requested: Arc::default(),
    };
    let started = std::time::Instant::now();
    let mut report = run(
        &mut tap,
        args.seconds,
        |_, poll| std::thread::sleep(poll),
        |_| started.elapsed(),
    )
    .map_err(|e| format!("{e:?}"))?;
    report.stream_errors = Some(tap.inner.stream_errors());
    Ok(report)
}

#[cfg(not(feature = "cpal"))]
fn run_cpal(_: &Args) -> Result<Report, String> {
    Err("the cpal device needs `--features cpal`".into())
}

fn main() -> ExitCode {
    let result = Args::parse().and_then(|args| {
        let report = match args.device.as_str() {
            "fake" => run_fake(&args),
            "cpal" => run_cpal(&args),
            other => Err(format!("unknown device {other}: use fake or cpal")),
        }?;
        report.print(&args.device);
        Ok(report.passed())
    });
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(2)
        }
    }
}
