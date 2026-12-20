use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use voco_audio::{AudioError, PlaybackBuffer};

const DEADLINE: Duration = Duration::from_secs(60);

fn value(n: u64) -> f32 {
    n as f32
}

fn push_all(buffer: &PlaybackBuffer, total: u64, accepted_total: &AtomicU64) {
    let mut next = 0u64;
    let started = Instant::now();
    while next < total && started.elapsed() < DEADLINE {
        let n = (total - next).min(37);
        let chunk: Vec<f32> = (next..next + n).map(value).collect();
        let accepted = buffer.push(&chunk);
        accepted_total.fetch_add(accepted as u64, Ordering::SeqCst);
        next += accepted as u64;
        if accepted == 0 {
            thread::yield_now();
        }
    }
}

#[test]
fn threads_hand_over_every_frame_once_and_in_order() -> Result<(), AudioError> {
    const TOTAL: u64 = 200_000;
    let buffer = PlaybackBuffer::new(256)?;
    let accepted = AtomicU64::new(0);
    let mut heard = Vec::new();
    thread::scope(|s| {
        s.spawn(|| push_all(&buffer, TOTAL, &accepted));
        let started = Instant::now();
        let mut out = [0.0f32; 64];
        while (heard.len() as u64) < TOTAL && started.elapsed() < DEADLINE {
            let taken = buffer.render(&mut out);
            heard.extend_from_slice(&out[..taken]);
        }
    });
    assert_eq!(heard.len() as u64, TOTAL);
    assert!(heard.iter().enumerate().all(|(i, v)| *v == value(i as u64)));
    assert_eq!(buffer.played_frames(), TOTAL);
    assert_eq!(accepted.load(Ordering::SeqCst), TOTAL);
    Ok(())
}

#[test]
fn flushing_during_playback_loses_frames_only_through_the_flush_count() -> Result<(), AudioError> {
    const TOTAL: u64 = 200_000;
    let buffer = PlaybackBuffer::new(256)?;
    let accepted = AtomicU64::new(0);
    let pushing_done = AtomicBool::new(false);
    let flushed = AtomicU64::new(0);
    let mut heard = Vec::new();
    thread::scope(|s| {
        s.spawn(|| {
            push_all(&buffer, TOTAL, &accepted);
            pushing_done.store(true, Ordering::SeqCst);
        });
        s.spawn(|| {
            while !pushing_done.load(Ordering::SeqCst) {
                flushed.fetch_add(buffer.flush() as u64, Ordering::SeqCst);
                thread::yield_now();
            }
        });
        let started = Instant::now();
        let mut out = [0.0f32; 48];
        while started.elapsed() < DEADLINE {
            let done = pushing_done.load(Ordering::SeqCst);
            let taken = buffer.render(&mut out);
            heard.extend_from_slice(&out[..taken]);
            if done && taken == 0 {
                break;
            }
        }
    });
    flushed.fetch_add(buffer.flush() as u64, Ordering::SeqCst);
    assert!(heard.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(buffer.played_frames(), heard.len() as u64);
    assert_eq!(
        accepted.load(Ordering::SeqCst),
        heard.len() as u64 + flushed.load(Ordering::SeqCst)
    );
    assert!(buffer.is_empty());
    Ok(())
}

#[test]
fn a_flush_racing_a_render_as_large_as_the_buffer_keeps_played_and_dropped_exact()
-> Result<(), AudioError> {
    const TOTAL: u64 = 100_000;
    const CAPACITY: usize = 64;
    let buffer = PlaybackBuffer::new(CAPACITY)?;
    let accepted = AtomicU64::new(0);
    let pushing_done = AtomicBool::new(false);
    let flushed = AtomicU64::new(0);
    thread::scope(|s| {
        s.spawn(|| {
            push_all(&buffer, TOTAL, &accepted);
            pushing_done.store(true, Ordering::SeqCst);
        });
        s.spawn(|| {
            while !pushing_done.load(Ordering::SeqCst) {
                flushed.fetch_add(buffer.flush() as u64, Ordering::SeqCst);
            }
        });
        let started = Instant::now();
        let mut out = [0.0f32; CAPACITY];
        while started.elapsed() < DEADLINE {
            let done = pushing_done.load(Ordering::SeqCst);
            if buffer.render(&mut out) == 0 && done {
                break;
            }
        }
    });
    flushed.fetch_add(buffer.flush() as u64, Ordering::SeqCst);
    assert_eq!(
        accepted.load(Ordering::SeqCst),
        buffer.played_frames() + flushed.load(Ordering::SeqCst)
    );
    assert!(buffer.is_empty());
    Ok(())
}

#[test]
fn render_keeps_going_while_the_control_side_hammers_the_buffer() -> Result<(), AudioError> {
    const RENDERS: usize = 50_000;
    let buffer = PlaybackBuffer::new(128)?;
    let stop = AtomicBool::new(false);
    let completed = thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    buffer.push(&[1.0; 16]);
                    buffer.pause();
                    buffer.resume();
                    let _ = (buffer.len(), buffer.free(), buffer.is_paused());
                    let _ = (buffer.played_frames(), buffer.underruns());
                    buffer.flush();
                }
            });
        }
        let started = Instant::now();
        let mut out = [0.0f32; 32];
        let mut completed = 0;
        while completed < RENDERS && started.elapsed() < DEADLINE {
            buffer.render(&mut out);
            completed += 1;
        }
        stop.store(true, Ordering::Relaxed);
        completed
    });
    assert_eq!(completed, RENDERS);
    Ok(())
}

struct StopOnDrop<'a>(&'a AtomicBool);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[test]
fn len_and_free_stay_within_capacity_while_both_ends_move() -> Result<(), AudioError> {
    const CAPACITY: usize = 4;
    const RUN: Duration = Duration::from_secs(3);
    let buffer = PlaybackBuffer::new(CAPACITY)?;
    let stop = AtomicBool::new(false);
    let worst = thread::scope(|s| {
        s.spawn(|| {
            while !stop.load(Ordering::Relaxed) {
                buffer.push(&[1.0]);
            }
        });
        s.spawn(|| {
            let mut out = [0.0f32; 1];
            while !stop.load(Ordering::Relaxed) {
                buffer.render(&mut out);
            }
        });
        let _stop = StopOnDrop(&stop);
        let started = Instant::now();
        let mut worst = 0;
        while started.elapsed() < RUN {
            let len = buffer.len();
            worst = worst.max(len);
            if len > CAPACITY {
                break;
            }
            let _ = buffer.free();
        }
        worst
    });
    assert!(worst <= CAPACITY, "len read {worst} > capacity {CAPACITY}");
    Ok(())
}
