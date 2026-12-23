use std::time::Duration;

use voco_audio::{
    AudioDevice, AudioEngine, AudioError, CAPTURE_SAMPLE_RATE, DeviceConfig, EngineConfig,
    FakeDevice, Resampler,
};

const RATE: u32 = 48_000;
const BUFFER: usize = 480;
const STEP: Duration = Duration::from_millis(10);

fn config() -> DeviceConfig {
    DeviceConfig::new(RATE, BUFFER)
}

fn tone_fn(hz: f32) -> impl FnMut(u64) -> f32 + Send + 'static {
    move |i| 0.5 * (2.0 * std::f32::consts::PI * hz * i as f32 / RATE as f32).sin()
}

fn constant_fn(value: f32) -> impl FnMut(u64) -> f32 + Send + 'static {
    move |_| value
}

#[test]
fn default_config_is_48_khz_with_ten_millisecond_buffers() {
    assert_eq!(DeviceConfig::default(), DeviceConfig::new(48_000, 480));
    assert_eq!(
        DeviceConfig::default()
            .with_sample_rate(44_100)
            .with_buffer_frames(441),
        DeviceConfig::new(44_100, 441)
    );
}

#[test]
fn the_engine_tells_the_rate_it_plays_at() -> Result<(), AudioError> {
    for rate in [16_000, 44_100, 48_000] {
        let mut device = FakeDevice::new(DeviceConfig::new(rate, BUFFER));
        let engine = AudioEngine::start(&mut device, EngineConfig::default())?;
        assert_eq!(engine.playback_sample_rate(), rate);
    }
    Ok(())
}

#[test]
fn the_engine_rejects_an_empty_device_buffer() {
    let mut device = FakeDevice::new(DeviceConfig::new(RATE, 0));
    assert!(matches!(
        AudioEngine::start(&mut device, EngineConfig::default()),
        Err(AudioError::InvalidConfig(_))
    ));
}

#[test]
fn the_engine_rejects_empty_queues() {
    let mut device = FakeDevice::new(config());
    let bad = EngineConfig::default().with_playback_capacity_frames(0);
    assert!(matches!(
        AudioEngine::start(&mut device, bad),
        Err(AudioError::InvalidConfig(_))
    ));
    let bad = EngineConfig::default().with_capture_capacity_frames(0);
    assert!(matches!(
        AudioEngine::start(&mut device, bad),
        Err(AudioError::InvalidConfig(_))
    ));
}

#[test]
fn the_fake_clock_starts_at_zero_and_advances_exactly() {
    let mut device = FakeDevice::new(config());
    assert_eq!(device.now(), Duration::ZERO);
    device.advance(Duration::from_millis(25));
    assert_eq!(device.now(), Duration::from_millis(25));
}

#[test]
fn the_fake_counts_a_period_only_once_it_has_ended() {
    let mut device = FakeDevice::new(config());
    let engine = AudioEngine::start(&mut device, EngineConfig::default()).unwrap();
    engine.playback().push(&vec![0.5; 4 * BUFFER]);
    device.advance(Duration::from_millis(9));
    assert_eq!(device.frames_played(), 0);
    device.advance(Duration::from_millis(1));
    assert_eq!(device.frames_played(), BUFFER as u64);
    device.advance(Duration::from_millis(20));
    assert_eq!(device.frames_played(), 3 * BUFFER as u64);
}

#[test]
fn the_fake_does_not_count_padding_as_played() {
    let mut device = FakeDevice::new(config()).with_recording();
    let engine = AudioEngine::start(&mut device, EngineConfig::default()).unwrap();
    engine.playback().push(&vec![0.5; 100]);
    device.advance(Duration::from_millis(30));
    assert_eq!(device.frames_played(), 100);
    assert_eq!(device.output().iter().filter(|&&s| s != 0.0).count(), 100);
    assert_eq!(device.output().len(), 3 * BUFFER);
}

