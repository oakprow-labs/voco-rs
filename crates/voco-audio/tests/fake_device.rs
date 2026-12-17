use std::time::Duration;

use voco_audio::{AudioDevice, AudioError, DeviceConfig, FakeDevice};

const TICK: Duration = Duration::from_millis(10);

fn config() -> DeviceConfig {
    DeviceConfig::new(48_000, 480)
}

type Output = Box<dyn FnMut(&mut [f32]) + Send>;

fn fill(value: f32) -> Output {
    Box::new(move |buf| buf.fill(value))
}

fn start(device: &mut FakeDevice, value: f32) -> Result<(), AudioError> {
    device.start(fill(value), Box::new(|_| {}))
}

fn refused(result: Result<(), AudioError>) -> bool {
    matches!(result, Err(AudioError::Device(message)) if message == "device already started")
}

#[test]
fn a_second_start_on_a_tick_boundary_is_refused() -> Result<(), AudioError> {
    let mut device = FakeDevice::new(config());
    start(&mut device, 1.0)?;
    device.advance(TICK);
    assert!(refused(start(&mut device, 1.0)));
    device.advance(TICK);
    assert_eq!(device.frames_played(), 2 * 480);
    Ok(())
}

#[test]
fn a_second_start_just_after_a_tick_boundary_is_refused() -> Result<(), AudioError> {
    let mut device = FakeDevice::new(config());
    start(&mut device, 1.0)?;
    device.advance(TICK + Duration::from_nanos(1));
    assert!(refused(start(&mut device, 1.0)));
    Ok(())
}

#[test]
fn a_second_start_before_any_tick_is_refused() -> Result<(), AudioError> {
    let mut device = FakeDevice::new(config());
    start(&mut device, 1.0)?;
    assert!(refused(start(&mut device, 1.0)));
    Ok(())
}

#[test]
fn a_start_refused_for_its_config_leaves_the_device_startable() -> Result<(), AudioError> {
    let mut device = FakeDevice::new(DeviceConfig::new(48_000, 0));
    assert!(matches!(
        start(&mut device, 1.0),
        Err(AudioError::InvalidConfig(_))
    ));
    assert!(matches!(
        start(&mut device, 1.0),
        Err(AudioError::InvalidConfig(_))
    ));
    Ok(())
}

#[test]
fn output_started_at_clock_zero_holds_the_ended_ticks() -> Result<(), AudioError> {
    let mut device = FakeDevice::new(config()).with_recording();
    start(&mut device, 1.0)?;
    device.advance(2 * TICK);
    assert_eq!(device.output().len(), 2 * 480);
    assert_eq!(device.frames_played(), 2 * 480);
    Ok(())
}

#[test]
fn output_started_late_leaves_out_the_tick_in_progress() -> Result<(), AudioError> {
    let mut device = FakeDevice::new(config()).with_recording();
    device.advance(Duration::from_millis(15));
    start(&mut device, 1.0)?;
    device.advance(Duration::from_millis(10));
    assert_eq!(device.frames_played(), 0);
    assert!(device.output().is_empty());
    device.advance(Duration::from_millis(5));
    assert_eq!(device.frames_played(), 480);
    assert_eq!(device.output().len(), 480);
    Ok(())
}

#[test]
fn output_started_exactly_on_a_tick_boundary_matches_frames_played() -> Result<(), AudioError> {
    let mut device = FakeDevice::new(config()).with_recording();
    device.advance(2 * TICK);
    start(&mut device, 1.0)?;
    device.advance(Duration::ZERO);
    assert!(device.output().is_empty());
    assert_eq!(device.frames_played(), 0);
    device.advance(TICK);
    assert_eq!(device.output().len(), 480);
    assert_eq!(device.frames_played(), 480);
    device.advance(TICK - Duration::from_nanos(1));
    assert_eq!(device.output().len(), 480);
    assert_eq!(device.frames_played(), 480);
    Ok(())
}

#[test]
fn output_started_late_never_exceeds_what_was_recorded() -> Result<(), AudioError> {
    let mut device = FakeDevice::new(config()).with_recording();
    device.advance(Duration::from_secs(5));
    start(&mut device, 1.0)?;
    device.advance(5 * TICK);
    assert_eq!(device.output().len(), device.frames_played() as usize);
    assert_eq!(device.output().len(), 5 * 480);
    Ok(())
}

fn play_one_tick(sample: f32, at: usize) -> Result<(FakeDevice, u64), AudioError> {
    let mut device = FakeDevice::new(config()).with_recording();
    device.start(
        Box::new(move |buf| {
            buf.fill(0.5);
            buf[at] = sample;
        }),
        Box::new(|_| {}),
    )?;
    device.advance(2 * TICK);
    let played = device.frames_played();
    Ok((device, played))
}

#[test]
fn a_nan_sample_counts_as_audio() -> Result<(), AudioError> {
    let (device, played) = play_one_tick(f32::NAN, 7)?;
    assert_eq!(played, 2 * 480);
    assert!(device.output()[7].is_nan());
    assert_eq!(device.output()[8], 0.5);
    Ok(())
}

#[test]
fn a_quiet_nan_from_arithmetic_counts_as_audio() -> Result<(), AudioError> {
    let zero = std::hint::black_box(0.0_f32);
    let (device, played) = play_one_tick(zero / zero, 0)?;
    assert_eq!(played, 2 * 480);
    assert!(device.output()[0].is_nan());
    Ok(())
}

#[test]
fn a_negative_nan_counts_as_audio() -> Result<(), AudioError> {
    let (device, played) = play_one_tick(-f32::NAN, 479)?;
    assert_eq!(played, 2 * 480);
    assert!(device.output()[479].is_nan());
    Ok(())
}

#[test]
fn an_unwritten_sample_is_still_padding() -> Result<(), AudioError> {
    let mut device = FakeDevice::new(config()).with_recording();
    device.start(Box::new(|buf| buf[..100].fill(0.5)), Box::new(|_| {}))?;
    device.advance(2 * TICK);
    assert_eq!(device.frames_played(), 2 * 100);
    assert_eq!(device.output()[99], 0.5);
    assert_eq!(device.output()[100], 0.0);
    Ok(())
}
