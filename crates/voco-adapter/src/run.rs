use std::collections::VecDeque;
use std::future::{Future, pending};
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use futures::channel::mpsc::{
    Receiver, Sender, UnboundedReceiver, UnboundedSender, channel, unbounded,
};
use futures::stream::BoxStream;
use futures::{FutureExt, SinkExt, StreamExt, select_biased};
use tokio::io::AsyncWriteExt;
use tokio::process::Child;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, sleep_until, timeout, timeout_at};
use voco_core::{CancelToken, Capabilities, Error, Event, EventStream, TurnId};
use voco_wire::MAX_LINE_BYTES;

use crate::launch::{BoxWriter, Launch};
use crate::options::AdapterOptions;
use crate::wire::{self, Decode, Incoming, Reader};

const CANCEL_POLL: Duration = Duration::from_millis(5);

/// Messages read from the child and not yet taken by the stream. The channel
/// holds one more per sender and the reader one more in hand, so at most
/// six frames wait: 60 ms of the sample TTS's 10 ms frames.
/// [`READ_AHEAD_BYTES`] bounds their size.
const READ_AHEAD: usize = 4;

/// Decoded bytes read from the child and not yet taken by the stream at which
/// the reader stops. It reads on while they are under the cap, so the message
/// that reaches or passes it, however large, is the last one read. Six 100 ms
/// frames at 48 kHz are about 113 KiB, so only a child that sends far larger
/// messages meets it.
const READ_AHEAD_BYTES: usize = 1024 * 1024;

/// Bytes of input lines a TTS run reads ahead while a write to the child is
/// in flight. One default Linux pipe's worth (pipe(7)), so a stalled child
/// holds the producer at most two pipes ahead; per-token deltas of about 60
/// bytes a line at 100 tokens a second take over ten seconds to fill it, so
/// a child that is only slow never makes the producer wait.
const QUEUE_CAP: usize = 64 * 1024;

