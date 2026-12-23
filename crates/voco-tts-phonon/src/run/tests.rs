use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use futures::channel::mpsc::{UnboundedSender, unbounded};
use futures::{FutureExt, StreamExt, stream};
use voco_core::{
    CancelToken, Capabilities, Error, Event, EventStream, HeardTextTracker, PlayedUpTo, TextRange,
    Tts, TtsInput, TtsOutput, TurnId,
};

use crate::PhononTts;
use crate::engine::{Engine, Speech};

/// Longer than any test needs; only a run that hangs gets here.
const LIMIT: Duration = Duration::from_secs(20);
/// Long enough to see that something does not happen.
const WHILE: Duration = Duration::from_millis(100);

/// Holds up those who pass it until it is opened.
#[derive(Clone, Default)]
struct Gate(Arc<(Mutex<bool>, Condvar)>);

impl Gate {
    fn open(&self) {
        *self.0.0.lock().unwrap() = true;
        self.0.1.notify_all();
    }

    fn pass(&self) {
        let open = self.0.0.lock().unwrap();
        let (_open, waited) = self
            .0
            .1
            .wait_timeout_while(open, LIMIT, |open| !*open)
            .unwrap();
        assert!(!waited.timed_out(), "the gate was never opened");
    }
}

#[derive(Clone)]
enum Step {
    Audio(usize),
    Wait(Gate),
    Fail,
    Panic,
}

#[derive(Default)]
struct Counts {
    said: Mutex<Vec<String>>,
    chunks: AtomicUsize,
    computing: AtomicUsize,
}

impl Counts {
    fn said(&self) -> Vec<String> {
        self.said.lock().unwrap().clone()
    }

    fn chunks(&self) -> usize {
        self.chunks.load(Ordering::SeqCst)
    }

    fn computing(&self) -> usize {
        self.computing.load(Ordering::SeqCst)
    }
}

/// Speaks 100 ms of audio per text, unless told otherwise.
#[derive(Default)]
struct Fake {
    steps: HashMap<&'static str, Vec<Step>>,
    stop: HashMap<&'static str, Gate>,
    counts: Arc<Counts>,
}

impl Fake {
    fn saying(mut self, text: &'static str, steps: impl Into<Vec<Step>>) -> Self {
        self.steps.insert(text, steps.into());
        self
    }

    /// The speech of `text` stops only once `gate` is open.
    fn stopping(mut self, text: &'static str, gate: &Gate) -> Self {
        self.stop.insert(text, gate.clone());
        self
    }

    fn tts(self) -> (PhononTts, Arc<Counts>) {
        let counts = Arc::clone(&self.counts);
        (PhononTts::with_engine(self), counts)
    }
}

struct FakeSpeech {
    steps: std::vec::IntoIter<Step>,
    stop: Option<Gate>,
    counts: Arc<Counts>,
}

impl Engine for Fake {
    fn speak(&self, text: &str) -> Result<Speech, Error> {
        self.counts.said.lock().unwrap().push(text.into());
        self.counts.computing.fetch_add(1, Ordering::SeqCst);
        let steps = self.steps.get(text).cloned();
        Ok(Box::new(FakeSpeech {
            steps: steps.unwrap_or(vec![Step::Audio(2400)]).into_iter(),
            stop: self.stop.get(text).cloned(),
            counts: Arc::clone(&self.counts),
        }))
    }
}

impl Iterator for FakeSpeech {
    type Item = Result<Vec<f32>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            match self.steps.next()? {
                Step::Audio(len) => {
                    self.counts.chunks.fetch_add(1, Ordering::SeqCst);
                    return Some(Ok(vec![0.5; len]));
                }
                Step::Wait(gate) => gate.pass(),
                Step::Fail => return Some(Err(Error::Backend("no voice".into()))),
                Step::Panic => panic!("the fake speech panics, as asked"),
            }
        }
    }
}

impl Drop for FakeSpeech {
    fn drop(&mut self) {
        if let Some(stop) = &self.stop {
            stop.pass();
        }
        self.counts.computing.fetch_sub(1, Ordering::SeqCst);
    }
}

