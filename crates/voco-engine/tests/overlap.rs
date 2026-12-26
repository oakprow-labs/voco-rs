//! A sound over the agent's reply pauses it until the engine knows what the sound is.
mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use futures::stream::BoxStream;
use support::interrupting::*;
use support::*;
use tokio::time::{sleep, timeout};
use voco_audio::{AudioEngine, DeviceConfig, EngineConfig, FakeDevice};
use voco_core::{
    AudioFrame, CancelToken, Error, EventStream, Mark, MidOutput, OverlapClass, OverlapConfig, Stt,
    SttEvent, TextKind, TtsOutput, TurnId,
};
use voco_engine::{EngineEvent, EngineOptions, EngineStage, TurnOutcome};

use OverlapClass::{Backchannel, Interruption, Noise};

/// How many samples the voice makes of each of the two phrases of the reply.
const PHRASE: usize = 16_000;

/// The sample of the reply at `index`. They all differ, and all are loud.
fn sample(index: usize) -> f32 {
    0.2 + index as f32 / 65_536.0
}

fn counted_tts(last_phrase: usize) -> Arc<FakeTts> {
    tts(move |_, input| {
        voice(input, 80, PHRASE, RATE)
            .enumerate()
            .map(move |(n, event)| {
                event.map(|mut event| {
                    if let TtsOutput::Audio { frame, .. } = &mut event.kind {
                        let length = if n == 0 { PHRASE } else { last_phrase };
                        frame.samples = (0..length).map(|i| sample(n * PHRASE + i)).collect();
                    }
                    event
                })
            })
            .boxed()
    })
}

/// Hears "hi" in every utterance but the second, which gets `early` and `late` as [`words`] does.
fn hearing(early: Words, late: Words) -> Arc<FakeStt> {
    second(move |audio| words(audio, early.clone(), late.clone()))
}

