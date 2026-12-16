//! C ABI over the voco-rs scripted conversation.
//!
//! The safe session logic lives in the `voco-ffi` crate; the `extern "C"`
//! surface in `abi` is the only place that touches raw pointers. The matching
//! header is `include/voco.h`. Names are working names and carry no stability
//! promise.

mod abi;

pub use abi::*;
