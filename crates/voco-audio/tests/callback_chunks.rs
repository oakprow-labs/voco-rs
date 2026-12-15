use voco_audio::{
    AudioDevice, AudioEngine, AudioError, CAPTURE_SAMPLE_RATE, DeviceConfig, EngineConfig,
    InputCallback, OutputCallback, Resampler,
};

const DEVICE_RATES: [u32; 9] = [
    8_000, 11_025, 16_000, 22_050, 32_000, 44_100, 48_000, 96_000, 192_000,
];

struct HookedDevice {
    config: DeviceConfig,
    callbacks: Option<(OutputCallback, InputCallback)>,
}

impl HookedDevice {
    fn new(sample_rate: u32, buffer_frames: usize) -> Self {
        Self {
            config: DeviceConfig::new(sample_rate, buffer_frames),
            callbacks: None,
        }
    }

    fn callbacks(&mut self) -> Result<&mut (OutputCallback, InputCallback), AudioError> {
        self.callbacks
            .as_mut()
            .ok_or_else(|| AudioError::Device("not started".into()))
    }

    fn input(&mut self, samples: &[f32]) -> Result<(), AudioError> {
        (self.callbacks()?.1)(samples);
        Ok(())
    }

    fn output(&mut self, out: &mut [f32]) -> Result<(), AudioError> {
        (self.callbacks()?.0)(out);
        Ok(())
    }
}

impl AudioDevice for HookedDevice {
    fn config(&self) -> DeviceConfig {
        self.config
    }

    fn start(&mut self, output: OutputCallback, input: InputCallback) -> Result<(), AudioError> {
        self.callbacks = Some((output, input));
        Ok(())
    }
}

fn signal(start: usize, n: usize) -> Vec<f32> {
    (start..start + n)
        .map(|i| (i as f32 * 0.013).sin() * 0.7 + (i as f32 * 0.29).cos() * 0.2)
        .collect()
}

fn sizes_around(max: usize) -> Vec<usize> {
    vec![
        0,
        1,
        max,
        max + 1,
        max.saturating_sub(1),
        3 * max + 7,
        0,
        5 * max,
        2,
        max + 1,
        1,
    ]
}

fn bits(x: &[f32]) -> Vec<u32> {
    x.iter().map(|v| v.to_bits()).collect()
}

fn drain(read: impl FnMut(&mut [f32]) -> usize) -> Vec<f32> {
    let mut read = read;
    let mut all = Vec::new();
    let mut buf = [0.0f32; 1024];
    loop {
        let n = read(&mut buf);
        if n == 0 {
            return all;
        }
        all.extend_from_slice(&buf[..n]);
    }
}

fn big_queues() -> EngineConfig {
    EngineConfig::default()
        .with_capture_capacity_frames(1 << 20)
        .with_far_end_capacity_frames(1 << 20)
}

fn capture_through_engine(
    rate: u32,
    buffer_frames: usize,
    sizes: &[usize],
) -> Result<(Vec<f32>, Vec<f32>), AudioError> {
    let mut device = HookedDevice::new(rate, buffer_frames);
    let mut engine = AudioEngine::start(&mut device, big_queues())?;
    let mut fed = Vec::new();
    let mut captured = Vec::new();
    for &n in sizes {
        let samples = signal(fed.len(), n);
        device.input(&samples)?;
        fed.extend_from_slice(&samples);
        captured.extend(drain(|out| engine.read_capture(out)));
    }
    assert_eq!(engine.capture_dropped(), 0);
    let mut reference = Resampler::new(rate, CAPTURE_SAMPLE_RATE)?;
    Ok((captured, reference.process(&fed)?))
}

#[test]
fn capture_is_bit_identical_to_one_resampler_call_for_every_callback_size() -> Result<(), AudioError>
{
    for rate in DEVICE_RATES {
        let (captured, expected) = capture_through_engine(rate, 480, &sizes_around(480))?;
        assert!(!expected.is_empty());
        assert_eq!(bits(&captured), bits(&expected), "device rate {rate}");
    }
    Ok(())
}

#[test]
fn a_buffer_smaller_than_the_filter_splits_callbacks_mid_filter() -> Result<(), AudioError> {
    for rate in DEVICE_RATES {
        for buffer_frames in [1, 7, 47, 48, 49] {
            let mut sizes = sizes_around(buffer_frames);
            sizes.extend(1..=60);
            let (captured, expected) = capture_through_engine(rate, buffer_frames, &sizes)?;
            assert_eq!(
                bits(&captured),
                bits(&expected),
                "device rate {rate}, buffer {buffer_frames}"
            );
        }
    }
    Ok(())
}

#[test]
fn an_empty_callback_adds_nothing() -> Result<(), AudioError> {
    let mut device = HookedDevice::new(48_000, 480);
    let mut engine = AudioEngine::start(&mut device, big_queues())?;
    device.input(&[])?;
    assert!(drain(|out| engine.read_capture(out)).is_empty());
    assert_eq!(engine.capture_dropped(), 0);
    let (with_empties, expected) = capture_through_engine(48_000, 480, &[480, 0, 0, 480, 0])?;
    assert_eq!(bits(&with_empties), bits(&expected));
    Ok(())
}

#[test]
fn an_oversized_callback_into_a_full_queue_drops_the_same_frames_as_before()
-> Result<(), AudioError> {
    let mut device = HookedDevice::new(48_000, 480);
    let config = EngineConfig::default().with_capture_capacity_frames(100);
    let mut engine = AudioEngine::start(&mut device, config)?;
    let samples = signal(0, 10 * 480);
    device.input(&samples)?;
    let expected = Resampler::new(48_000, CAPTURE_SAMPLE_RATE)?.process(&samples)?;
    let captured = drain(|out| engine.read_capture(out));
    assert_eq!(bits(&captured), bits(&expected[..100]));
    assert_eq!(engine.capture_dropped(), (expected.len() - 100) as u64);
    Ok(())
}

#[test]
fn far_end_is_bit_identical_to_one_resampler_call_for_every_callback_size() -> Result<(), AudioError>
{
    for rate in DEVICE_RATES {
        for buffer_frames in [1, 7, 480] {
            let mut device = HookedDevice::new(rate, buffer_frames);
            let mut engine = AudioEngine::start(&mut device, big_queues())?;
            let playback = engine.playback();
            let mut rendered = Vec::new();
            let mut far = Vec::new();
            for (i, n) in sizes_around(buffer_frames).into_iter().enumerate() {
                playback.push(&signal(rendered.len(), n / 2 + i % 3));
                let mut out = vec![0.0f32; n];
                device.output(&mut out)?;
                rendered.extend_from_slice(&out);
                far.extend(drain(|o| engine.read_far_end(o)));
            }
            assert_eq!(engine.far_end_dropped(), 0);
            let expected = Resampler::new(rate, CAPTURE_SAMPLE_RATE)?.process(&rendered)?;
            assert_eq!(
                bits(&far),
                bits(&expected),
                "device rate {rate}, buffer {buffer_frames}"
            );
        }
    }
    Ok(())
}
