use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::time::Instant;

use futures::executor::{block_on, block_on_stream};

use super::*;
use crate::chunker::STEP_SAMPLES;

const TABLE: &str = "<blank> 0\n▁STUFF 1\nED 2\n▁IT 3\n";
const LIMIT: Duration = Duration::from_secs(20);

/// Gives chunk `n` the tokens in `script[n]`, or none beyond its end, after calling `on_chunk`.
struct Fake {
    script: Vec<Vec<usize>>,
    chunks: AtomicUsize,
    on_chunk: Box<dyn Fn(usize) -> Result<(), Error> + Send + Sync>,
}

impl Fake {
    fn new(script: &[&[usize]]) -> Self {
        Self {
            script: script.iter().map(|ids| ids.to_vec()).collect(),
            chunks: AtomicUsize::new(0),
            on_chunk: Box::new(|_| Ok(())),
        }
    }

    fn on_chunk(
        mut self,
        call: impl Fn(usize) -> Result<(), Error> + Send + Sync + 'static,
    ) -> Self {
        self.on_chunk = Box::new(call);
        self
    }

    fn start(
        self,
        audio: BoxStream<'static, AudioFrame>,
        cancel: &CancelToken,
    ) -> (Arc<Self>, EventStream<SttEvent>) {
        let fake = Arc::new(self);
        let tokens = Arc::new(Tokens::parse(TABLE).expect("table"));
        let network: Arc<dyn Network> = fake.clone();
        let events = start(network, tokens, audio, cancel.clone());
        (fake, events)
    }

    /// Everything a run over `audio` sends.
    fn hear(self, audio: Vec<AudioFrame>) -> Vec<Output> {
        let (_, events) = self.start(stream::iter(audio).boxed(), &CancelToken::new());
        within(move || block_on_stream(events).collect())
    }

    fn scored(&self) -> usize {
        self.chunks.load(Ordering::SeqCst)
    }
}

impl Network for Fake {
    fn score(&self, chunk: &Chunk, memory: &mut Memory) -> Result<Vec<usize>, Error> {
        assert_eq!(chunk.len(), 67);
        self.chunks.fetch_add(1, Ordering::SeqCst);
        (self.on_chunk)(memory.chunks)?;
        let ids = self.script.get(memory.chunks).cloned().unwrap_or_default();
        memory.chunks += 1;
        Ok(ids)
    }
}

/// Fails instead of hanging if `work` does not end.
fn within<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, result) = channel();
    thread::spawn(move || done.send(work()));
    result.recv_timeout(LIMIT).expect("a result in time")
}

fn frames(steps: usize) -> Vec<AudioFrame> {
    silence(steps * STEP_SAMPLES, 16_000)
}

fn silence(samples: usize, rate: u32) -> Vec<AudioFrame> {
    let frame = |length| AudioFrame::new(vec![0.0; length], rate);
    let mut frames = vec![frame(rate as usize / 50); samples / (rate as usize / 50)];
    frames.push(frame(samples % (rate as usize / 50)));
    frames
}

fn partial(seq: u64, text: &str, stable_prefix_len: usize) -> Output {
    let text = text.into();
    let kind = SttEvent::Partial {
        text,
        stable_prefix_len,
    };
    Ok(Event::new(TurnId(0), seq, kind))
}

fn last(seq: u64, text: &str, start_ms: u64, end_ms: u64) -> Output {
    let text = text.into();
    let kind = SttEvent::Final {
        text,
        start_ms,
        end_ms,
    };
    Ok(Event::new(TurnId(0), seq, kind))
}

/// Audio that never comes and never ends.
fn endless(first: Vec<AudioFrame>) -> BoxStream<'static, AudioFrame> {
    stream::iter(first).chain(stream::pending()).boxed()
}

#[test]
fn a_partial_follows_each_chunk_that_adds_text_and_one_final_ends_the_run() {
    // The audio completes three chunks; the fourth holds only the padding.
    let script: [&[usize]; 5] = [&[0, 0, 1], &[1, 0], &[2, 3], &[3, 0, 3], &[1]];
    let mut audio = frames(3);
    audio.extend(silence(1_000, 16_000));
    assert_eq!(
        Fake::new(&script).hear(audio),
        [
            partial(0, "stuff", 0),
            partial(1, "stuffed it", 7),
            last(2, "stuffed it it", 80, 400),
        ]
    );
}

