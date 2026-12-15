use std::time::Duration;

use voco_audio::{
    AudioEngine, AudioError, CAPTURE_SAMPLE_RATE, DeviceConfig, EngineConfig, FakeDevice, Resampler,
};

const STEP: Duration = Duration::from_millis(10);

fn ramp(len: usize) -> Vec<f32> {
    (0..len).map(|i| (i as f32 + 1.0) / 1024.0).collect()
}

fn fire(device: &mut FakeDevice, ticks: u32) {
    let target = STEP * (ticks - 1);
    device.advance(target - device.now());
}

fn drain(engine: &mut AudioEngine) -> Vec<f32> {
    let mut all = Vec::new();
    let mut out = [0.0; 1000];
    loop {
        let n = engine.read_far_end(&mut out);
        if n == 0 {
            return all;
        }
        all.extend_from_slice(&out[..n]);
    }
}

#[test]
fn far_end_capacity_defaults_to_two_seconds_and_has_a_setter() {
    assert_eq!(EngineConfig::default().far_end_capacity_frames, 32_000);
    assert_eq!(
        EngineConfig::default()
            .with_far_end_capacity_frames(160)
            .far_end_capacity_frames,
        160
    );
}

#[test]
fn the_engine_rejects_an_empty_far_end_queue() {
    let mut device = FakeDevice::new(DeviceConfig::new(16_000, 160));
    let bad = EngineConfig::default().with_far_end_capacity_frames(0);
    assert!(matches!(
        AudioEngine::start(&mut device, bad),
        Err(AudioError::InvalidConfig(_))
    ));
}

#[test]
fn nothing_is_tapped_before_the_first_tick() {
    let mut device = FakeDevice::new(DeviceConfig::new(16_000, 160));
    let mut engine = AudioEngine::start(&mut device, EngineConfig::default()).unwrap();
    engine.playback().push(&ramp(100));
    assert_eq!(drain(&mut engine), []);
    assert_eq!(engine.far_end_dropped(), 0);
}

#[test]
fn at_the_capture_rate_the_tap_is_exactly_what_the_speaker_got() {
    let mut device = FakeDevice::new(DeviceConfig::new(16_000, 160)).with_recording();
    let mut engine = AudioEngine::start(&mut device, EngineConfig::default()).unwrap();
    let audio = ramp(400);
    engine.playback().push(&audio);
    fire(&mut device, 4);
    let tapped = drain(&mut engine);
    assert_eq!(tapped.len(), 640);
    assert_eq!(device.output().len(), 480);
    assert_eq!(tapped[..480], device.output()[..]);
    assert_eq!(tapped[..400], audio[..]);
    assert!(tapped[400..].iter().all(|s| *s == 0.0));
}

#[test]
fn silence_while_idle_or_paused_is_tapped_as_zeros() {
    let mut device = FakeDevice::new(DeviceConfig::new(16_000, 160));
    let mut engine = AudioEngine::start(&mut device, EngineConfig::default()).unwrap();
    fire(&mut device, 1);
    assert_eq!(drain(&mut engine), vec![0.0; 160]);
    let playback = engine.playback();
    playback.push(&ramp(160));
    playback.pause();
    fire(&mut device, 2);
    assert_eq!(drain(&mut engine), vec![0.0; 160]);
    assert_eq!(playback.played_frames(), 0);
    playback.resume();
    fire(&mut device, 3);
    assert_eq!(drain(&mut engine), ramp(160));
}

#[test]
fn at_the_device_rate_the_tap_is_resampled_to_the_capture_rate() {
    let rate = 48_000;
    let buffer = 480;
    let mut device = FakeDevice::new(DeviceConfig::new(rate, buffer)).with_recording();
    let mut engine = AudioEngine::start(&mut device, EngineConfig::default()).unwrap();
    engine.playback().push(&ramp(1000));
    fire(&mut device, 5);
    let tapped = drain(&mut engine);

    assert_eq!(device.output().len(), 4 * buffer);
    let mut expected = Vec::new();
    let mut resampler = Resampler::new(rate, CAPTURE_SAMPLE_RATE).unwrap();
    for chunk in device.output().chunks(buffer) {
        expected.extend(resampler.process(chunk).unwrap());
    }
    assert!(!expected.is_empty());
    assert!(tapped.len() > expected.len());
    assert_eq!(tapped[..expected.len()], expected[..]);
}

#[test]
fn a_full_far_end_queue_drops_and_counts_never_blocks() {
    let mut device = FakeDevice::new(DeviceConfig::new(16_000, 160));
    let config = EngineConfig::default().with_far_end_capacity_frames(300);
    let mut engine = AudioEngine::start(&mut device, config).unwrap();
    engine.playback().push(&ramp(480));
    fire(&mut device, 3);
    assert_eq!(engine.far_end_dropped(), 180);
    assert_eq!(drain(&mut engine), ramp(300));
    assert_eq!(engine.playback().played_frames(), 480);
}

#[test]
fn the_tap_keeps_running_across_a_flush() {
    let mut device = FakeDevice::new(DeviceConfig::new(16_000, 160));
    let mut engine = AudioEngine::start(&mut device, EngineConfig::default()).unwrap();
    let playback = engine.playback();
    playback.push(&ramp(320));
    fire(&mut device, 1);
    playback.flush();
    fire(&mut device, 2);
    let tapped = drain(&mut engine);
    assert_eq!(tapped[..160], ramp(160)[..]);
    assert_eq!(tapped[160..], [0.0; 160]);
}
