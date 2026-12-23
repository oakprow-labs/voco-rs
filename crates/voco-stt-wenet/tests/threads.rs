#![cfg(target_os = "linux")]
#![allow(clippy::expect_used)]

//! Counts the threads the real model computes on. It needs the model files, as `real_model.rs`
//! does, and a process of its own, since `rten` can start threads for other tests too.

use std::fs;
use std::num::NonZeroUsize;
use std::thread;
use std::time::{Duration, Instant};

use voco_stt_wenet::{WenetOptions, WenetStt};

/// The threads of `rten` in this process.
fn threads() -> usize {
    let tasks = fs::read_dir("/proc/self/task").expect("the threads");
    tasks
        .filter_map(|task| fs::read_to_string(task.ok()?.path().join("comm")).ok())
        .filter(|name| name.starts_with("rten-"))
        .count()
}

#[test]
fn the_model_computes_on_the_threads_asked_for() {
    let Some(dir) = std::env::var_os("VOCO_STT_WENET_DIR") else {
        eprintln!("skipped: set VOCO_STT_WENET_DIR to the directory of the model files to run");
        return;
    };
    let three = NonZeroUsize::new(3).expect("not zero");
    let _stt = WenetStt::load(dir, WenetOptions::default().with_threads(three)).expect("the model");
    let start = Instant::now();
    while threads() < 3 && start.elapsed() < Duration::from_secs(10) {
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(threads(), 3);
}