#[test]
fn a_run_without_words_ends_in_an_empty_final() {
    assert_eq!(Fake::new(&[]).hear(frames(2)), [last(0, "", 0, 0)]);
}

#[test]
fn a_run_without_audio_scores_nothing() {
    for audio in [vec![], silence(0, 16_000)] {
        let script: [&[usize]; 1] = [&[1]];
        assert_eq!(Fake::new(&script).hear(audio), [last(0, "", 0, 0)]);
    }
}

#[test]
fn the_end_of_the_speech_is_not_after_the_end_of_the_audio() {
    let script: [&[usize]; 1] = [&[0, 1, 1, 1]];
    for (samples, end_ms) in [(1_584, 99), (1_600, 100), (2_560, 160), (3_200, 160)] {
        assert_eq!(
            Fake::new(&script).hear(silence(samples, 16_000)),
            [last(0, "stuff", 40, end_ms)],
            "{samples} samples"
        );
    }
}

#[test]
fn audio_at_another_rate_is_resampled() {
    let script: [&[usize]; 3] = [&[1], &[0], &[3]];
    for rate in [8_000, 16_000, 44_100, 48_000] {
        let audio = silence(rate as usize * 13 / 10, rate);
        let events = Fake::new(&script).hear(audio);
        assert_eq!(events.len(), 2, "{rate} Hz");
        assert_eq!(events[1], last(1, "stuff it", 0, 120), "{rate} Hz");
    }
}

#[test]
fn the_last_samples_held_by_the_resampler_are_heard() {
    let script: [&[usize]; 2] = [&[1], &[3]];
    for (samples, text, end_ms) in [
        (3 * STEP_SAMPLES, "stuff", 40),
        (3 * STEP_SAMPLES + 3, "stuff it", 80),
    ] {
        assert_eq!(
            Fake::new(&script).hear(silence(samples, 48_000)),
            [last(0, text, 0, end_ms)],
            "{samples} samples"
        );
    }
}

#[test]
fn a_rate_that_changes_or_cannot_be_used_is_refused() {
    let odd = [silence(160, 16_000), silence(160, 48_000)].concat();
    for audio in [odd, vec![AudioFrame::new(vec![0.0; 160], 0)]] {
        let events = Fake::new(&[]).hear(audio);
        assert!(
            matches!(events[..], [Err(Error::Unsupported(_))]),
            "{events:?}"
        );
    }
}

#[test]
fn a_model_error_ends_the_run() {
    let script: [&[usize]; 1] = [&[1]];
    let fake = Fake::new(&script).on_chunk(|chunk| match chunk {
        0 => Ok(()),
        _ => Err(Error::Backend("broken".into())),
    });
    let broken = Err(Error::Backend("broken".into()));
    assert_eq!(fake.hear(frames(5)), [partial(0, "stuff", 0), broken]);
}

#[test]
fn a_panic_ends_the_run_with_an_error() {
    let events = Fake::new(&[])
        .on_chunk(|_| panic!("on purpose"))
        .hear(frames(2));
    assert!(matches!(events[..], [Err(Error::Backend(_))]), "{events:?}");
}

#[test]
fn a_caller_that_reads_late_gets_every_event() {
    let chunks = EVENTS_AHEAD + 10;
    let script: Vec<&[usize]> = (0..chunks).map(|_| &[1, 0][..]).collect();
    let cancel = CancelToken::new();
    let audio = stream::iter(frames(chunks + 1)).boxed();
    let (fake, events) = Fake::new(&script).start(audio, &cancel);
    until(|| fake.scored() > EVENTS_AHEAD);
    thread::sleep(5 * CHECK);
    assert!(fake.scored() < chunks, "the run did not wait");
    let events: Vec<_> = within(move || block_on_stream(events).collect());
    assert_eq!(events.len(), chunks + 1);
    for (seq, event) in events.iter().enumerate() {
        assert_eq!(event.as_ref().map(|e| e.seq), Ok(seq as u64));
    }
}

