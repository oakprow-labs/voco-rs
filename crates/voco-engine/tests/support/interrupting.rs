//! What the tests of interruptions share: scripted stages, and what is in a request to the middle.
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use futures::StreamExt;
use futures::stream::BoxStream;
use voco_core::{
    AudioFrame, Error, EventStream, History, HistoryEntry, MidInput, MidOutput, SttEvent, TextKind,
    TtsOutput, TurnId,
};

use super::*;

pub type Words = Vec<(u64, Result<SttEvent, Error>)>;

/// Gives `early` from now on and `late` once the audio has closed.
pub fn words(
    audio: BoxStream<'static, AudioFrame>,
    early: Words,
    late: Words,
) -> EventStream<SttEvent> {
    let early = timed(async { TurnId(0) }, early);
    let late = timed(drained(audio), late).map(|event| {
        event.map(|mut event| {
            event.seq += 100;
            event
        })
    });
    early.chain(late).boxed()
}

/// Answers every request with "Hello there. Bye." after `delay` ms, and gives what it was sent.
pub fn answering(delay: u64) -> (Arc<FakeMid>, Receiver<Vec<MidInput>>) {
    let (sender, requests) = channel();
    let mid = mid(move |_, input| {
        let sender = sender.clone();
        let asked = async move {
            let events: Vec<_> = input.collect().await;
            let turn = events[0].turn_id;
            _ = sender.send(events.into_iter().map(|event| event.kind).collect());
            turn
        };
        let reply = [delta("Hello there. "), delta("Bye."), done()];
        timed(
            asked,
            reply.into_iter().zip([delay, 50, 10]).map(swap).collect(),
        )
    });
    (mid, requests)
}

fn swap<E>((event, delay): (MidOutput, u64)) -> (u64, Result<MidOutput, E>) {
    (delay, Ok(event))
}

/// How loud the voice is in its run number `run`.
pub fn loudness(run: usize) -> f32 {
    0.2 + run as f32 / 10.0
}

/// Speaks phrase number `phrase` of run number `run` as `length(run, phrase)` samples, 80 ms
/// after it arrives.
pub fn speaking(
    length: impl Fn(usize, usize) -> usize + Copy + Send + Sync + 'static,
) -> Arc<FakeTts> {
    tts(move |run, input| {
        voice(input, 80, 0, RATE)
            .enumerate()
            .map(move |(phrase, event)| {
                event.map(|mut event| {
                    if let TtsOutput::Audio { frame, .. } = &mut event.kind {
                        frame.samples = vec![loudness(run); length(run, phrase)];
                    }
                    event
                })
            })
            .boxed()
    })
}

pub fn text(text: &str) -> MidInput {
    MidInput::UserText {
        kind: TextKind::Final,
        text: text.into(),
        speculative: false,
    }
}

pub fn history(entries: &[HistoryEntry]) -> MidInput {
    let mut history = History::new();
    entries
        .iter()
        .cloned()
        .for_each(|entry| history.push(entry));
    MidInput::History(history)
}

pub fn user(text: &str) -> HistoryEntry {
    HistoryEntry::user(text)
}

pub fn cut_off(text: &str) -> HistoryEntry {
    HistoryEntry::interrupted_agent(text)
}