fn text(turn: u64, delta: &str) -> Event<TtsInput> {
    let delta = delta.into();
    Event::new(TurnId(turn), 0, TtsInput::Text { delta })
}

fn flush(turn: u64) -> Event<TtsInput> {
    Event::new(TurnId(turn), 0, TtsInput::Flush)
}

fn cancel(turn: u64) -> Event<TtsInput> {
    let turn_id = TurnId(turn);
    Event::new(turn_id, 0, TtsInput::Cancel { turn_id })
}

/// A run whose input stays open, with the sender for it and its token.
struct Open {
    input: UnboundedSender<Event<TtsInput>>,
    token: CancelToken,
    run: EventStream<TtsOutput>,
}

fn open(tts: &PhononTts, first: impl IntoIterator<Item = Event<TtsInput>>) -> Open {
    let (input, receiver) = unbounded();
    for event in first {
        input.unbounded_send(event).unwrap();
    }
    let token = CancelToken::new();
    let run = tts.run(receiver.boxed(), token.clone());
    Open { input, token, run }
}

/// Waits for the run's next item without relying on being woken.
fn next(run: &mut EventStream<TtsOutput>) -> Option<Result<Event<TtsOutput>, Error>> {
    let since = Instant::now();
    loop {
        if let Some(item) = run.next().now_or_never() {
            return item;
        }
        assert!(since.elapsed() < LIMIT, "the run hangs");
        thread::sleep(Duration::from_millis(1));
    }
}

fn wait_until(what: &str, mut true_now: impl FnMut() -> bool) {
    let since = Instant::now();
    while !true_now() {
        assert!(since.elapsed() < LIMIT, "waited too long until {what}");
        thread::sleep(Duration::from_millis(1));
    }
}

/// Collects a run on a thread that sleeps until it is woken.
fn collect(run: EventStream<TtsOutput>) -> Vec<Result<Event<TtsOutput>, Error>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || sender.send(futures::executor::block_on_stream(run).collect()));
    receiver.recv_timeout(LIMIT).expect("the run hangs")
}

#[derive(Debug, PartialEq)]
enum Said {
    Audio(usize, TextRange),
    Done,
}

/// Turn, number and content of an output.
type Told = (u64, u64, Said);

fn told(item: Result<Event<TtsOutput>, Error>) -> Told {
    let event = item.unwrap();
    let said = match event.kind {
        TtsOutput::Audio {
            frame,
            covers_text_range,
        } => Said::Audio(frame.samples.len(), covers_text_range),
        TtsOutput::Done => Said::Done,
        other => panic!("{other:?}"),
    };
    (event.turn_id.0, event.seq, said)
}

fn speak(tts: &PhononTts, input: Vec<Event<TtsInput>>) -> Vec<Told> {
    let run = tts.run(stream::iter(input).boxed(), CancelToken::new());
    collect(run).into_iter().map(told).collect()
}

#[test]
fn it_takes_text_and_speaks_at_24_khz() {
    let expected = Capabilities::default()
        .takes_text(true)
        .emits_audio(true)
        .sample_rates(vec![24_000]);
    assert_eq!(Fake::default().tts().0.capabilities(), expected);
}

#[test]
fn a_flushed_phrase_is_spoken_and_done() {
    let (tts, _) = Fake::default().tts();
    let expected = [
        (7, 0, Said::Audio(1920, 0..0)),
        (7, 1, Said::Audio(240, 0..0)),
        (7, 2, Said::Audio(240, 0..3)),
        (7, 3, Said::Done),
    ];
    assert_eq!(speak(&tts, vec![text(7, "Hi."), flush(7)]), expected);
}

#[test]
fn input_that_ends_without_a_flush_is_still_spoken() {
    let (tts, _) = Fake::default().saying("Hi.", [Step::Audio(9)]).tts();
    let expected = [(0, 0, Said::Audio(9, 0..3))];
    assert_eq!(speak(&tts, vec![text(0, "Hi.")]), expected);
    assert_eq!(speak(&tts, vec![]), []);
}