fn second(
    run: impl Fn(BoxStream<'static, AudioFrame>) -> EventStream<SttEvent> + Send + Sync + 'static,
) -> Arc<FakeStt> {
    second_after(50, run)
}

/// Hears "hi" in the first utterance, `delay` ms after its audio has closed, and in every later
/// one but the second.
fn second_after(
    delay: u64,
    run: impl Fn(BoxStream<'static, AudioFrame>) -> EventStream<SttEvent> + Send + Sync + 'static,
) -> Arc<FakeStt> {
    stt(move |n, audio| match n {
        0 => timed(drained(audio), vec![(delay, Ok(heard("hi")))]),
        1 => run(audio),
        _ => timed(drained(audio), vec![(50, Ok(heard("hi")))]),
    })
}

/// Gives `text` as a partial after 100 ms, and never says that it is done.
fn unfinished(
    text: &'static str,
) -> impl Fn(BoxStream<'static, AudioFrame>) -> EventStream<SttEvent> {
    move |audio| {
        let early = timed(async { TurnId(0) }, vec![(100, Ok(partial(text)))]);
        let open = futures::stream::once(drained(audio));
        early.chain(open.flat_map(|_| hang())).boxed()
    }
}

/// Hears `text` in the sound over the reply, 60 ms after its audio has closed.
fn hears(text: &str) -> Arc<FakeStt> {
    hearing(vec![], vec![(60, Ok(heard(text)))])
}

/// Never says anything about the sound over the reply, nor that it is done.
fn hears_forever() -> Arc<FakeStt> {
    second(|audio| {
        timed::<SttEvent>(drained(audio), vec![])
            .chain(hang())
            .boxed()
    })
}

/// A reply that the device plays from 2885 ms to 4885 ms if nothing holds it up, and a sound over
/// it from 3200 ms on. A sound takes 100 ms to confirm, so the reply pauses at 3300 ms. The
/// silence after it takes 320 ms to confirm.
fn over(until: u64, stt: Arc<FakeStt>) -> Setup {
    Setup {
        stt,
        tts: counted_tts(PHRASE),
        speech: vec![(1000, 2000), (3200, until)],
        ..talking()
    }
}

/// When it was decided what each sound over the reply of `turn` is, and what.
fn overlaps(out: &Outcome, turn: u64) -> Vec<(u64, OverlapClass)> {
    let decided = |(at, event): &(u64, EngineEvent)| match event {
        EngineEvent::Overlap { turn_id, class, .. } => {
            assert_eq!(turn_id.0, turn);
            Some((*at, *class))
        }
        _ => None,
    };
    out.events.iter().filter_map(decided).collect()
}

/// Checks that the reply was played once and whole, and returns when it stood still.
fn pauses(out: &Outcome) -> Vec<(usize, usize)> {
    let is_loud = |sample: &f32| *sample > 0.1;
    let loud: Vec<_> = out.played.iter().copied().filter(is_loud).collect();
    let whole: Vec<_> = (0..2 * PHRASE).map(sample).collect();
    assert_eq!(loud.len(), whole.len());
    assert!(loud == whole);
    let edges: Vec<_> = (1..out.played.len())
        .filter(|&at| is_loud(&out.played[at - 1]) != is_loud(&out.played[at]))
        .map(|at| at / 16)
        .collect();
    // The first and the last are the ends of the reply.
    edges[1..edges.len() - 1]
        .chunks(2)
        .map(|pause| (pause[0], pause[1]))
        .collect()
}

fn with_overlap(overlap: OverlapConfig) -> EngineOptions {
    options().with_overlap(overlap)
}

const WHOLE: [(&str, bool); 2] = [("hi", false), ("Hello there. Bye.", false)];

#[tokio::test(start_paused = true)]
async fn a_cough_and_a_backchannel_pause_the_reply_and_none_of_it_is_lost() {
    for (text, class) in [("", Noise), ("Mm-hm.", Backchannel)] {
        let stt = hears(text);
        let out = over(3300, stt.clone()).run(9000).await;
        assert_eq!(overlaps(&out, 0), [(3680, class)]);
        assert_eq!(pauses(&out), [(3300, 3680)]);
        assert_eq!(out.outcomes(), [TurnOutcome::Completed]);
        assert_eq!(out.history(), WHOLE);
        assert_eq!(out.starts(), [1100]);
        // What was said over the reply is not a transcript of the turn.
        assert_eq!(out.transcripts(0).len(), 2);
        assert_eq!((stt.runs.started(), stt.runs.live()), (2, 0));
    }
}

#[tokio::test(start_paused = true)]
async fn a_word_interrupts_once_it_has_lasted_long_enough() {
    // The sound lasts 500 ms from the pause on. The silence after it does not count, though the
    // detector takes 320 ms to tell. Without the word it is the transcript that decides.
    let taken_back = || hearing(vec![(50, Ok(partial("stop")))], vec![(60, Ok(heard("")))]);
    for (min_speech, decided) in [
        (490, (3790, Interruption)),
        (499, (3800, Interruption)),
        (500, (3800, Interruption)),
        (501, (4180, Noise)),
    ] {
        let out = Setup {
            options: with_overlap(OverlapConfig::default().with_min_speech_ms(min_speech)),
            ..over(3800, taken_back())
        }
        .run(9000)
        .await;
        assert_eq!(overlaps(&out, 0), [decided], "{min_speech}");
    }
}

#[tokio::test(start_paused = true)]
async fn three_words_interrupt_at_once_and_two_when_they_have_lasted() {
    for (text, at) in [("wait a second", 3400), ("wait a", 3800), ("wait", 3800)] {
        let out = Setup {
            speech: vec![(1000, 2000), (3200, 6000), (8000, 8500)],
            ..over(0, hearing(vec![(100, Ok(partial(text)))], vec![]))
        }
        .run(12_000)
        .await;
        assert_eq!(overlaps(&out, 0), [(at, Interruption)], "{text}");
        // The user is still speaking, so this is the next turn. The stage gives no final for it.
        assert_eq!(out.starts(), [1100, at, 8100]);
        let failed = TurnOutcome::Failed {
            stage: EngineStage::Stt,
            error: backend("it ended its stream before its last words were final"),
        };
        let outcomes = [TurnOutcome::Interrupted, failed, TurnOutcome::Completed];
        assert_eq!(out.outcomes(), outcomes);
        let turns = out.turns();
        assert_eq!((turns[0].0, turns[0].1, turns[2].1), (at, 0, 2));
        assert_eq!(out.history(), [&[("hi", false)], &WHOLE[..]].concat());
        // 420 ms of the first reply until the pause, and none of it later.
        assert_eq!(out.loud(), 420 * 16 + 2 * PHRASE);
    }
}

#[tokio::test(start_paused = true)]
async fn what_the_user_says_after_an_interruption_and_a_short_pause_is_part_of_the_next_turn() {
    // The audio of "stop" closes at 3820 ms. The next sound is confirmed at 3940 ms, when the
    // transcript of the first is there or still on the way. The hold would be over at 4100 ms.
    for (delay, decided) in [(110, 3930), (120, 3940), (130, 3940), (480, 3940)] {
        let (others, lengths) = measuring_stt(50, "what time is it");
        let stt = stt(move |n, audio| match n {
            1 => {
                let early = vec![(50, Ok(partial("stop")))];
                words(audio, early, vec![(delay, Ok(heard("stop")))])
            }
            _ => Stt::run(&*others, audio, CancelToken::new()),
        });
        let out = Setup {
            speech: vec![(1000, 2000), (3200, 3500), (3840, 4600)],
            ..over(0, stt.clone())
        }
        .run(9000)
        .await;
        assert_eq!(overlaps(&out, 0), [(decided, Interruption)], "{delay}");
        assert_eq!(out.starts(), [1100, decided], "{delay}");
        let turns = out.turns();
        assert_eq!((turns[0].0, turns[1].1), (decided, 1));
        let outcomes = [TurnOutcome::Interrupted, TurnOutcome::Completed];
        assert_eq!(out.outcomes(), outcomes);
        let next = [("hi", false), ("stop what time is it", false), WHOLE[1]];
        assert_eq!(out.history(), next);
        // It is heard whole: 300 ms from before it, all of it and the silence that ends the turn.
        assert_eq!(lengths.lock().unwrap()[1], (1660, 760));
        assert_eq!(out.loud(), 420 * 16 + 2 * PHRASE);
        assert_eq!((stt.runs.started(), stt.runs.live()), (3, 0));
    }
}

#[tokio::test(start_paused = true)]
async fn an_interrupted_reply_is_kept_as_far_as_it_was_heard() {
    // The device takes the last of the first phrase at 3875 ms.
    for (from, heard) in [(3770, None), (3780, Some(("Hello there.", true)))] {
        let out = Setup {
            speech: vec![(1000, 2000), (from, from + 200)],
            ..over(0, hears("stop"))
        }
        .run(9000)
        .await;
        let outcomes = [TurnOutcome::Interrupted, TurnOutcome::Completed];
        assert_eq!(out.outcomes(), outcomes);
        let kept = [("hi", false)].into_iter().chain(heard);
        let expected: Vec<_> = kept.chain([("stop", false), WHOLE[1]]).collect();
        assert_eq!(out.history(), expected, "{from}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_transcript_after_the_stop_counts_until_the_limit() {
    // The audio closes at 3620 ms, or 300 ms later if the device stands still in between.
    for (device_returns, closed) in [(3400, 3620), (3700, 3920)] {
        for (delay, waited, class) in [
            (190, 190, Interruption),
            (200, 200, Noise),
            (210, 200, Noise),
        ] {
            let out = Setup {
                options: options().with_overlap_stt_limit(ms(200)),
                device_dies: 3400,
                device_returns,
                ..over(3300, hearing(vec![], vec![(delay, Ok(heard("stop")))]))
            }
            .run(9000)
            .await;
            assert_eq!(overlaps(&out, 0), [(closed + waited, class)], "{delay}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_long_sound_without_a_transcript_gets_the_longer_wait() {
    // The sound lasts 500 ms from the pause on and its audio closes at 4120 ms.
    for (min_speech, decided) in [(490, 5790), (499, 5800), (500, 5800), (501, 4620)] {
        let out = Setup {
            options: with_overlap(OverlapConfig::default().with_min_speech_ms(min_speech)),
            ..over(3800, hears_forever())
        }
        .run(9000)
        .await;
        assert_eq!(overlaps(&out, 0), [(decided, Noise)], "{min_speech}");
        assert_eq!(pauses(&out), [(3300, decided as usize)]);
    }
    // A word may still come in that time.
    let slow = hearing(vec![], vec![(900, Ok(heard("stop")))]);
    let out = over(3800, slow).run(9000).await;
    assert_eq!(overlaps(&out, 0), [(5020, Interruption)]);
    // Once the stage is done and has heard none, there is nothing more to wait for, however long
    // the timeout is.
    for timeout in [2000, u64::MAX] {
        let overlap = OverlapConfig::default().with_resume_timeout_ms(timeout);
        let out = Setup {
            options: with_overlap(overlap),
            ..over(3800, hears(""))
        }
        .run(9000)
        .await;
        assert_eq!(overlaps(&out, 0), [(4180, Noise)], "{timeout}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_sound_that_never_ends_holds_the_reply_for_the_timeout() {
    // Two seconds from its confirmation, which comes 500 ms after the pause.
    let yeah = || {
        hearing(
            vec![(100, Ok(partial("yeah")))],
            vec![(60, Ok(heard("yeah")))],
        )
    };
    for (stt, decided) in [
        (hears_forever(), (5800, Noise)),
        (hears(""), (5800, Noise)),
        // A stage without partials is too late, whatever it hears.
        (hears("please stop talking now"), (5800, Noise)),
        (yeah(), (5860, Backchannel)),
        // Its words are waited for until the limit after that.
        (second(unfinished("yeah")), (6300, Backchannel)),
    ] {
        let out = over(60_000, stt.clone()).run(12_000).await;
        assert_eq!(overlaps(&out, 0), [decided]);
        assert_eq!(pauses(&out), [(3300, decided.0 as usize)]);
        assert_eq!(out.outcomes(), [TurnOutcome::Completed]);
        // It is not a new turn either.
        assert_eq!(out.starts(), [1100]);
        assert_eq!(stt.runs.live(), 0);
    }
}

#[tokio::test(start_paused = true)]
async fn a_stage_that_is_done_early_decides_nothing_while_the_sound_goes_on() {
    // The stage ends its stream at 3400 ms, 100 ms after the pause. The end of the sound is
    // reported 320 ms after it, and the engine listens until 5800 ms at the most.
    for (text, class) in [("", Noise), ("yeah", Backchannel)] {
        for (until, decided) in [
            (3300, 3620),
            (3790, 4110),
            (3800, 4120),
            (5470, 5790),
            (5480, 5800),
            (5490, 5800),
            (60_000, 5800),
        ] {
            let stt = second(move |_| timed(async { TurnId(0) }, vec![(100, Ok(heard(text)))]));
            let out = over(until, stt).run(12_000).await;
            assert_eq!(overlaps(&out, 0), [(decided, class)], "{text}, {until}");
            assert_eq!(pauses(&out), [(3300, decided as usize)]);
            assert_eq!(out.outcomes(), [TurnOutcome::Completed]);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_stage_that_ends_its_run_early_leaves_the_reply_paused_while_the_sound_goes_on() {
    // The run ends 50 ms after the pause. The sound is decided once the detector has told its end,
    // 320 ms after it, or 2.5 s after the pause.
    for (text, class) in [("", Noise), ("yeah", Backchannel)] {
        for (until, decided) in [(3400, 3720), (3800, 4120), (60_000, 5800)] {
            let ends = move |_| timed(async { TurnId(0) }, vec![(50, Ok(heard(text)))]);
            let out = over(until, second(ends)).run(12_000).await;
            assert_eq!(overlaps(&out, 0), [(decided, class)], "{until}");
            assert_eq!(pauses(&out), [(3300, decided as usize)]);
            assert_eq!(out.outcomes(), [TurnOutcome::Completed]);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn the_silence_after_a_long_sound_does_not_hold_the_reply_for_longer() {
    // The reply pauses at 3300 ms. The audio closes at 5800 ms at the latest, though the detector
    // may still wait for the end of the silence, and then the stage has 500 ms at most.
    let yeah = |delay| {
        hearing(
            vec![(100, Ok(partial("yeah")))],
            vec![(delay, Ok(heard("yeah")))],
        )
    };
    for (until, closed) in [(5470, 5790), (5480, 5800), (5490, 5800), (5790, 5800)] {
        for (stt, waited) in [
            (hears(""), 60),
            (yeah(60), 60),
            (hears_forever(), 500),
            (yeah(5000), 500),
        ] {
            let out = over(until, stt).run(12_000).await;
            let decided = overlaps(&out, 0);
            assert_eq!(decided.len(), 1);
            assert_eq!(decided[0].0, closed + waited, "{until}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_sound_after_one_that_lasted_too_long_gets_none_of_its_audio() {
    // The audio of the first closes at 5800 ms. It goes on for 100 ms, which nobody has heard.
    let (stt, lengths) = measuring_stt(60, "mm-hm");
    let out = Setup {
        speech: vec![(1000, 2000), (3200, 5900), (6300, 6500)],
        options: options().with_pre_roll(ms(1000)),
        ..over(0, stt)
    }
    .run(12_000)
    .await;
    assert_eq!(overlaps(&out, 0), [(5800, Noise), (6880, Backchannel)]);
    assert_eq!(lengths.lock().unwrap().last(), Some(&(1020, 300)));
}

#[tokio::test(start_paused = true)]
async fn a_pause_does_not_count_towards_the_limits_of_the_reply() {
    // The reply starts at 2650 ms, is over at 4880 ms and stands still from 3300 to 3680 ms. The
    // last limit would run out in the pause, at 3450 ms, if the pause counted.
    let completed = (5260, TurnOutcome::Completed);
    let cut_off = |ended, limit| (ended, timed_out(EngineStage::Playback, limit));
    for (max_reply, expected) in [
        (2240, completed.clone()),
        (2230, completed),
        (2220, cut_off(5250, 2220)),
        (800, cut_off(3830, 800)),
    ] {
        let out = Setup {
            options: options()
                .with_max_reply(ms(max_reply))
                .with_playback_limit(ms(100)),
            ..over(3300, hears(""))
        }
        .run(9000)
        .await;
        let (ended, _, outcome, _) = out.turns().remove(0);
        assert_eq!((ended, outcome), expected, "{max_reply}");
    }
}

#[tokio::test(start_paused = true)]
async fn the_beginning_of_a_backchannel_does_not_interrupt() {
    // The sound lasts 600 ms from the pause on, and its audio closes at 4220 ms.
    let once_confirmed = (3800, Interruption);
    let at_the_end = |class| (4280, class);
    for (early, last, decided) in [
        ("A", "A ha.", at_the_end(Backchannel)),
        ("mm h", "Mm hm.", at_the_end(Backchannel)),
        ("uh h", "Uh huh.", at_the_end(Backchannel)),
        ("yeah o", "Yeah, okay.", at_the_end(Backchannel)),
        ("okay", "Okay.", at_the_end(Backchannel)),
        ("a", "a", at_the_end(Interruption)),
        ("a", "a word", at_the_end(Interruption)),
        ("a b", "a ha", once_confirmed),
        ("b", "okay", once_confirmed),
        ("a yeah", "yeah", once_confirmed),
        ("okays", "okay", once_confirmed),
        ("yeah yeah o", "yeah", (3400, Interruption)),
    ] {
        let words = (vec![(100, Ok(partial(early)))], vec![(60, Ok(heard(last)))]);
        let out = over(3900, hearing(words.0, words.1)).run(9000).await;
        assert_eq!(overlaps(&out, 0), [decided], "{early}, {last}");
    }
    // It is no word either when the limit passes. A whole backchannel is one, though another
    // may begin with its last word.
    for (text, class) in [
        ("a", Noise),
        ("uh h", Noise),
        ("uh huh", Backchannel),
        ("yeah yeah", Backchannel),
    ] {
        let out = over(3300, second(unfinished(text))).run(9000).await;
        assert_eq!(overlaps(&out, 0), [(4120, class)], "{text}");
    }
}

#[tokio::test(start_paused = true)]
async fn the_backchannels_are_those_of_the_options() {
    for (listed, class) in [("genau", Backchannel), ("ja", Interruption)] {
        let out = Setup {
            options: with_overlap(OverlapConfig::default().with_backchannels([listed])),
            ..over(3300, hears("Genau!"))
        }
        .run(9000)
        .await;
        assert_eq!(overlaps(&out, 0), [(3680, class)]);
    }
    let zero = options().with_overlap_stt_limit(Duration::ZERO);
    let refused = build(answering_stt("hi"), LoudVad, zero).err();
    assert!(matches!(refused, Some(Error::Unsupported(_))));
}

/// How much audio each run got: all of it and what is loud of it, in milliseconds.
type Lengths = Arc<Mutex<Vec<(usize, usize)>>>;

/// Hears `text` in every utterance but the first, `delay` ms after its audio has closed.
fn measuring_stt(delay: u64, text: &'static str) -> (Arc<FakeStt>, Lengths) {
    let lengths = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&lengths);
    let stt = stt(move |n, audio| {
        let log = Arc::clone(&log);
        let measured = async move {
            let samples: Vec<_> = audio.map(|frame| frame.samples).collect().await;
            let samples = samples.concat();
            let loud = samples.iter().filter(|sample| **sample > 0.1).count();
            if let Ok(mut log) = log.lock() {
                log.push((samples.len() / 16, loud / 16));
            }
            TurnId(0)
        };
        let text = if n == 0 { "hi" } else { text };
        timed(measured, vec![(delay, Ok(heard(text)))])
    });
    (stt, lengths)
}

#[tokio::test(start_paused = true)]
async fn each_sound_is_heard_whole_and_on_its_own() {
    // The audio of the first closes at 3720 ms. The second is confirmed at 3860 ms: once the
    // first is decided, or while its transcript is still on the way, which it then does not get.
    // Each gets the audio from before it, but none of what an earlier sound or turn got.
    let speech = vec![(1000, 2000), (3200, 3400), (3760, 3900)];
    let in_time = [(3780, Backchannel), (4280, Backchannel)];
    let late = [(3860, Noise), (4420, Backchannel)];
    let (short, long) = ([(820, 200), (760, 140)], [(1120, 200), (820, 140)]);
    for (delay, pre_roll, decided, paused, heard) in [
        (60, 300, in_time, vec![(3300, 3780), (3860, 4280)], short),
        (60, 1000, in_time, vec![(3300, 3780), (3860, 4280)], long),
        (200, 300, late, vec![(3300, 4420)], short),
        (200, 1000, late, vec![(3300, 4420)], long),
    ] {
        let (stt, lengths) = measuring_stt(delay, "mm-hm");
        let out = Setup {
            speech: speech.clone(),
            options: options().with_pre_roll(ms(pre_roll)),
            ..over(0, stt.clone())
        }
        .run(9000)
        .await;
        assert_eq!(overlaps(&out, 0), decided);
        assert_eq!(pauses(&out), paused);
        assert_eq!(out.history(), WHOLE);
        assert_eq!((stt.runs.started(), stt.runs.live()), (3, 0));
        // With the sound and the 320 ms of silence that ended it.
        assert_eq!(lengths.lock().unwrap()[1..], heard);
    }
}

#[tokio::test(start_paused = true)]
async fn speech_from_before_the_reply_is_heard_whole_too() {
    // The user is done at 2600 ms, the transcript comes at 3000 ms and the first audio of the
    // reply at 3230 ms.
    let (stt, lengths) = measuring_stt(400, "mm-hm");
    let out = Setup {
        speech: vec![(1000, 2000), (2650, 3100)],
        ..over(0, stt)
    }
    .run(9000)
    .await;
    assert_eq!(overlaps(&out, 0), [(3820, Backchannel)]);
    assert_eq!(pauses(&out), []);
    assert_eq!(out.outcomes(), [TurnOutcome::Completed]);
    assert_eq!(lengths.lock().unwrap()[1], (820, 450));
}

#[tokio::test(start_paused = true)]
async fn speech_that_waited_for_a_transcript_is_heard_however_long_it_is() {
    // The user is done at 2600 ms, and it takes the stage until 9600 ms to say that it has heard
    // nothing. What comes meanwhile, 6.6 s of it from the next speech on, waits.
    let slow = |later: fn(BoxStream<'static, AudioFrame>) -> EventStream<SttEvent>| {
        stt(move |n, audio| match n {
            0 => timed(drained(audio), vec![(7000, Ok(heard("")))]),
            _ => later(audio),
        })
    };
    let reads = |audio| timed(drained(audio), vec![(50, Ok(heard("hi")))]);
    let reads_nothing = |audio| hang().inspect(move |_| _ = &audio).boxed();
    let stuck = TurnOutcome::Failed {
        stage: EngineStage::Stt,
        error: backend("it left more than 5 s of audio unread"),
    };
    for (stt, until, ended, outcome) in [
        // The transcript comes at 9660 ms.
        (slow(reads), 9000, 11_890, TurnOutcome::Completed),
        // From 9610 ms on, a stage still has 5 s to begin to read.
        (slow(reads_nothing), 20_000, 14_630, stuck),
    ] {
        let out = Setup {
            options: options().with_stt_limit(ms(20_000)),
            speech: vec![(1000, 2000), (3000, until)],
            ..over(0, stt)
        }
        .run(16_000)
        .await;
        assert_eq!(out.starts(), [1100, 9610]);
        assert_eq!(out.outcomes(), [TurnOutcome::NoSpeech, outcome]);
        assert_eq!(out.turns()[1].0, ended);
    }
}

/// As [`over`], but the transcript of the user's turn, who is done at 2600 ms, comes only at
/// 6200 ms. What they have said meanwhile is then a sound over the reply, which pauses at 6210 ms.
fn waited(
    from: u64,
    until: u64,
    run: impl Fn(BoxStream<'static, AudioFrame>) -> EventStream<SttEvent> + Send + Sync + 'static,
) -> Setup {
    Setup {
        speech: vec![(1000, 2000), (from, until)],
        ..over(0, second_after(3600, run))
    }
}

#[tokio::test(start_paused = true)]
async fn speech_that_waited_for_the_transcript_of_the_turn_can_interrupt() {
    // It has lasted for 2490 ms or more from its confirmation on, and the stage gets all of it at
    // once. A sound without words is noise after 2500 ms.
    let late = |delay| move |audio| words(audio, vec![], vec![(delay, Ok(heard("stop")))]);
    for until in [5290, 5300, 5310, 6100, 9000] {
        for text in ["wait a second", "stop"] {
            let out = waited(2700, until, unfinished(text)).run(12_000).await;
            assert_eq!(overlaps(&out, 0), [(6310, Interruption)], "{until}");
            assert_eq!(out.outcomes()[0], TurnOutcome::Interrupted);
            // What it said is the next turn.
            assert_eq!(out.starts(), [1100, 6310]);
            assert_eq!(out.transcripts(1)[0], (6310, TextKind::Partial, text));
        }
        for delay in [0, 60, 600, 2490] {
            let out = waited(2700, until, late(delay)).run(12_000).await;
            assert_eq!(overlaps(&out, 0), [(6210 + delay, Interruption)], "{until}");
        }
    }
    let out = waited(2700, 5300, late(2500)).run(12_000).await;
    assert_eq!(overlaps(&out, 0), [(8710, Noise)]);
    // The second of these is no word yet, which gives the stage no less time after the first.
    let growing = |audio| {
        let texts = ["yeah", "yeah o", "yeah okay wait"];
        let early = texts.map(|text| (20, Ok(partial(text))));
        words(audio, early.into(), vec![])
    };
    let out = waited(2700, 5300, growing).run(12_000).await;
    assert_eq!(overlaps(&out, 0), [(6270, Interruption)]);
}

#[tokio::test(start_paused = true)]
async fn all_of_the_speech_that_waited_counts() {
    // A word interrupts once the sound has lasted 500 ms from its confirmation on. The last two
    // still go on when the word comes.
    for (from, until, at) in [
        (4000, 4590, 7520),
        (4000, 4600, 6310),
        (5710, 9000, 6310),
        (5720, 9000, 6320),
    ] {
        let out = waited(from, until, unfinished("stop")).run(9000).await;
        assert_eq!(overlaps(&out, 0), [(at, Interruption)], "{from} to {until}");
    }
}

#[tokio::test(start_paused = true)]
async fn speech_that_waited_gives_the_stage_as_much_time_as_any_other() {
    for resume_timeout in [0, 2000] {
        let options =
            || with_overlap(OverlapConfig::default().with_resume_timeout_ms(resume_timeout));
        for length in [0, 490, 500, 2490, 2500, 2600] {
            for text in ["", "a", "yeah"] {
                let mut decided = Vec::new();
                for (paused_at, setup) in [
                    (3300, over(3300 + length, second(unfinished(text)))),
                    (6210, waited(2700, 2800 + length, unfinished(text))),
                ] {
                    let options = options();
                    let out = Setup { options, ..setup }.run(12_000).await;
                    for (at, class) in overlaps(&out, 0) {
                        decided.push((at - paused_at, class));
                    }
                }
                assert_eq!(decided.len(), 2);
                assert_eq!(decided[0], decided[1], "{resume_timeout}, {length}, {text}");
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_second_sound_that_waited_leaves_the_stage_the_time_between_the_two() {
    // The transcript of the turn comes at 4600 ms, and the reply pauses at 4610 ms. The first
    // sound was confirmed at 2800 ms and the second at 3900 ms.
    for (delay, decided) in [
        (60, (4670, Interruption)),
        (1090, (5700, Interruption)),
        (1100, (5710, Noise)),
        (1110, (5710, Noise)),
    ] {
        let late = move |audio| {
            let text = "please stop talking now";
            words(audio, vec![], vec![(delay, Ok(heard(text)))])
        };
        let out = Setup {
            speech: vec![(1000, 2000), (2700, 3400), (3800, 3950)],
            ..over(0, second_after(2000, late))
        }
        .run(12_000)
        .await;
        assert_eq!(overlaps(&out, 0)[0], decided, "{delay}");
        if decided.1 == Interruption {
            // Both sounds are the next turn, as there are 400 ms between them.
            assert_eq!(out.starts(), [1100, decided.0]);
            let outcomes = [TurnOutcome::Interrupted, TurnOutcome::Completed];
            assert_eq!(out.outcomes(), outcomes);
            assert_eq!(out.history()[1], ("please stop talking now hi", false));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn speech_that_begins_as_the_reply_ends_is_the_next_turn() {
    // The device takes the last whole period at 4875 ms. The sound is confirmed at 4880 ms.
    for (last_phrase, starts) in [(PHRASE, vec![1100, 4880]), (PHRASE + 1, vec![1100])] {
        let out = Setup {
            tts: counted_tts(last_phrase),
            speech: vec![(1000, 2000), (4780, 4900)],
            ..over(0, hears("mm-hm"))
        }
        .run(12_000)
        .await;
        assert_eq!(out.starts(), starts, "{last_phrase}");
        assert_eq!(out.outcomes(), vec![TurnOutcome::Completed; starts.len()]);
        let decided = if starts.len() == 1 { 1 } else { 0 };
        assert_eq!(overlaps(&out, 0).len(), decided);
        if starts.len() == 2 {
            let ended = out.turns()[0].0;
            assert_eq!(ended, 4880);
            assert_eq!(out.history()[2], ("mm-hm", false));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn speech_that_begins_as_the_turn_ends_is_confirmed_as_soon_as_any_other() {
    // The turn is over at 2600 ms and answered at once. The words interrupt as soon as the sound
    // is confirmed, which takes 100 ms.
    for from in [2510, 2550, 2590, 2600, 2610] {
        let stt = stt(|run, audio| match run {
            0 => words(audio, vec![], vec![(0, Ok(heard("hi")))]),
            _ => words(audio, vec![(0, Ok(partial("wait a second")))], vec![]),
        });
        let out = Setup {
            speech: vec![(1000, 2000), (from, 4000)],
            ..over(0, stt)
        }
        .run(4000)
        .await;
        let decided = (from + 100, Interruption);
        assert_eq!(overlaps(&out, 0), [decided], "{from}");
    }
}

#[tokio::test(start_paused = true)]
async fn there_is_no_listen_delay_after_a_reply() {
    let out = Setup {
        options: options().with_listen_delay(Duration::MAX),
        speech: vec![(1000, 2000), (4890, 5500)],
        ..over(0, hears("hello"))
    }
    .run(9000)
    .await;
    assert_eq!(out.outcomes(), vec![TurnOutcome::Completed; 2]);
    assert_eq!(out.starts(), [1100, 4990]);
}

#[tokio::test(start_paused = true)]
async fn a_reply_that_the_stages_finish_during_a_pause_is_complete_after_it() {
    // The only phrase has played at 4340 ms, and the middle says at 4600 ms that it was the last.
    let out = Setup {
        mid: mid(|_, input| {
            let items = vec![(100, Ok(delta("Hello there. "))), (1850, Ok(done()))];
            timed(asked(input), items)
        }),
        speech: vec![(1000, 2000), (4300, 4400)],
        ..over(0, hears(""))
    }
    .run(9000)
    .await;
    assert_eq!(overlaps(&out, 0), [(4780, Noise)]);
    let (ended, _, outcome, _) = out.turns().remove(0);
    // The first tick after that.
    assert_eq!((ended, outcome), (4790, TurnOutcome::Completed));
    assert_eq!(out.history(), [("hi", false), ("Hello there. ", false)]);
}

/// A middle that answers the first request with two phrases, the second not yet complete at
/// 2800 ms, and then `last`.
fn mid_with(last: impl Fn() -> EventStream<MidOutput> + Send + Sync + 'static) -> Arc<FakeMid> {
    let good = replying_mid();
    mid(move |n, input| match n {
        0 => {
            let text = [(100, "Hello there. "), (50, "Bye")];
            let text = text.map(|(delay, text)| (delay, Ok(delta(text))));
            timed(asked(input), text.into()).chain(last()).boxed()
        }
        _ => voco_core::Mid::run(&*good, input, Default::default()),
    })
}

#[tokio::test(start_paused = true)]
async fn a_turn_that_fails_in_a_pause_ends_like_any_other() {
    // The pause lasts from 3300 ms to 5800 ms at the longest. The last turn is the check. If the
    // reply fails, the sound is a turn before it, whose transcript never comes.
    let quiet = || over(3300, hears_forever());
    let failed = |stage, text| TurnOutcome::Failed {
        stage,
        error: backend(text),
    };
    let voice_fails = tts(|n, input| {
        let speech = voice(input, 80, PHRASE, RATE);
        if n > 0 {
            return speech;
        }
        let broken = futures::stream::once(async {
            sleep(ms(500)).await;
            Err(backend("voice"))
        });
        speech.take(1).chain(broken).boxed()
    });
    let mid_fails = || {
        let error = async {
            sleep(ms(600)).await;
            Err(backend("middle"))
        };
        futures::stream::once(error).boxed()
    };
    let limits = options()
        .with_mid_limit(ms(700))
        .with_overlap_stt_limit(ms(2000));
    for (setup, at, outcome) in [
        (
            Setup {
                mid: mid_with(mid_fails),
                ..quiet()
            },
            3400,
            failed(EngineStage::Mid, "middle"),
        ),
        (
            Setup {
                mid: mid_with(hang),
                options: limits,
                ..quiet()
            },
            3500,
            timed_out(EngineStage::Mid, 700),
        ),
        (
            Setup {
                tts: voice_fails,
                ..quiet()
            },
            3380,
            failed(EngineStage::Tts, "voice"),
        ),
        (
            over(
                3300,
                hearing(vec![], vec![(30, Err(backend("transcript")))]),
            ),
            3650,
            failed(EngineStage::Stt, "transcript"),
        ),
    ] {
        let out = Setup {
            speech: vec![(1000, 2000), (3200, 3300), (8000, 9000)],
            ..setup
        }
        .run(14_000)
        .await;
        let mut outcomes = vec![outcome.clone(), TurnOutcome::Completed];
        if outcome != failed(EngineStage::Stt, "transcript") {
            outcomes.insert(1, timed_out(EngineStage::Stt, 5000));
        }
        assert_eq!(out.outcomes(), outcomes);
        assert_eq!(out.turns()[0].0, at, "{outcome:?}");
        assert_eq!(overlaps(&out, 0), []);
        assert_eq!(out.history(), [&[("hi", false)], &WHOLE[..]].concat());
        // 420 ms until the pause, and the whole second reply.
        assert_eq!(out.loud(), 420 * 16 + 2 * PHRASE, "{outcome:?}");
    }
}

/// A voice that says the first phrase of its first run at 2880 ms and then gives `last`.
fn tts_with_last(
    last: impl Fn() -> EventStream<TtsOutput> + Send + Sync + 'static,
) -> Arc<FakeTts> {
    tts(move |n, input| {
        let speech = voice(input, 80, PHRASE, RATE);
        match n {
            0 => speech.take(1).chain(last()).boxed(),
            _ => speech,
        }
    })
}

fn fails_after<T: Send + 'static>(delay: u64) -> EventStream<T> {
    timed(async { TurnId(0) }, vec![(delay, Err(backend("broken")))])
}

/// The ways in which the first reply can fail at `at`, and how its turn then ends.
fn failing(at: u64) -> [(Setup, TurnOutcome); 4] {
    let failed = |stage| TurnOutcome::Failed {
        stage,
        error: backend("broken"),
    };
    let (mid_wait, tts_wait) = (at - 2800, at - 2880);
    let errors = |mid, tts| Setup {
        mid,
        tts,
        ..Setup::default()
    };
    let limits = |mid, tts, options| Setup {
        options,
        ..errors(mid, tts)
    };
    let mid_limit = options().with_mid_limit(ms(mid_wait));
    let tts_limit = options().with_tts_limit(ms(tts_wait));
    [
        (
            errors(mid_with(move || fails_after(mid_wait)), counted_tts(PHRASE)),
            failed(EngineStage::Mid),
        ),
        (
            limits(mid_with(hang), counted_tts(PHRASE), mid_limit),
            timed_out(EngineStage::Mid, mid_wait),
        ),
        (
            errors(replying_mid(), tts_with_last(move || fails_after(tts_wait))),
            failed(EngineStage::Tts),
        ),
        (
            limits(replying_mid(), tts_with_last(hang), tts_limit),
            timed_out(EngineStage::Tts, tts_wait),
        ),
    ]
}

#[tokio::test(start_paused = true)]
async fn what_was_said_over_a_reply_that_fails_is_the_next_turn() {
    // The user speaks from 3200 ms to 3500 ms, which is confirmed at 3300 ms. The end is confirmed
    // at 3820 ms and the turn is over at 4100 ms. The words come 400 ms after the audio has
    // closed, which is at 3820 ms over a reply and at 4100 ms in a turn.
    for (at, answered) in [
        (3290, 4500),
        (3300, 4500),
        (3310, 4500),
        (3490, 4500),
        (3500, 4500),
        (3510, 4500),
        (3810, 4500),
        (3820, 4220),
        (3830, 4220),
        (4210, 4220),
        (4220, 4230),
        (4230, 4230),
    ] {
        for (setup, failure) in failing(at) {
            let label = format!("{failure:?} at {at}");
            let out = Setup {
                stt: hearing(vec![], vec![(400, Ok(heard("stop")))]),
                speech: vec![(1000, 2000), (3200, 3500)],
                ..setup
            }
            .run(9000)
            .await;
            // At 4220 ms the limits are looked at before the words, and those before an error.
            let is_error = matches!(failure, TurnOutcome::Failed { .. });
            let interrupts = at > 4220 || (at == 4220 && is_error);
            let (first, decided) = if interrupts {
                (TurnOutcome::Interrupted, vec![(4220, Interruption)])
            } else {
                (failure, vec![])
            };
            assert_eq!(out.outcomes(), [first, TurnOutcome::Completed], "{label}");
            assert_eq!(overlaps(&out, 0), decided, "{label}");
            assert_eq!(out.starts(), [1100, at.clamp(3300, 4220)], "{label}");
            let (_, turn, _, trace) = out.turns().remove(1);
            let last = out.transcripts(turn).last().copied();
            assert_eq!(last, Some((answered, TextKind::Final, "stop")), "{label}");
            let said = [("hi", false), ("stop", false)];
            assert_eq!(out.history(), [&said[..], &WHOLE[1..]].concat(), "{label}");
            assert_eq!(trace.mark(Mark::SpeechEnd), Some(ms(3500)), "{label}");
            let heard = (at.min(3300) - 2880) as usize * 16;
            assert_eq!(out.loud(), heard + 2 * PHRASE, "{label}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_user_who_is_speaking_when_the_reply_fails_is_heard_to_the_end() {
    for (setup, failure) in failing(3400) {
        let early = vec![(50, Ok(partial("sto")))];
        let stt = hearing(early, vec![(50, Ok(heard("stop it now")))]);
        let out = Setup {
            stt: stt.clone(),
            speech: vec![(1000, 2000), (3200, 5000)],
            ..setup
        }
        .run(9000)
        .await;
        assert_eq!(out.outcomes(), [failure, TurnOutcome::Completed]);
        let transcripts = [
            (3400, TextKind::Partial, "sto"),
            (5650, TextKind::Partial, "stop it now"),
            (5650, TextKind::Final, "stop it now"),
        ];
        assert_eq!(out.transcripts(1), transcripts);
        let at_once: Vec<_> = out.events.iter().filter(|event| event.0 == 3400).collect();
        assert!(matches!(
            at_once[..],
            [
                (_, EngineEvent::TurnEnded { .. }),
                (_, EngineEvent::TurnStarted { .. }),
                (_, EngineEvent::Transcript { .. }),
            ]
        ));
        assert_eq!((stt.runs.started(), stt.runs.live()), (2, 0));
    }
}

#[tokio::test(start_paused = true)]
async fn a_cough_over_a_reply_that_fails_is_a_turn_without_words() {
    for (setup, failure) in failing(3400) {
        let out = Setup {
            stt: hears(""),
            speech: vec![(1000, 2000), (3200, 3300)],
            ..setup
        }
        .run(9000)
        .await;
        assert_eq!(out.outcomes(), [failure, TurnOutcome::NoSpeech]);
        assert_eq!(out.turns()[1].0, 3960);
        assert_eq!(out.history(), [("hi", false)]);
    }
}

#[tokio::test(start_paused = true)]
async fn speech_that_waited_is_the_next_turn_if_the_reply_fails() {
    // The reply pauses at 6210 ms, and its middle fails at 6500 ms. The first run gets the speech up
    // to 5300 ms, 2.5 s after it was confirmed. If its end is not confirmed by then, which takes
    // 320 ms, a second run hears "hi" in the rest.
    for (until, said) in [
        (4000, "stop"),
        (4980, "stop"),
        (4990, "stop hi"),
        (5290, "stop hi"),
        (5300, "stop hi"),
        (5310, "stop hi"),
        (6100, "stop hi"),
        (7000, "stop hi"),
    ] {
        let late = |audio| words(audio, vec![], vec![(1000, Ok(heard("stop")))]);
        let out = Setup {
            mid: mid_with(|| fails_after(150)),
            ..waited(2700, until, late)
        }
        .run(12_000)
        .await;
        let failed = TurnOutcome::Failed {
            stage: EngineStage::Mid,
            error: backend("broken"),
        };
        assert_eq!(out.outcomes(), [failed, TurnOutcome::Completed], "{until}");
        assert_eq!(out.starts(), [1100, 6500]);
        assert_eq!(out.history()[1], (said, false), "{until}");
        let trace = out.turns()[1].3;
        assert_eq!(trace.mark(Mark::SpeechEnd), Some(ms(until)));
    }
}

#[tokio::test(start_paused = true)]
async fn the_run_after_one_that_ended_in_a_pause_plays_normally() {
    for drops in [false, true] {
        // The first run ends at 3500 ms, during a pause. The turn from 5000 ms on is in the second.
        let mut device = FakeDevice::new(DeviceConfig::new(RATE, FRAME))
            .with_recording()
            .with_input_fn(|index| match index / 16 {
                1000..2000 | 3200..3500 | 5000..6000 => 0.5,
                _ => 0.0,
            });
        let mut audio = AudioEngine::start(&mut device, EngineConfig::default()).unwrap();
        let playback = audio.playback();
        let tts = counted_tts(PHRASE);
        let mut engine =
            Engine::new(hears_forever(), replying_mid(), tts, LoudVad, options()).unwrap();
        let world = async {
            loop {
                device.advance(ms(10));
                sleep(ms(10)).await;
            }
        };
        let runs = async {
            let stop = CancelToken::new();
            let end = async {
                sleep(ms(3500)).await;
                assert!(playback.is_paused());
                if !drops {
                    stop.cancel();
                    std::future::pending::<()>().await;
                }
            };
            let history = tokio::select! {
                history = engine.run(&mut audio, &stop, |_| {}) => Some(history.unwrap()),
                () = end => None,
            };
            assert_eq!(history.is_none(), drops);
            assert_eq!((playback.is_paused(), playback.is_empty()), (false, true));
            let mut outcomes = Vec::new();
            let on_event = |event| {
                if let EngineEvent::TurnEnded { outcome, .. } = event {
                    outcomes.push(outcome);
                }
            };
            let never = CancelToken::new();
            let run = engine.run(&mut audio, &never, on_event);
            assert!(timeout(ms(6000), run).await.is_err());
            outcomes
        };
        let outcomes = tokio::select! {
            biased;
            () = world => unreachable!(),
            outcomes = runs => outcomes,
        };
        assert_eq!(outcomes, [TurnOutcome::Completed]);
        let loud = device.output().iter().filter(|s| **s > 0.1).count();
        assert!(loud > 2 * PHRASE && loud < 3 * PHRASE, "{loud}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_microphone_that_stops_in_a_pause_ends_the_turn() {
    let out = Setup {
        device_dies: 3400,
        options: options().with_capture_limit(ms(700)),
        ..over(6000, hears_forever())
    }
    .run(9000)
    .await;
    assert_eq!(out.outcomes(), [timed_out(EngineStage::Capture, 700)]);
    assert_eq!(out.turns()[0].0, 4100);
}

#[tokio::test(start_paused = true)]
async fn audio_lost_over_a_reply_ends_it_only_if_the_user_is_speaking() {
    let lost = TurnOutcome::Failed {
        stage: EngineStage::Capture,
        error: backend("32160 samples of audio were lost"),
    };
    // The sound is confirmed at 3300 ms and its audio closes at 3620 ms.
    for (at, outcome) in [
        (3100, TurnOutcome::Completed),
        (3400, lost),
        (3650, TurnOutcome::Completed),
    ] {
        let out = Setup {
            burst: Some((at, TOO_MUCH)),
            ..over(3300, hears(""))
        }
        .run(9000)
        .await;
        let reported = usize::from(outcome == TurnOutcome::Completed);
        assert_eq!(out.capture_lost().len(), reported, "{at}");
        assert_eq!(out.outcomes(), [outcome], "{at}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_detector_error_over_a_reply_ends_it_only_if_the_user_is_speaking() {
    let input: [fn(u64) -> f32; 2] = [
        |index| match index / 16 {
            1000..2000 => 0.5,
            3400..3500 => f32::NAN,
            _ => 0.0,
        },
        |index| match index / 16 {
            1000..2000 | 3200..3400 => 0.5,
            3400..3500 => f32::NAN,
            _ => 0.0,
        },
    ];
    for (input, speaking) in input.into_iter().zip([false, true]) {
        let out = Setup {
            input: Some(input),
            ..over(0, hears(""))
        }
        .run(9000)
        .await;
        let is_report = |e: &EngineEvent| matches!(e, EngineEvent::VadFailed { .. });
        let reports = out.events.iter().filter(|(_, e)| is_report(e)).count();
        assert_eq!(reports, usize::from(!speaking));
        let stage = EngineStage::Vad;
        let failed =
            matches!(out.outcomes()[..], [TurnOutcome::Failed { stage: s, .. }] if s == stage);
        assert_eq!(failed, speaking);
    }
}