#[test]
fn the_counter_leads_the_speaker_by_less_than_one_buffer() {
    let mut device = FakeDevice::new(config());
    let engine = AudioEngine::start(&mut device, EngineConfig::default()).unwrap();
    let playback = engine.playback();
    playback.push(&vec![0.5; 10 * BUFFER]);
    for _ in 0..7 {
        device.advance(Duration::from_millis(3));
        let lead = playback.played_frames() - device.frames_played();
        assert!(lead <= BUFFER as u64, "lead {lead}");
    }
}

#[test]
fn an_empty_playback_buffer_leaves_the_device_silent_without_underruns() {
    let mut device = FakeDevice::new(config()).with_recording();
    let engine = AudioEngine::start(&mut device, EngineConfig::default()).unwrap();
    device.advance(Duration::from_millis(100));
    assert_eq!(engine.playback().underruns(), 0);
    assert_eq!(engine.playback().played_frames(), 0);
    assert!(device.output().iter().all(|&s| s == 0.0));
}

#[test]
fn starving_the_speaker_is_one_underrun_and_the_counter_ignores_the_gap() {
    let mut device = FakeDevice::new(config());
    let engine = AudioEngine::start(&mut device, EngineConfig::default()).unwrap();
    let playback = engine.playback();
    playback.push(&vec![0.5; BUFFER + 100]);
    device.advance(Duration::from_millis(50));
    assert_eq!(playback.underruns(), 1);
    assert_eq!(playback.played_frames(), BUFFER as u64 + 100);
}

#[test]
fn barge_in_flush_keeps_the_counter_at_what_was_handed_to_the_speaker() {
    let mut device = FakeDevice::new(config());
    let engine = AudioEngine::start(&mut device, EngineConfig::default()).unwrap();
    let playback = engine.playback();
    playback.push(&vec![0.5; 1000]);
    device.advance(Duration::from_millis(10));
    assert_eq!(playback.played_frames(), 2 * BUFFER as u64);
    assert_eq!(playback.flush(), 1000 - 2 * BUFFER);
    device.advance(Duration::from_millis(100));
    assert_eq!(playback.played_frames(), 2 * BUFFER as u64);
    assert_eq!(playback.underruns(), 0);
    playback.push(&vec![0.5; 100]);
    device.advance(Duration::from_millis(20));
    assert_eq!(playback.played_frames(), 2 * BUFFER as u64 + 100);
    assert_eq!(device.frames_played(), playback.played_frames());
}

#[test]
fn a_flush_at_a_period_boundary_drops_nothing_that_was_handed_out() {
    let mut device = FakeDevice::new(config());
    let engine = AudioEngine::start(&mut device, EngineConfig::default()).unwrap();
    let playback = engine.playback();
    playback.push(&vec![0.5; 3 * BUFFER]);
    device.advance(Duration::from_millis(10));
    let handed = playback.played_frames();
    playback.flush();
    device.advance(Duration::from_millis(50));
    assert_eq!(playback.played_frames(), handed);
    assert_eq!(device.frames_played(), handed);
}

#[test]
fn pause_silences_the_speaker_and_resume_continues_where_it_stopped() {
    let mut device = FakeDevice::new(config());
    let engine = AudioEngine::start(&mut device, EngineConfig::default()).unwrap();
    let playback = engine.playback();
    playback.push(&vec![0.5; 4 * BUFFER]);
    device.advance(Duration::from_millis(10));
    let before = playback.played_frames();
    playback.pause();
    device.advance(Duration::from_millis(50));
    assert_eq!(playback.played_frames(), before);
    assert_eq!(playback.underruns(), 0);
    playback.resume();
    device.advance(Duration::from_millis(50));
    assert_eq!(playback.played_frames(), 4 * BUFFER as u64);
}

