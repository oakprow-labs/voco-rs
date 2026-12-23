use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::Duration;

use futures::stream::BoxStream;
use futures::{Stream, StreamExt};
use voco_core::{CancelToken, Error, Event, TextRange, TtsInput, TtsOutput, TurnId};

use crate::engine::Engine;
use crate::phrase::Phrase;
use crate::speeches::Speeches;

#[cfg(test)]
mod tests;

/// Outputs made ahead of the caller, at most 80 ms of audio each.
const OUTPUTS_AHEAD: usize = 4;
/// Reading of the input stops once this much text waits to be spoken, in bytes.
const TEXT_AHEAD: usize = 64 * 1024;
/// How often a waiting thread looks at the cancel token, which cannot wake it.
pub(crate) const TOKEN_CHECK: Duration = Duration::from_millis(5);

type Output = Result<Event<TtsOutput>, Error>;

/// What the caller's stream and the run's speech thread share.
pub(crate) struct Shared {
    token: CancelToken,
    stopped: AtomicBool,
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    waker: Option<Waker>,
    inputs: VecDeque<Event<TtsInput>>,
    /// Bytes of text in `inputs`; a flush counts as one.
    waiting: usize,
    input_ended: bool,
    outputs: VecDeque<Output>,
    finished: bool,
}

/// Wakes the caller's task, without the lock: a waker may run code of the caller's.
fn wake(mut state: MutexGuard<'_, State>) {
    let waker = state.waker.take();
    drop(state);
    if let Some(waker) = waker {
        waker.wake();
    }
}

fn cost(input: &TtsInput) -> usize {
    match input {
        TtsInput::Text { delta } => delta.len().max(1),
        _ => 1,
    }
}

impl Shared {
    fn new(token: CancelToken) -> Self {
        Self {
            token,
            stopped: AtomicBool::new(false),
            state: Mutex::default(),
            changed: Condvar::new(),
        }
    }

    /// Whether nobody wants the rest of the run any more.
    pub(crate) fn is_over(&self) -> bool {
        self.stopped.load(Ordering::Acquire) || self.token.is_cancelled()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn watch(&self, cx: &Context<'_>) {
        let old = self.state().waker.replace(cx.waker().clone());
        drop(old);
    }

    fn has_room(&self) -> bool {
        self.state().waiting < TEXT_AHEAD
    }

    fn add_input(&self, event: Event<TtsInput>) {
        let mut state = self.state();
        state.waiting += cost(&event.kind);
        state.inputs.push_back(event);
        self.changed.notify_all();
    }

    fn end_input(&self) {
        self.state().input_ended = true;
        self.changed.notify_all();
    }

    /// Ends the run and drops all that is queued.
    fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        let mut state = self.state();
        state.inputs.clear();
        state.outputs.clear();
        let waker = state.waker.take();
        self.changed.notify_all();
        drop(state);
        drop(waker);
    }

    fn finish(&self, last: Option<Error>) {
        let mut state = self.state();
        state.outputs.extend(last.map(Err));
        state.finished = true;
        wake(state);
    }