#[test]
fn a_run_cancelled_before_it_starts_does_nothing() {
    let cancel = CancelToken::new();
    cancel.cancel();
    let (fake, events) = Fake::new(&[]).start(stream::iter(frames(3)).boxed(), &cancel);
    assert_eq!(within(move || block_on_stream(events).count()), 0);
    assert_eq!(fake.scored(), 0);
}

#[test]
fn a_cancel_during_a_chunk_is_the_end() {
    let cancel = CancelToken::new();
    let token = cancel.clone();
    let script: [&[usize]; 1] = [&[1]];
    let fake = Fake::new(&script).on_chunk(move |_| {
        token.cancel();
        Ok(())
    });
    let (fake, events) = fake.start(stream::iter(frames(3)).boxed(), &cancel);
    assert_eq!(within(move || block_on_stream(events).count()), 0);
    assert_eq!(fake.scored(), 1);
}

#[test]
fn nothing_comes_after_a_cancel_even_if_it_was_ready() {
    let cancel = CancelToken::new();
    let script: [&[usize]; 3] = [&[1], &[3], &[3]];
    let (fake, mut events) = Fake::new(&script).start(endless(frames(4)), &cancel);
    until(|| fake.scored() == 3);
    assert_eq!(block_on(events.next()), Some(partial(0, "stuff", 0)));
    cancel.cancel();
    assert_eq!(block_on(events.next()), None);
    assert_eq!(block_on(events.next()), None);
}

#[test]
fn a_cancel_wakes_a_caller_that_waits() {
    let cancel = CancelToken::new();
    let (_, events) = Fake::new(&[]).start(endless(Vec::new()), &cancel);
    let token = cancel.clone();
    let waiting = thread::spawn(move || within(move || block_on_stream(events).count()));
    thread::sleep(5 * CHECK);
    token.cancel();
    assert_eq!(waiting.join().expect("no panic"), 0);
}

#[test]
fn dropping_the_events_lets_go_of_the_audio() {
    let held = Arc::new(());
    let audio_holds = Arc::clone(&held);
    let audio = endless(Vec::new())
        .inspect(move |_| _ = &audio_holds)
        .boxed();
    let (_, events) = Fake::new(&[]).start(audio, &CancelToken::new());
    thread::sleep(2 * CHECK);
    assert_eq!(Arc::strong_count(&held), 2);
    drop(events);
    until(|| Arc::strong_count(&held) == 1);
}

#[test]
fn dropping_the_events_stops_the_chunks() {
    let (release, wait) = channel::<()>();
    let wait = Mutex::new(wait);
    let fake = Fake::new(&[]).on_chunk(move |_| {
        _ = wait.lock().expect("the lock").recv();
        Ok(())
    });
    let held = Arc::new(());
    let audio_holds = Arc::clone(&held);
    let audio = stream::iter(frames(5)).inspect(move |_| _ = &audio_holds);
    let (fake, events) = fake.start(audio.boxed(), &CancelToken::new());
    until(|| fake.scored() == 1);
    drop(events);
    drop(release);
    until(|| Arc::strong_count(&held) == 1);
    assert_eq!(fake.scored(), 1);
}

#[test]
fn a_run_nobody_wants_stops_within_a_long_frame() {
    for dropped in [false, true] {
        let (release, wait) = channel::<()>();
        let wait = Mutex::new(wait);
        let fake = Fake::new(&[]).on_chunk(move |_| {
            _ = wait.lock().expect("the lock").recv();
            Ok(())
        });
        let held = Arc::new(());
        let audio_holds = Arc::clone(&held);
        let frame = AudioFrame::new(vec![0.0; 5 * STEP_SAMPLES], 16_000);
        let audio = stream::iter([frame]).inspect(move |_| _ = &audio_holds);
        let cancel = CancelToken::new();
        let (fake, events) = fake.start(audio.boxed(), &cancel);
        until(|| fake.scored() == 1);
        let events = (!dropped).then_some(events);
        if !dropped {
            cancel.cancel();
        }
        drop(release);
        until(|| Arc::strong_count(&held) == 1);
        assert_eq!(fake.scored(), 1, "dropped: {dropped}");
        drop(events);
    }
}

fn until(done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < LIMIT, "it never came");
        thread::sleep(Duration::from_millis(1));
    }
}
