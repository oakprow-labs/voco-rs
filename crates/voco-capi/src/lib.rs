//! C ABI over the voco-rs scripted conversation.
//!
//! The safe logic lives in [`session`]; the `extern "C"` surface in `abi` is
//! the only place that touches raw pointers. The matching header is
//! `include/voco.h`. Names are working names and carry no stability promise.

mod abi;
mod session;

pub use abi::*;