#[test]
fn ranges_count_the_bytes_of_the_whole_turn() {
    let (tts, counts) = Fake::default()
        .saying("Olá.", [Step::Audio(9)])
        .saying(" 5 €.", [Step::Audio(9)])
        .tts();
    let said = speak(&tts, vec![text(0, "Olá."), text(0, " 5 €."), flush(0)]);
    let expected = [
        (0, 0, Said::Audio(9, 0..5)),
        (0, 1, Said::Audio(9, 5..12)),
        (0, 2, Said::Done),
    ];
    assert_eq!(said, expected);
    assert_eq!(counts.said(), ["Olá.", " 5 €."]);
}

#[test]
fn text_with_nothing_to_say_is_silent_but_counts_in_the_ranges() {
    let (tts, counts) = Fake::default().saying("Yes.", [Step::Audio(9)]).tts();
    let silent = ["", " \n", "\u{1F600}", "..."];
    let mut input: Vec<_> = silent.into_iter().map(|delta| text(0, delta)).collect();
    input.extend([text(0, "Yes."), flush(0)]);
    let expected = [(0, 0, Said::Audio(9, 9..13)), (0, 1, Said::Done)];
    assert_eq!(speak(&tts, input), expected);
    assert_eq!(counts.said(), ["Yes."]);
}

#[test]
fn a_speech_without_audio_is_silent_and_its_text_counts_with_the_next_phrase() {
    let (tts, counts) = Fake::default()
        .saying("One.", [Step::Audio(9)])
        .saying("Hm.", [])
        .saying("Two.", [Step::Audio(9)])
        .tts();
    let said = ["One.", "Hm.", "Two.", "Hm."];
    let mut input: Vec<_> = said.into_iter().map(|delta| text(0, delta)).collect();
    input.push(flush(0));
    let expected = [
        (0, 0, Said::Audio(9, 0..4)),
        (0, 1, Said::Audio(9, 7..11)),
        (0, 2, Said::Done),
    ];
    assert_eq!(speak(&tts, input), expected);
    assert_eq!(counts.said(), said);
}

#[test]
fn every_flush_is_answered() {
    let (tts, _) = Fake::default().tts();
    let expected = [(0, 0, Said::Done), (0, 1, Said::Done)];
    assert_eq!(speak(&tts, vec![flush(0), flush(0)]), expected);
}

#[test]
fn a_new_turn_starts_its_numbers_and_ranges_again() {
    let (tts, _) = Fake::default()
        .saying("One.", [Step::Audio(9)])
        .saying("Two!!", [Step::Audio(9)])
        .tts();
    let input = vec![text(3, "One."), flush(3), text(4, "Two!!"), flush(4)];
    let expected = [
        (3, 0, Said::Audio(9, 0..4)),
        (3, 1, Said::Done),
        (4, 0, Said::Audio(9, 0..5)),
        (4, 1, Said::Done),
    ];
    assert_eq!(speak(&tts, input), expected);
}

#[test]
fn a_phrase_cut_off_was_not_heard() {
    let (tts, _) = Fake::default().tts();
    let (one, two) = ("One.", " Two.");
    let mut heard = HeardTextTracker::new();
    heard.push_text(one);
    heard.push_text(two);
    for (_, _, said) in speak(&tts, vec![text(0, one), text(0, two)]) {
        if let Said::Audio(len, range) = said {
            heard.push_audio(len, range).unwrap();
        }
    }
    let ends = [(2399, ""), (2400, one), (4799, one), (4800, "One. Two.")];
    for (played, text) in ends {
        assert_eq!(heard.heard_text(PlayedUpTo(played)), text, "{played}");
    }
}

#[test]
fn a_failing_engine_ends_the_run_with_its_error() {
    let (tts, counts) = Fake::default()
        .saying("Bad.", [Step::Audio(300), Step::Fail, Step::Audio(300)])
        .tts();
    let input = vec![text(0, "Bad."), text(0, "Next."), flush(0)];
    let mut said = collect(tts.run(stream::iter(input).boxed(), CancelToken::new()));
    let error = said.pop().unwrap().unwrap_err();
    assert_eq!(error, Error::Backend("no voice".into()));
    let said: Vec<_> = said.into_iter().map(told).collect();
    assert_eq!(said, [(0, 0, Said::Audio(60, 0..0))]);
    assert_eq!(counts.said(), ["Bad."]);
}