#[test]
fn capture_is_resampled_to_sixteen_khz() {
    let mut device = FakeDevice::new(config()).with_input_fn(tone_fn(440.0));
    let mut engine = AudioEngine::start(&mut device, EngineConfig::default()).unwrap();
    device.advance(Duration::from_secs(1));
    let mut out = vec![0.0; 20_000];
    let n = engine.read_capture(&mut out);
    let per_buffer = BUFFER * CAPTURE_SAMPLE_RATE as usize / RATE as usize;
    assert!(
        n <= 16_000 + per_buffer && n + 2 * per_buffer >= 16_000,
        "{n}"
    );
    assert_eq!(engine.capture_dropped(), 0);
    assert_eq!(CAPTURE_SAMPLE_RATE, 16_000);
}

#[test]
fn reading_capture_twice_does_not_return_the_same_frames() {
    let mut device = FakeDevice::new(config()).with_input_fn(tone_fn(440.0));
    let mut engine = AudioEngine::start(&mut device, EngineConfig::default()).unwrap();
    device.advance(Duration::from_millis(100));
    let mut out = vec![0.0; 20_000];
    assert!(engine.read_capture(&mut out) > 0);
    assert_eq!(engine.read_capture(&mut out), 0);
}

#[test]
fn a_stalled_capture_consumer_drops_frames_and_never_blocks() {
    let mut device = FakeDevice::new(config()).with_input_fn(constant_fn(0.25));
    let config = EngineConfig::default().with_capture_capacity_frames(100);
    let mut engine = AudioEngine::start(&mut device, config).unwrap();
    device.advance(Duration::from_secs(1));
    assert!(engine.capture_dropped() > 0);
    let mut out = vec![0.0; 1000];
    assert_eq!(engine.read_capture(&mut out), 100);
}

#[test]
fn capture_that_fits_exactly_drops_nothing() {
    let mut device = FakeDevice::new(config()).with_input_fn(constant_fn(0.25));
    let config = EngineConfig::default().with_capture_capacity_frames(16_000);
    let mut engine = AudioEngine::start(&mut device, config).unwrap();
    device.advance(Duration::from_millis(100));
    assert_eq!(engine.capture_dropped(), 0);
    let mut out = vec![0.0; 16_000];
    assert!(engine.read_capture(&mut out) <= 1_600 + BUFFER);
}

#[test]
fn ten_minutes_of_loopback_has_no_underruns_and_the_counter_stays_within_one_buffer() {
    let mut device = FakeDevice::new(config()).with_input_fn(tone_fn(440.0));
    let mut engine = AudioEngine::start(&mut device, EngineConfig::default()).unwrap();
    let playback = engine.playback();
    let mut up = Resampler::new(CAPTURE_SAMPLE_RATE, RATE).unwrap();
    assert_eq!(playback.push(&vec![0.0; 4 * BUFFER]), 4 * BUFFER);
    let mut captured = vec![0.0; 4096];
    let mut worst_gap = 0;
    let mut pushed_short = 0;
    for _ in 0..60_000 {
        device.advance(STEP);
        let n = engine.read_capture(&mut captured);
        let frames = up.process(&captured[..n]).unwrap();
        if playback.push(&frames) != frames.len() {
            pushed_short += 1;
        }
        let gap = playback.played_frames().abs_diff(device.frames_played());
        worst_gap = worst_gap.max(gap);
    }
    assert_eq!(device.now(), Duration::from_secs(600));
    assert_eq!(playback.underruns(), 0);
    assert_eq!(pushed_short, 0);
    assert_eq!(engine.capture_dropped(), 0);
    assert!(worst_gap <= BUFFER as u64, "worst gap {worst_gap}");
    assert!(playback.played_frames() >= 600 * RATE as u64 - 8 * BUFFER as u64);
}

#[test]
fn any_audio_device_can_be_started_through_the_generic_entry_point() {
    fn start(device: &mut impl AudioDevice) -> Result<AudioEngine, AudioError> {
        AudioEngine::start(device, EngineConfig::default())
    }
    let mut device = FakeDevice::new(config());
    assert!(start(&mut device).is_ok());
}
