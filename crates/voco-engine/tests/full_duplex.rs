//! The tests of the half-duplex engine once more, on a full-duplex engine whose echo canceller
//! cancels nothing. As long as both ignore the microphone during replies, they behave the same.
// Every file brings its own copy of `support`.
#![allow(clippy::duplicate_mod)]

#[path = "failures.rs"]
mod failures;
#[path = "listening.rs"]
mod listening;
#[path = "memory.rs"]
mod memory;
#[path = "replying.rs"]
mod replying;
#[path = "stopping.rs"]
mod stopping;