#[test]
fn a_panicking_engine_ends_the_run_with_an_error() {
    let (tts, counts) = Fake::default().saying("Bad.", [Step::Panic]).tts();
    let input = stream::iter([text(0, "Bad.")]).boxed();
    let said = collect(tts.run(input, CancelToken::new()));
    let expected = Error::Backend("the speech thread panicked".into());
    assert_eq!(said, [Err(expected)]);
    assert_eq!(counts.computing(), 0);
}

#[test]
fn a_run_cancelled_before_its_first_poll_says_nothing() {
    let (tts, counts) = Fake::default().tts();
    let mut open = open(&tts, [text(0, "Hi.")]);
    open.token.cancel();
    assert_eq!(open.run.next().now_or_never(), Some(None));
    assert_eq!(counts.said(), [""; 0]);
}

/// Ends a run in each of the ways there are, and gives what is left of it.
const ENDINGS: [fn(Open) -> Option<Open>; 3] = [
    |open| {
        open.token.cancel();
        Some(open)
    },
    |open| {
        open.input.unbounded_send(cancel(0)).unwrap();
        Some(open)
    },
    |open| {
        drop(open);
        None
    },
];

#[test]
fn a_cancel_ends_the_run_at_once_and_the_next_does_not_wait_for_it() {
    for end in ENDINGS {
        let gate = Gate::default();
        let long = vec![Step::Audio(2400); 50];
        let fake = Fake::default().saying("Long.", long);
        let (tts, counts) = fake.stopping("Long.", &gate).tts();
        let mut old = open(&tts, [text(0, "Long."), text(0, "Never."), flush(0)]);
        assert_eq!(told(next(&mut old.run).unwrap()).1, 0);

        let left = end(old);
        if let Some(mut old) = left {
            assert_eq!(old.run.next().now_or_never(), Some(None));
            assert_eq!(old.run.next().now_or_never(), Some(None));
            assert!(old.input.is_closed(), "the old run keeps its input");
        }
        assert_eq!(speak(&tts, vec![text(1, "Hi."), flush(1)]).len(), 4);
        assert_eq!(counts.computing(), 1, "the old speech has not stopped yet");

        gate.open();
        wait_until("the old speech stops", || counts.computing() == 0);
        assert_eq!(counts.said(), ["Long.", "Hi."]);
    }
}

#[test]
fn a_cancel_stops_a_speech_whose_audio_nobody_takes() {
    let (tts, counts) = Fake::default()
        .saying("Long.", vec![Step::Audio(2400); 50])
        .tts();
    let mut open = open(&tts, [text(0, "Long.")]);
    next(&mut open.run);
    open.token.cancel();
    wait_until("the speech stops", || counts.computing() == 0);
    assert!(counts.chunks() < 50);
}

#[test]
fn a_cancel_stops_a_speech_that_gives_no_audio() {
    let gate = Gate::default();
    let mut steps = vec![Step::Audio(0); 50];
    steps.insert(1, Step::Wait(gate.clone()));
    let (tts, counts) = Fake::default().saying("Long.", steps).tts();
    let mut open = open(&tts, [text(0, "Long.")]);
    assert!(open.run.next().now_or_never().is_none());
    wait_until("the speech has begun", || counts.chunks() == 1);
    open.token.cancel();
    gate.open();
    wait_until("the speech stops", || counts.computing() == 0);
    assert_eq!(counts.chunks(), 2);
}

#[test]
fn a_cancel_wakes_a_caller_that_waits() {
    let (tts, _) = Fake::default().tts();
    let Open { input, token, run } = open(&tts, []);
    let waiting = thread::spawn(move || collect(run));
    thread::sleep(WHILE);
    assert!(!waiting.is_finished());
    let cancelled = Instant::now();
    token.cancel();
    assert_eq!(waiting.join().unwrap(), []);
    // 200 times the pause between two looks at the token, for a busy machine.
    assert!(cancelled.elapsed() < Duration::from_secs(1));
    drop(input);
}

