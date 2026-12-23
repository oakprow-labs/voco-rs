use std::sync::Arc;
use std::thread;
use std::time::Duration;

use futures::StreamExt;
use futures::stream::{self, BoxStream};
use voco_core::{AudioFrame, CancelToken, Error, Event, EventStream, SttEvent, TurnId};

use crate::chunker::Chunk;
use crate::network::{Memory, Network};
use crate::tokens::Tokens;

#[cfg(test)]
mod tests;

/// Events kept for a caller that does not read them; then the run waits.
const EVENTS_AHEAD: usize = 4;
/// How often a waiting run looks whether it is still wanted: a cancel token wakes nobody.
const CHECK: Duration = Duration::from_millis(10);
/// Length of a frame of the model's output.
const FRAME_MS: u64 = 40;

type Output = Result<Event<SttEvent>, Error>;

/// Transcribes the utterance in `audio` on a thread of its own.
pub(crate) fn start(
    network: Arc<dyn Network>,
    tokens: Arc<Tokens>,
    audio: BoxStream<'static, AudioFrame>,
    cancel: CancelToken,
) -> EventStream<SttEvent> {
    _ = (network, tokens, audio, cancel);
    stream::empty().boxed()
}
