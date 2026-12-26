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

    /// Builds the stream that mixes the channels of this input into one for `input`.
    fn build_input(
        &self,
        requested_frames: usize,
        mut input: InputCallback,
        on_error: impl FnMut(Error) + Send + 'static,
    ) -> Result<Stream, AudioError> {
        let channels = self.channels;
        let mut scratch = vec![0.0_f32; CHUNK_FRAMES];
        self.device
            .build_input_stream(
                self.stream_config(requested_frames),
                move |data: &[f32], _: &InputCallbackInfo| {
                    for chunk in data.chunks(CHUNK_FRAMES * channels) {
                        let mono = &mut scratch[..chunk.len() / channels];
                        downmix(chunk, channels, mono);
                        input(mono);
                    }
                },
                on_error,
                None,
            )
            .map_err(|e| device_error("build input stream", e))
    }
}

/// Default input and output devices through `cpal`. Experimental, not yet
/// validated on hardware.
///
/// The two can be separate devices, each with a clock of its own. An echo
/// canceller then does not work well enough; use one device for both, or
/// headphones.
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
        input: InputCallback,
    ) -> Result<(), AudioError> {
        if self.streams.is_some() {
            return Err(AudioError::Device("device already started".into()));
        }
        let out_channels = self.output.channels;
        let mut out_scratch = vec![0.0_f32; CHUNK_FRAMES];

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
        let input_stream =
            self.input
                .build_input(self.config.buffer_frames, input, self.count_errors())?;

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

/// One microphone through `cpal`, at the microphone's own rate and without a speaker.
/// Experimental, not yet validated on hardware.
///
/// [`CpalDevice`] runs a microphone at the rate of the speaker, for a conversation. This is for
/// programs that only listen.
pub struct CpalInput {
    input: Side,
    stream: Option<Stream>,
}

impl CpalInput {
    /// The names of the microphones, the system's default first and each name once.
    ///
    /// Fails with [`AudioError::Device`] when the system does not list its devices.
    pub fn names() -> Result<Vec<String>, AudioError> {
        let mut names: Vec<String> = Vec::new();
        for (name, _) in Self::devices()? {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        Ok(names)
    }

    /// Opens the first microphone of this name. Nothing is heard before [`start`](Self::start).
    ///
    /// Fails with [`AudioError::Device`] when there is none or it cannot be opened.
    pub fn open(name: &str) -> Result<Self, AudioError> {
        let (_, device) = Self::devices()?
            .into_iter()
            .find(|(other, _)| other == name)
            .ok_or_else(|| AudioError::Device(format!("no microphone named {name}")))?;
        let config = device
            .default_input_config()
            .map_err(|e| device_error("input config", e))?;
        Ok(Self {
            input: Side::new("input", device, &config, config.sample_rate())?,
            stream: None,
        })
    }

    /// Samples per second that [`start`](Self::start) delivers.
    pub fn sample_rate(&self) -> u32 {
        self.input.config.sample_rate
    }

    /// Channels of the microphone, which are averaged into one.
    pub fn channels(&self) -> usize {
        self.input.channels
    }

    /// Calls `input` with mono samples until this value is dropped. The calls stop without an
    /// error if the microphone is unplugged, or on macOS if another program changes its rate.
    ///
    /// Fails with [`AudioError::Device`] when the microphone does not start or runs already.
    /// macOS does not count missing permission as a failure: it delivers zeros.
    pub fn start(&mut self, input: InputCallback) -> Result<(), AudioError> {
        if self.stream.is_some() {
            return Err(AudioError::Device("microphone already started".into()));
        }
        let stream = self.input.build_input(0, input, |_| {})?;
        stream
            .play()
            .map_err(|e| device_error("start input stream", e))?;
        self.stream = Some(stream);
        Ok(())
    }

    /// Every device that can record, the default first, with its name. One without a readable name
    /// is left out.
    fn devices() -> Result<Vec<(String, Device)>, AudioError> {
        let host = cpal::default_host();
        let inputs = host
            .input_devices()
            .map_err(|e| device_error("list of input devices", e))?;
        Ok(host
            .default_input_device()
            .filter(DeviceTrait::supports_input)
            .into_iter()
            .chain(inputs)
            .filter_map(|device| {
                let name = device.description().ok()?.name().to_owned();
                Some((name, device))
            })
            .collect())
    }
}