#[test]
fn a_slow_caller_holds_up_the_engine() {
    let chunks = 50;
    let (tts, counts) = Fake::default()
        .saying("Long.", vec![Step::Audio(1920); chunks])
        .tts();
    let mut open = open(&tts, [text(0, "Long."), flush(0)]);
    next(&mut open.run);
    // One taken, four queued and one in hand.
    wait_until("the queue is full", || counts.chunks() == 6);
    thread::sleep(WHILE);
    assert_eq!(counts.chunks(), 6);

    let mut seq = 0;
    loop {
        let (_, number, said) = told(next(&mut open.run).unwrap());
        seq += 1;
        assert_eq!(number, seq);
        if said == Said::Done {
            break;
        }
    }
    assert_eq!(counts.chunks(), chunks);
    assert_eq!(seq as usize, chunks + 1);
}

#[test]
fn text_is_read_ahead_only_up_to_a_limit() {
    // Empty texts count too, or an endless run of them would be read for ever.
    for (delta, limit) in [(" ".repeat(1024), 64), (String::new(), 64 * 1024)] {
        let gate = Gate::default();
        let (tts, _) = Fake::default()
            .saying("Wait.", [Step::Wait(gate.clone())])
            .tts();
        let read = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&read);
        let more = stream::repeat_with(move || {
            counter.fetch_add(1, Ordering::SeqCst);
            text(0, &delta)
        });
        let input = stream::iter([text(0, "Wait.")]).chain(more.take(2 * limit));
        let mut run = tts.run(input.boxed(), CancelToken::new());
        let since = Instant::now();
        while since.elapsed() < WHILE {
            assert!(run.next().now_or_never().is_none());
        }
        assert_eq!(read.load(Ordering::SeqCst), limit);
        gate.open();
    }
}

#[test]
fn a_turn_may_be_longer_than_what_is_read_ahead() {
    let (tts, _) = Fake::default().saying("Hi.", [Step::Audio(9)]).tts();
    let kib = " ".repeat(1024);
    let mut input: Vec<_> = (0..200).map(|_| text(0, &kib)).collect();
    input.push(text(0, "Hi."));
    let start = 200 * 1024;
    let expected = [(0, 0, Said::Audio(9, start..start + 3))];
    assert_eq!(speak(&tts, input), expected);
}

#[test]
fn old_speeches_stay_few_however_often_the_agent_is_interrupted() {
    let gate = Gate::default();
    let long = vec![Step::Audio(2400); 50];
    let fake = Fake::default().saying("Long.", long);
    let (tts, counts) = fake.stopping("Long.", &gate).tts();
    for already in 0..3 {
        assert_eq!(counts.computing(), already);
        let mut open = open(&tts, [text(0, "Long.")]);
        assert!(next(&mut open.run).is_some());
    }
    for _ in 0..20 {
        let mut open = open(&tts, [text(0, "Long.")]);
        assert!(open.run.next().now_or_never().is_none());
        thread::sleep(Duration::from_millis(2));
    }
    let mut last = open(&tts, [text(0, "Hi."), flush(0)]);
    assert!(last.run.next().now_or_never().is_none());
    thread::sleep(WHILE);
    assert!(last.run.next().now_or_never().is_none());
    assert_eq!(counts.said().len(), 3);
    assert_eq!(counts.computing(), 3);

    gate.open();
    assert_eq!(told(next(&mut last.run).unwrap()).1, 0);
    wait_until("the old speeches stop", || counts.computing() <= 1);
    assert_eq!(counts.said().len(), 4);
}

#[test]
fn live_runs_speak_side_by_side() {
    let (tts, counts) = Fake::default()
        .saying("Long.", vec![Step::Audio(2400); 50])
        .tts();
    let mut runs: Vec<_> = (0..6).map(|_| open(&tts, [text(0, "Long.")])).collect();
    for open in &mut runs {
        assert!(next(&mut open.run).is_some());
    }
    assert_eq!(counts.computing(), 6);
}
