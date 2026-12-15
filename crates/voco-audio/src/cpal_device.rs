use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    BufferSize, Device, Error, InputCallbackInfo, OutputCallbackInfo, Stream, StreamConfig,
    SupportedBufferSize, SupportedStreamConfig,
};

use crate::adapt::{channel_count, device_error, downmix, fixed_buffer, upmix};
use crate::{AudioDevice, AudioError, DeviceConfig, InputCallback, OutputCallback};

const CHUNK_FRAMES: usize = 4096;

struct Side {
    device: Device,
    config: StreamConfig,
    channels: usize,
    buffer_range: Option<(u32, u32)>,
}

impl Side {
    fn new(
        role: &str,
        device: Device,
        supported: &SupportedStreamConfig,
        sample_rate: u32,
    ) -> Result<Self, AudioError> {
        let channels = channel_count(role, supported.channels())?;
        let buffer_range = match supported.buffer_size() {
            SupportedBufferSize::Range { min, max } => Some((*min, *max)),
            _ => None,
        };
        Ok(Self {
            device,
            config: StreamConfig {
                channels: supported.channels(),
                sample_rate,
                buffer_size: BufferSize::Default,
            },
            channels,
            buffer_range,
        })
    }

    fn stream_config(&self, requested_frames: usize) -> StreamConfig {
        let buffer_size = fixed_buffer(requested_frames, self.buffer_range)
            .map_or(BufferSize::Default, BufferSize::Fixed);
        StreamConfig {
            buffer_size,
            ..self.config
        }
    }
}

/// Default input and output devices through `cpal`. Experimental, not yet
/// validated on hardware.
pub struct CpalDevice {
    output: Side,
    input: Side,
    config: DeviceConfig,
    stream_errors: Arc<AtomicU64>,
    streams: Option<(Stream, Stream)>,
}

impl CpalDevice {
    pub fn new() -> Result<Self, AudioError> {
        let host = cpal::default_host();
        let output = host
            .default_output_device()
            .ok_or_else(|| AudioError::Device("no default output device".into()))?;
        let input = host
            .default_input_device()
            .ok_or_else(|| AudioError::Device("no default input device".into()))?;
        let output_config = output
            .default_output_config()
            .map_err(|e| device_error("default output config", e))?;
        let input_config = input
            .default_input_config()
            .map_err(|e| device_error("default input config", e))?;
        let sample_rate = output_config.sample_rate();
        Ok(Self {
            output: Side::new("output", output, &output_config, sample_rate)?,
            input: Side::new("input", input, &input_config, sample_rate)?,
            config: DeviceConfig::default().with_sample_rate(sample_rate),
            stream_errors: Arc::new(AtomicU64::new(0)),
            streams: None,
        })
    }

    pub fn with_buffer_frames(mut self, buffer_frames: usize) -> Self {
        self.config = self.config.with_buffer_frames(buffer_frames);
        self
    }

    pub fn stream_errors(&self) -> u64 {
        self.stream_errors.load(Ordering::Relaxed)
    }

    fn count_errors(&self) -> impl FnMut(Error) + Send + 'static {
        let errors = Arc::clone(&self.stream_errors);
        move |_| {
            errors.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl AudioDevice for CpalDevice {
    fn config(&self) -> DeviceConfig {
        self.config
    }

    fn start(
        &mut self,
        mut output: OutputCallback,
        mut input: InputCallback,
    ) -> Result<(), AudioError> {
        if self.streams.is_some() {
            return Err(AudioError::Device("device already started".into()));
        }
        let out_channels = self.output.channels;
        let in_channels = self.input.channels;
        let mut out_scratch = vec![0.0_f32; CHUNK_FRAMES];
        let mut in_scratch = vec![0.0_f32; CHUNK_FRAMES];

        let output_stream = self
            .output
            .device
            .build_output_stream(
                self.output.stream_config(self.config.buffer_frames),
                move |data: &mut [f32], _: &OutputCallbackInfo| {
                    for chunk in data.chunks_mut(CHUNK_FRAMES * out_channels) {
                        let mono = &mut out_scratch[..chunk.len() / out_channels];
                        mono.fill(0.0);
                        output(mono);
                        upmix(mono, out_channels, chunk);
                    }
                },
                self.count_errors(),
                None,
            )
            .map_err(|e| device_error("build output stream", e))?;
        let input_stream = self
            .input
            .device
            .build_input_stream(
                self.input.stream_config(self.config.buffer_frames),
                move |data: &[f32], _: &InputCallbackInfo| {
                    for chunk in data.chunks(CHUNK_FRAMES * in_channels) {
                        let mono = &mut in_scratch[..chunk.len() / in_channels];
                        downmix(chunk, in_channels, mono);
                        input(mono);
                    }
                },
                self.count_errors(),
                None,
            )
            .map_err(|e| device_error("build input stream", e))?;

        output_stream
            .play()
            .map_err(|e| device_error("start output stream", e))?;
        input_stream
            .play()
            .map_err(|e| device_error("start input stream", e))?;
        self.streams = Some((output_stream, input_stream));
        Ok(())
    }
}
