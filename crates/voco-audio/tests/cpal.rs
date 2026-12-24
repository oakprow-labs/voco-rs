#![cfg(feature = "cpal")]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use voco_audio::{AudioDevice, AudioError, CpalDevice, CpalInput};

fn open() -> Result<Option<CpalDevice>, AudioError> {
    match CpalDevice::new() {
        Ok(device) => Ok(Some(device)),
        Err(AudioError::Device(reason)) => {
            println!("skipping: no usable audio device ({reason})");
            Ok(None)
        }
        Err(other) => Err(other),
    }
}

#[test]
fn config_reports_the_device_rate_and_the_default_buffer() {
    let Some(device) = open().expect("opening the default devices") else {
        return;
    };
    let config = device.config();
    assert!(config.sample_rate > 0);
    assert_eq!(config.buffer_frames, 480);
}

#[test]
fn with_buffer_frames_changes_the_reported_buffer() {
    let Some(device) = open().expect("opening the default devices") else {
        return;
    };
    assert_eq!(device.with_buffer_frames(960).config().buffer_frames, 960);
}

#[test]
fn start_delivers_output_and_input_callbacks() {
    let Some(mut device) = open().expect("opening the default devices") else {
        return;
    };
    let rendered = Arc::new(AtomicU64::new(0));
    let captured = Arc::new(AtomicU64::new(0));
    let (r, c) = (rendered.clone(), captured.clone());
    let started = device.start(
        Box::new(move |out| {
            out.fill(0.0);
            r.fetch_add(out.len() as u64, Ordering::Relaxed);
        }),
        Box::new(move |input| {
            c.fetch_add(input.len() as u64, Ordering::Relaxed);
        }),
    );
    if let Err(AudioError::Device(reason)) = started {
        println!("skipping: the device would not start ({reason})");
        return;
    }
    started.unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(rendered.load(Ordering::Relaxed) > 0);
    assert!(captured.load(Ordering::Relaxed) > 0);
}

#[test]
fn a_second_start_is_a_device_error() {
    let Some(mut device) = open().expect("opening the default devices") else {
        return;
    };
    let first = device.start(Box::new(|out| out.fill(0.0)), Box::new(|_| {}));
    if first.is_err() {
        println!("skipping: the device would not start");
        return;
    }
    let second = device.start(Box::new(|out| out.fill(0.0)), Box::new(|_| {}));
    assert!(matches!(second, Err(AudioError::Device(_))));
}

fn microphones() -> Vec<String> {
    CpalInput::names().unwrap_or_else(|reason| {
        println!("skipping: no list of microphones ({reason:?})");
        Vec::new()
    })
}

#[test]
fn each_microphone_is_listed_once() {
    let mut names = microphones();
    let count = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), count);
}

#[test]
fn an_unknown_microphone_is_a_device_error_that_names_it() {
    match CpalInput::open("no such microphone") {
        Err(AudioError::Device(reason)) => assert!(reason.contains("no such microphone")),
        Err(other) => panic!("expected a device error, got {other:?}"),
        Ok(_) => panic!("opened a microphone that does not exist"),
    }
}

#[test]
fn a_microphone_delivers_sound_at_its_own_rate_and_starts_only_once() {
    // Without a sound card ALSA still lists devices that make up zeros, so ask for the defaults.
    if open().expect("opening the default devices").is_none() {
        return;
    }
    let names = microphones();
    let mut microphone = CpalInput::open(&names[0]).expect("opening the default microphone");
    assert!(microphone.sample_rate() > 0);
    assert!(microphone.channels() > 0);
    let captured = Arc::new(AtomicU64::new(0));
    let c = Arc::clone(&captured);
    let started = microphone.start(Box::new(move |input| {
        c.fetch_add(input.len() as u64, Ordering::Relaxed);
    }));
    if let Err(AudioError::Device(reason)) = started {
        println!("skipping: the microphone would not start ({reason})");
        return;
    }
    started.unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(captured.load(Ordering::Relaxed) > 0);
    let second = microphone.start(Box::new(|_| {}));
    assert!(matches!(second, Err(AudioError::Device(_))));
}
