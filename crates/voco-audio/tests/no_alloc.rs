#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use voco_audio::{
    AudioDevice, AudioEngine, AudioError, DeviceConfig, EngineConfig, InputCallback, OutputCallback,
};

struct CountingAllocator;

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<u64> = const { Cell::new(0) };
}

fn note_allocation() {
    if ARMED.try_with(Cell::get).unwrap_or(false) {
        let _ = COUNT.try_with(|c| c.set(c.get() + 1));
    }
}

// SAFETY: every method forwards to `System` with the caller's arguments
// unchanged, so `System` upholds the `GlobalAlloc` contract; the counting
// only touches const-initialised thread-locals, which never allocate.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note_allocation();
        // SAFETY: the caller's guarantees for `alloc` pass straight through.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note_allocation();
        // SAFETY: the caller's guarantees for `alloc_zeroed` pass straight through.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note_allocation();
        // SAFETY: the caller's guarantees for `realloc` pass straight through.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the caller's guarantees for `dealloc` pass straight through.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn allocations_during(f: impl FnOnce()) -> u64 {
    COUNT.with(|c| c.set(0));
    ARMED.with(|a| a.set(true));
    f();
    ARMED.with(|a| a.set(false));
    COUNT.with(Cell::get)
}

struct HookedDevice {
    config: DeviceConfig,
    callbacks: Option<(OutputCallback, InputCallback)>,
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

const RATES: [u32; 5] = [8_000, 16_000, 44_100, 48_000, 192_000];
const BUFFERS: [usize; 3] = [1, 7, 480];

fn sizes(max: usize) -> [usize; 6] {
    [0, 1, max, max + 1, 5 * max + 7, max]
}

fn signal(n: usize) -> Vec<f32> {
    (0..n).map(|i| (i as f32 * 0.031).sin() * 0.5).collect()
}

fn started(
    rate: u32,
    buffer_frames: usize,
    config: EngineConfig,
) -> Result<(HookedDevice, AudioEngine), AudioError> {
    let mut device = HookedDevice {
        config: DeviceConfig::new(rate, buffer_frames),
        callbacks: None,
    };
    let engine = AudioEngine::start(&mut device, config)?;
    Ok((device, engine))
}

fn callbacks(
    device: &mut HookedDevice,
) -> Result<&mut (OutputCallback, InputCallback), AudioError> {
    device
        .callbacks
        .as_mut()
        .ok_or_else(|| AudioError::Device("not started".into()))
}

fn roomy() -> EngineConfig {
    EngineConfig::default()
        .with_playback_capacity_frames(1 << 20)
        .with_capture_capacity_frames(1 << 20)
        .with_far_end_capacity_frames(1 << 20)
}

#[test]
fn the_input_callback_never_allocates_after_start() -> Result<(), AudioError> {
    for rate in RATES {
        for buffer_frames in BUFFERS {
            let (mut device, mut engine) = started(rate, buffer_frames, roomy())?;
            let (_, input) = callbacks(&mut device)?;
            let samples = signal(5 * buffer_frames + 7);
            let mut sink = [0.0f32; 64];
            for n in sizes(buffer_frames) {
                let count = allocations_during(|| {
                    input(&samples[..n]);
                    while engine.read_capture(&mut sink) > 0 {}
                });
                assert_eq!(count, 0, "rate {rate}, buffer {buffer_frames}, input {n}");
            }
        }
    }
    Ok(())
}

#[test]
fn the_input_callback_never_allocates_into_a_full_queue() -> Result<(), AudioError> {
    for rate in RATES {
        let config = EngineConfig::default().with_capture_capacity_frames(1);
        let (mut device, engine) = started(rate, 480, config)?;
        let (_, input) = callbacks(&mut device)?;
        let samples = signal(5 * 480 + 7);
        for n in sizes(480) {
            let count = allocations_during(|| input(&samples[..n]));
            assert_eq!(count, 0, "rate {rate}, input {n}");
        }
        assert!(engine.capture_dropped() > 0, "rate {rate}");
    }
    Ok(())
}

#[test]
fn the_output_callback_never_allocates_after_start() -> Result<(), AudioError> {
    for rate in RATES {
        for buffer_frames in BUFFERS {
            for config in [roomy(), roomy().with_far_end_capacity_frames(1)] {
                let (mut device, mut engine) = started(rate, buffer_frames, config)?;
                let playback = engine.playback();
                let (output, _) = callbacks(&mut device)?;
                let mut out = vec![0.0f32; 5 * buffer_frames + 7];
                let fill = signal(3 * buffer_frames);
                let mut sink = [0.0f32; 64];
                for fed in [false, true] {
                    for n in sizes(buffer_frames) {
                        if fed {
                            playback.push(&fill);
                        }
                        let count = allocations_during(|| {
                            output(&mut out[..n]);
                            while engine.read_far_end(&mut sink) > 0 {}
                        });
                        assert_eq!(
                            count, 0,
                            "rate {rate}, buffer {buffer_frames}, fed {fed}, output {n}"
                        );
                    }
                }
            }
        }
    }
    Ok(())
}