/// Reading ahead goes on while the queue is under the cap, so the item that
/// reaches or passes it is the last one read.
fn read_ahead_open(queued_bytes: usize) -> bool {
    queued_bytes < QUEUE_CAP
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mark {
    Plain,
    Flush,
    Cancel,
}

/// The text of a `text` line that is over [`MAX_LINE_BYTES`], kept so the
/// line can be sent as several when the child limits its lines.
pub(crate) struct LongText {
    pub(crate) turn: TurnId,
    pub(crate) seq: u64,
    pub(crate) delta: String,
}

pub(crate) struct Outgoing {
    pub(crate) line: String,
    pub(crate) samples: Option<Vec<f32>>,
    pub(crate) turn: Option<TurnId>,
    pub(crate) mark: Mark,
    pub(crate) long_text: Option<LongText>,
    /// The message type of a line that cannot be split, so a child that
    /// limits its lines is told of an over-long one by the parent's error.
    pub(crate) unsplittable: Option<&'static str>,
}

impl Outgoing {
    fn bytes(&self) -> usize {
        self.line.len() + 1 + self.samples.as_ref().map_or(0, |s| s.len() * 4)
    }
}

fn failure(message: impl std::fmt::Display) -> Error {
    Error::Backend(format!("adapter: {message}"))
}

pub(crate) struct Connection {
    reader: Reader,
    writer: BoxWriter,
    child: Option<Child>,
    line_limited: bool,
}

impl Connection {
    pub(crate) async fn close(self, grace: Duration) {
        let Self {
            reader,
            writer,
            child,
            ..
        } = self;
        drop(writer);
        drop(reader);
        reap(child, grace).await;
    }
}

async fn reap(child: Option<Child>, grace: Duration) {
    if let Some(mut child) = child
        && timeout(grace, child.wait()).await.is_err()
    {
        let _ = child.kill().await;
    }
}

pub(crate) async fn connect<T: Decode>(
    launcher: &dyn Launch,
    options: &AdapterOptions,
) -> Result<(Connection, Capabilities), Error> {
    connect_unless::<T>(launcher, options, pending())
        .await
        .and_then(|connected| connected.ok_or_else(|| failure("the connection was cancelled")))
}

/// Connects as [`connect`] does, unless `cancelled` resolves first. A
/// connection cut off half way is dropped at once, its child killed, with no
/// `cancel` line: the child has not finished its handshake.
async fn connect_unless<T: Decode>(
    launcher: &dyn Launch,
    options: &AdapterOptions,
    cancelled: impl Future<Output = ()>,
) -> Result<Option<(Connection, Capabilities)>, Error> {
    let mut cancelled = pin!(cancelled.fuse());
    let channel = select_biased! {
        () = cancelled.as_mut() => return Ok(None),
        channel = launcher.launch().fuse() => channel?,
    };
    let mut connection = Connection {
        reader: Reader::new(channel.reader).framed(channel.boundaries),
        writer: channel.writer,
        child: channel.child,
        line_limited: channel.line_limited,
    };
    let shaken = select_biased! {
        () = cancelled.as_mut() => None,
        shaken = handshake::<T>(&mut connection, options.reply_timeout).fuse() => Some(shaken),
    };
    match shaken {
        None => {
            tokio::spawn(connection.close(Duration::ZERO));
            Ok(None)
        }
        Some(Ok(capabilities)) => Ok(Some((connection, capabilities))),
        Some(Err(message)) => {
            connection.close(options.exit_grace).await;
            Err(failure(message))
        }
    }
}

/// A reply that arrives exactly at the deadline has timed out.
fn deadline_reached(now: Instant, deadline: Instant) -> bool {
    now >= deadline
}

async fn handshake<T: Decode>(
    connection: &mut Connection,
    reply_timeout: Duration,
) -> Result<Capabilities, String> {
    let deadline = Instant::now().checked_add(reply_timeout);
    let timed_out = || format!("timed out after {reply_timeout:?} waiting for the child's hello");
    let sent = async {
        write(&mut connection.writer, &wire::hello(T::ROLE), None).await?;
        connection.reader.next::<T>().await
    };
    let reply = match deadline {
        Some(deadline) => timeout_at(deadline, sent).await.map_err(|_| timed_out())?,
        None => sent.await,
    };
    if deadline.is_some_and(|deadline| deadline_reached(Instant::now(), deadline)) {
        return Err(timed_out());
    }
    match reply? {
        None => Err("the child closed its output during the handshake".into()),
        Some(Incoming::Hello { role, capabilities }) if role == T::ROLE.name() => Ok(capabilities),
        Some(Incoming::Hello { role, .. }) => Err(format!(
            "hello for role {role}, expected role {}",
            T::ROLE.name()
        )),
        Some(Incoming::ChildError(message)) => Err(format!("child error: {message}")),
        Some(Incoming::Event(_)) => Err("the child sent an event before its hello".into()),
    }
}

async fn write(writer: &mut BoxWriter, line: &str, samples: Option<&[f32]>) -> Result<(), String> {
    let mut bytes = Vec::with_capacity(line.len() + 1 + samples.map_or(0, |s| s.len() * 4));
    bytes.extend_from_slice(line.as_bytes());
    bytes.push(b'\n');
    if let Some(samples) = samples {
        bytes.extend(wire::samples_to_bytes(samples));
    }
    writer
        .write_all(&bytes)
        .await
        .and(writer.flush().await)
        .map_err(|e| format!("writing to the child: {e}"))
}

type Message<T> = Result<Option<Incoming<T>>, String>;

/// A message and when it was read off the child, which is what the reply
/// timeout judges: the stream may take it much later.
type Arrival<T> = (Instant, Message<T>);

enum Note {
    TooLong(String),
    Flushed,
    Ended,
    Cancelled,
    WriteFailed,
}

async fn cancelled(cancel: &CancelToken) {
    while !cancel.is_cancelled() {
        sleep(CANCEL_POLL).await;
    }
}

struct Writer {
    writer: BoxWriter,
    input: BoxStream<'static, Outgoing>,
    look_ahead: bool,
    queued: VecDeque<Outgoing>,
    queued_bytes: usize,
    input_done: bool,
    cancel: CancelToken,
    notes: UnboundedSender<Note>,
}

impl Writer {
    async fn next_input(&mut self) -> Option<Outgoing> {
        match self.queued.pop_front() {
            Some(out) => {
                self.queued_bytes -= out.bytes();
                Some(out)
            }
            None if self.input_done => None,
            None => self.input.next().await,
        }
    }

    /// Writes one message while watching the token and, with `look_ahead`,
    /// the input until the queue reaches [`QUEUE_CAP`]. Returns `None` if a
    /// cancel cut the write off.
    async fn write_watched(
        &mut self,
        line: &str,
        samples: Option<&[f32]>,
    ) -> Option<Result<(), String>> {
        let Self {
            writer,
            input,
            look_ahead,
            queued,
            queued_bytes,
            input_done,
            cancel,
            notes,
        } = self;
        let mut written = pin!(write(writer, line, samples).fuse());
        loop {
            let watch = *look_ahead && !*input_done && read_ahead_open(*queued_bytes);
            let ahead = async {
                if watch {
                    input.next().await
                } else {
                    pending().await
                }
            };
            select_biased! {
                () = cancelled(cancel).fuse() => return None,
                result = written.as_mut() => return Some(result),
                item = ahead.fuse() => match item {
                    Some(next) if next.mark == Mark::Cancel => {
                        let _ = notes.unbounded_send(Note::Cancelled);
                        return None;
                    }
                    Some(next) => {
                        *queued_bytes += next.bytes();
                        queued.push_back(next);
                    }
                    None => *input_done = true,
                },
            }
        }
    }
}

/// Returns `true` if a cancel cut off a write half way, so the child never
/// got the cancel line and should be killed at once. With `look_ahead`, the
/// input is read while a write is in flight, so a `Mark::Cancel` behind a
/// blocked write cuts it off like the token; once [`QUEUE_CAP`] bytes are
/// queued, it waits for the write like the rest of the input.
async fn write_loop(
    writer: BoxWriter,
    input: BoxStream<'static, Outgoing>,
    look_ahead: bool,
    split_text: bool,
    cancel: CancelToken,
    notes: UnboundedSender<Note>,
) -> bool {
    let mut state = Writer {
        writer,
        input,
        look_ahead,
        queued: VecDeque::new(),
        queued_bytes: 0,
        input_done: false,
        cancel: cancel.clone(),
        notes,
    };
    let mut cut_off = false;
    let mut last_turn = None;
    let mut ended = false;
    loop {
        let item = {
            let next = async {
                if ended {
                    pending().await
                } else {
                    state.next_input().await
                }
            };
            select_biased! {
                () = cancelled(&cancel).fuse() => None,
                item = next.fuse() => Some(item),
            }
        };
        let Some(item) = item else {
            let _ = write(&mut state.writer, &wire::cancel(last_turn), None).await;
            break;
        };
        let Some(out) = item else {
            ended = true;
            let _ = state.notes.unbounded_send(Note::Ended);
            if write(&mut state.writer, &wire::end(), None).await.is_err() {
                break;
            }
            continue;
        };
        if let Some(kind) = out.unsplittable
            && split_text
            && out.line.len() > MAX_LINE_BYTES
        {
            let message = format!(
                "a {kind} message of {} bytes is over the limit of {MAX_LINE_BYTES} bytes a child reads",
                out.line.len()
            );
            let _ = state.notes.unbounded_send(Note::TooLong(message));
            break;
        }
        last_turn = out.turn.or(last_turn);
        let note = match out.mark {
            Mark::Plain => None,
            Mark::Flush => Some(Note::Flushed),
            Mark::Cancel => Some(Note::Cancelled),
        };
        if let Some(note) = note {
            let _ = state.notes.unbounded_send(note);
        }
        let split = out
            .long_text
            .as_ref()
            .filter(|_| split_text)
            .map(|long| wire::text_lines(long.turn, long.seq, &long.delta, MAX_LINE_BYTES));
        let lines = split.as_deref().unwrap_or(std::slice::from_ref(&out.line));
        let mut result = Some(Ok(()));
        for line in lines {
            result = state.write_watched(line, out.samples.as_deref()).await;
            if !matches!(result, Some(Ok(()))) {
                break;
            }
        }
        let Some(written) = result else {
            cut_off = true;
            break;
        };
        if written.is_err() {
            if out.mark != Mark::Cancel {
                let _ = state.notes.unbounded_send(Note::WriteFailed);
            }
            break;
        }
        if out.mark == Mark::Cancel {
            break;
        }
    }
    let _ = state.writer.shutdown().await;
    cut_off
}

/// Stops reading while the channel is full or [`READ_AHEAD_BYTES`] are held,
/// so a child that writes faster than the stream is polled fills its pipe and
/// blocks. `taken` gives the size of each event the stream has taken, and ends
/// when the run does.
async fn read_loop<T: Decode>(
    mut reader: Reader,
    mut messages: Sender<Arrival<T>>,
    mut taken: UnboundedReceiver<usize>,
) {
    let mut held = 0;
    loop {
        loop {
            let bytes = if held >= READ_AHEAD_BYTES {
                taken.next().await
            } else if let Some(bytes) = taken.next().now_or_never() {
                bytes
            } else {
                break;
            };
            match bytes {
                Some(bytes) => held -= bytes,
                None => return,
            }
        }
        let message = reader.next::<T>().await;
        if let Ok(Some(Incoming::Event(event))) = &message {
            held += event.kind.bytes();
        }
        let last = !matches!(message, Ok(Some(_)));
        let arrival = (Instant::now(), message);
        if messages.send(arrival).await.is_err() || last {
            return;
        }
    }
}

struct Running<T> {
    messages: Receiver<Arrival<T>>,
    taken: UnboundedSender<usize>,
    notes: UnboundedReceiver<Note>,
    cancel: CancelToken,
    options: AdapterOptions,
    writer: Option<JoinHandle<bool>>,
    reader: Option<JoinHandle<()>>,
    child: Option<Child>,
    ended: bool,
    write_failed: bool,
    open_flushes: usize,
    /// When the current wait on the child began.
    since: Instant,
}

enum State<T> {
    Starting {
        launcher: Arc<dyn Launch>,
        options: AdapterOptions,
        input: BoxStream<'static, Outgoing>,
        look_ahead: bool,
        cancel: CancelToken,
    },
    Running(Box<Running<T>>),
    Finished,
}

pub(crate) fn run<T: Decode>(
    launcher: Arc<dyn Launch>,
    options: AdapterOptions,
    input: BoxStream<'static, Outgoing>,
    look_ahead: bool,
    cancel: CancelToken,
) -> EventStream<T> {
    let state = State::Starting {
        launcher,
        options,
        input,
        look_ahead,
        cancel,
    };
    futures::stream::unfold(state, |state| async move {
        let (item, next) = step(state).await;
        item.map(|item| (item, next))
    })
    .boxed()
}

async fn step<T: Decode>(state: State<T>) -> (Option<Result<Event<T>, Error>>, State<T>) {
    let mut running = match state {
        State::Starting {
            launcher,
            options,
            input,
            look_ahead,
            cancel,
        } => match start(&*launcher, options, input, look_ahead, cancel).await {
            Ok(Some(running)) => Box::new(running),
            Ok(None) => return (None, State::Finished),
            Err(error) => return (Some(Err(error)), State::Finished),
        },
        State::Running(running) => running,
        State::Finished => return (None, State::Finished),
    };
    let item = running.next().await;
    let next = if matches!(item, Some(Ok(_))) {
        State::Running(running)
    } else {
        State::Finished
    };
    (item, next)
}

async fn start<T: Decode>(
    launcher: &dyn Launch,
    options: AdapterOptions,
    input: BoxStream<'static, Outgoing>,
    look_ahead: bool,
    cancel: CancelToken,
) -> Result<Option<Running<T>>, Error> {
    if cancel.is_cancelled() {
        return Ok(None);
    }
    let Some((connection, _)) = connect_unless::<T>(launcher, &options, cancelled(&cancel)).await?
    else {
        return Ok(None);
    };
    let (note_sender, notes) = unbounded();
    let (message_sender, messages) = channel(READ_AHEAD);
    let (taken, taken_receiver) = unbounded();
    let writer = tokio::spawn(write_loop(
        connection.writer,
        input,
        look_ahead,
        connection.line_limited,
        cancel.clone(),
        note_sender,
    ));
    let reader = tokio::spawn(read_loop(connection.reader, message_sender, taken_receiver));
    Ok(Some(Running {
        messages,
        taken,
        notes,
        cancel,
        options,
        writer: Some(writer),
        reader: Some(reader),
        child: connection.child,
        ended: false,
        write_failed: false,
        open_flushes: 0,
        since: Instant::now(),
    }))
}

impl<T: Decode> Running<T> {
    /// `None` while the child may stay quiet, and also when the timeout is
    /// too long to add to the clock, which then means no deadline.
    fn deadline(&self) -> Option<Instant> {
        self.waiting()
            .then(|| self.since.checked_add(self.options.reply_timeout))
            .flatten()
    }

    fn waiting(&self) -> bool {
        self.ended || self.write_failed || self.open_flushes > 0
    }

    async fn next(&mut self) -> Option<Result<Event<T>, Error>> {
        self.since = Instant::now();
        loop {
            if self.cancel.is_cancelled() {
                self.stop_after_cancel();
                return None;
            }
            let deadline = self.deadline();
            let expired = async {
                match deadline {
                    Some(deadline) => sleep_until(deadline).await,
                    None => pending().await,
                }
            };
            let arrival = select_biased! {
                note = self.notes.next() => match note {
                    Some(Note::Flushed) => {
                        self.start_waiting();
                        self.open_flushes += 1;
                        continue;
                    }
                    Some(Note::Ended) => {
                        self.start_waiting();
                        self.ended = true;
                        continue;
                    }
                    Some(Note::TooLong(message)) => return self.fail(message).await,
                    Some(Note::WriteFailed) => {
                        self.start_waiting();
                        self.write_failed = true;
                        continue;
                    }
                    Some(Note::Cancelled) => {
                        self.stop_after_cancel();
                        return None;
                    }
                    None => continue,
                },
                arrival = self.messages.next() => arrival,
                () = expired.fuse() => return self.fail(self.timed_out()).await,
                () = sleep(CANCEL_POLL).fuse() => continue,
            };
            let (arrived, message) = match arrival {
                Some((arrived, message)) => (arrived, Some(message)),
                None => (Instant::now(), None),
            };
            let late = deadline.is_some_and(|deadline| deadline_reached(arrived, deadline));
            match message {
                Some(Ok(Some(Incoming::Event(event)))) => {
                    let _ = self.taken.unbounded_send(event.kind.bytes());
                    if late {
                        return self.fail(self.timed_out()).await;
                    }
                    if event.kind.is_done() {
                        self.open_flushes = self.open_flushes.saturating_sub(1);
                    }
                    return Some(Ok(event));
                }
                Some(Ok(Some(Incoming::ChildError(message)))) => {
                    return self.fail(format!("child error: {message}")).await;
                }
                Some(Ok(Some(Incoming::Hello { .. }))) => {
                    return self.fail("the child sent a second hello".into()).await;
                }
                Some(Ok(None)) if self.ended => {
                    self.close().await;
                    return None;
                }
                Some(Ok(None)) | None => {
                    return self
                        .fail("the child closed its output before the end of the run".into())
                        .await;
                }
                Some(Err(message)) => return self.fail(message).await,
            }
        }
    }

    fn start_waiting(&mut self) {
        if !self.waiting() {
            self.since = Instant::now();
        }
    }

    fn timed_out(&self) -> String {
        format!(
            "timed out after {:?} waiting for the child",
            self.options.reply_timeout
        )
    }

    async fn fail(&mut self, message: String) -> Option<Result<Event<T>, Error>> {
        self.close().await;
        Some(Err(failure(message)))
    }

    async fn close(&mut self) {
        if let Some(writer) = self.writer.take() {
            writer.abort();
            let _ = writer.await;
        }
        if let Some(reader) = self.reader.take() {
            reader.abort();
            let _ = reader.await;
        }
        reap(self.child.take(), self.options.exit_grace).await;
    }

    fn stop_after_cancel(&mut self) {
        let writer = self.writer.take();
        let reader = self.reader.take();
        let child = self.child.take();
        let grace = self.options.exit_grace;
        tokio::spawn(async move {
            let cut_off = match writer {
                Some(mut writer) => match timeout(grace, &mut writer).await {
                    Ok(written) => written.unwrap_or(false),
                    Err(_) => {
                        writer.abort();
                        true
                    }
                },
                None => false,
            };
            if let Some(reader) = reader {
                reader.abort();
            }
            reap(child, if cut_off { Duration::ZERO } else { grace }).await;
        });
    }
}

impl<T> Drop for Running<T> {
    fn drop(&mut self) {
        if let Some(writer) = self.writer.take() {
            writer.abort();
        }
        if let Some(reader) = self.reader.take() {
            reader.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NANO: Duration = Duration::from_nanos(1);

    fn deadline() -> Instant {
        Instant::now() + Duration::from_secs(1)
    }

    #[test]
    fn reading_ahead_goes_on_one_byte_under_the_cap() {
        assert!(read_ahead_open(QUEUE_CAP - 1));
    }

    #[test]
    fn reading_ahead_stops_exactly_at_the_cap() {
        assert!(!read_ahead_open(QUEUE_CAP));
    }

    #[test]
    fn reading_ahead_stops_one_byte_over_the_cap() {
        assert!(!read_ahead_open(QUEUE_CAP + 1));
    }

    #[test]
    fn a_reply_just_under_the_deadline_is_in_time() {
        let deadline = deadline();
        assert!(!deadline_reached(deadline - NANO, deadline));
    }

    #[test]
    fn a_reply_exactly_at_the_deadline_has_timed_out() {
        let deadline = deadline();
        assert!(deadline_reached(deadline, deadline));
    }

    #[test]
    fn a_reply_just_over_the_deadline_has_timed_out() {
        let deadline = deadline();
        assert!(deadline_reached(deadline + NANO, deadline));
    }
}