    /// Blocks the speech thread until `ready` gives a value.
    fn wait<T>(&self, mut ready: impl FnMut(&mut State) -> Option<T>) -> Result<T, Error> {
        let mut state = self.state();
        loop {
            if self.is_over() {
                return Err(Error::Cancelled);
            }
            if let Some(value) = ready(&mut state) {
                wake(state);
                return Ok(value);
            }
            let woken = self.changed.wait_timeout(state, TOKEN_CHECK);
            state = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// The next input, or `None` once all of it has been taken.
    fn next_input(&self) -> Result<Option<Event<TtsInput>>, Error> {
        self.wait(|state| match state.inputs.pop_front() {
            Some(event) => {
                state.waiting -= cost(&event.kind);
                Some(Some(event))
            }
            None => state.input_ended.then_some(None),
        })
    }

    fn send(&self, output: Event<TtsOutput>) -> Result<(), Error> {
        let mut output = Some(Ok(output));
        self.wait(|state| {
            (state.outputs.len() < OUTPUTS_AHEAD).then(|| state.outputs.extend(output.take()))
        })
    }
}

/// The run as the caller sees it.
///
/// Polling reads the input, so a cancel in it takes effect at the next poll even while the
/// model computes; the speech thread does the rest.
pub(crate) struct Run {
    shared: Arc<Shared>,
    input: Option<BoxStream<'static, Event<TtsInput>>>,
    /// `None` once its thread has been started, by the first poll.
    speaker: Option<Speaker>,
}

impl Run {
    pub(crate) fn new(
        engine: Arc<dyn Engine>,
        speeches: Arc<Speeches>,
        input: BoxStream<'static, Event<TtsInput>>,
        token: CancelToken,
    ) -> Self {
        let shared = Arc::new(Shared::new(token));
        Self {
            speaker: Some(Speaker {
                engine,
                speeches,
                shared: Arc::clone(&shared),
            }),
            shared,
            input: Some(input),
        }
    }

    /// Reads what input is ready and fits. Returns `false` on a cancel.
    fn read_input(&mut self, cx: &mut Context<'_>) -> bool {
        while let Some(input) = &mut self.input
            && self.shared.has_room()
        {
            match input.poll_next_unpin(cx) {
                Poll::Pending => break,
                Poll::Ready(None) => {
                    self.input = None;
                    self.shared.end_input();
                }
                Poll::Ready(Some(event)) => match event.kind {
                    TtsInput::Cancel { .. } => return false,
                    TtsInput::Text { .. } | TtsInput::Flush => self.shared.add_input(event),
                    _ => {}
                },
            }
        }
        true
    }

    fn start(&mut self) {
        let Some(speaker) = self.speaker.take() else {
            return;
        };
        let thread = thread::Builder::new().name("phonon".into());
        if let Err(e) = thread.spawn(move || speaker.run()) {
            let text = format!("cannot start the speech thread: {e}");
            self.shared.finish(Some(Error::Backend(text)));
        }
    }
}

impl Stream for Run {
    type Item = Output;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Output>> {
        // Set first, so that whatever the speech thread does from here on brings another poll.
        self.shared.watch(cx);
        if !self.shared.is_over() && self.read_input(cx) {
            self.start();
            let mut state = self.shared.state();
            if let Some(output) = state.outputs.pop_front() {
                self.shared.changed.notify_all();
                return Poll::Ready(Some(output));
            }
            if !state.finished {
                return Poll::Pending;
            }
        }
        self.input = None;
        self.shared.stop();
        Poll::Ready(None)
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.shared.stop();
    }
}

/// The run's speech thread.
///
/// Each run has its own, so a cancelled run waits here for its model to stop while the caller
/// and the next run go on.
struct Speaker {
    engine: Arc<dyn Engine>,
    speeches: Arc<Speeches>,
    shared: Arc<Shared>,
}

/// How far a turn has come.
struct Turn {
    id: TurnId,
    seq: u64,
    /// Bytes of its text so far.
    text: usize,
}

impl Turn {
    fn new(id: TurnId) -> Self {
        Self {
            id,
            seq: 0,
            text: 0,
        }
    }

    fn event(&mut self, output: TtsOutput) -> Event<TtsOutput> {
        self.seq += 1;
        Event::new(self.id, self.seq - 1, output)
    }

    fn range(&mut self, text: &str) -> TextRange {
        let start = self.text;
        self.text += text.len();
        start..self.text
    }
}

impl Speaker {
    fn run(self) {
        let _finish = FinishOnPanic(&self.shared);
        self.shared.finish(match self.speak_all() {
            Err(Error::Cancelled) | Ok(()) => None,
            Err(error) => Some(error),
        });
    }

    fn speak_all(&self) -> Result<(), Error> {
        let mut turn = Turn::new(TurnId(0));
        while let Some(event) = self.shared.next_input()? {
            if event.turn_id != turn.id {
                turn = Turn::new(event.turn_id);
            }
            match event.kind {
                TtsInput::Text { delta } => self.speak(&mut turn, &delta)?,
                _ => self.shared.send(turn.event(TtsOutput::Done))?,
            }
        }
        Ok(())
    }

    fn speak(&self, turn: &mut Turn, text: &str) -> Result<(), Error> {
        let mut phrase = Phrase::new(turn.range(text));
        if !text.chars().any(char::is_alphanumeric) {
            return Ok(());
        }
        let _computing = self.speeches.admit(&self.shared)?;
        for chunk in self.engine.speak(text)? {
            for output in phrase.push(&chunk?) {
                self.shared.send(turn.event(output))?;
            }
            if self.shared.is_over() {
                return Err(Error::Cancelled);
            }
        }
        phrase
            .finish()
            .map_or(Ok(()), |end| self.shared.send(turn.event(end)))
    }
}

/// Ends the run with an error if the model panics, so that its caller does not wait for ever.
struct FinishOnPanic<'a>(&'a Shared);

impl Drop for FinishOnPanic<'_> {
    fn drop(&mut self) {
        if thread::panicking() {
            let text = "the speech thread panicked".into();
            self.0.finish(Some(Error::Backend(text)));
        }
    }
}
