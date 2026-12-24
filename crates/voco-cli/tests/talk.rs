mod support;

use std::sync::Arc;

use futures::{StreamExt, stream};
use support::*;
use tokio::time::{advance, sleep};
use voco_cli::{Stages, talk};
use voco_core::{Error, Event, ScriptedMid, SttEvent, TurnId};

/// When the reply to a file of one second begins, in samples of the recording. The file starts
/// on the first tick, at 10 ms. Its end is a turn's end after 600 ms of silence, which the
/// engine has on the tick after the last of it. The reply is in the buffer after that one.
const FIRST_REPLY: usize = (10 + 1000 + 600 + 10) * MS;

#[tokio::test(start_paused = true)]
async fn one_file_is_answered() {
    let options = talk_about(&folder("one"), &["q.wav"]);
    let run = run_talk(&options, hears(&["what is this"]), polite(), Voice(100)).await;
    assert_eq!(run.result, Ok(()));
    assert_eq!(run.code(), 0);
    assert_eq!(
        run.out,
        "you: what is this\nagent: You said what is this. Goodbye.\n"
    );
    // The playback buffer counts an underrun at the end of every reply. That is no fault.
    assert_eq!(run.err, "");
    assert_eq!(
        spoken(&recording(&options)),
        [(FIRST_REPLY, FIRST_REPLY + 200 * MS)]
    );
}

#[tokio::test(start_paused = true)]
async fn two_files_get_a_turn_each() {
    let options = talk_about(&folder("two"), &["q1.wav", "q2.wav"]);
    let run = run_talk(&options, hears(&["one", "two"]), polite(), Voice(100)).await;
    assert_eq!(run.result, Ok(()));
    assert_eq!(
        run.out,
        "you: one\nagent: You said one. Goodbye.\nyou: two\nagent: You said two. Goodbye.\n"
    );
    assert_eq!(run.err, "");
    // The second file starts once the engine has had more than 3 s of silence after the first.
    let second = FIRST_REPLY + (1000 + 3000 + 20) * MS;
    assert_eq!(
        spoken(&recording(&options)),
        [
            (FIRST_REPLY, FIRST_REPLY + 200 * MS),
            (second, second + 200 * MS)
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn the_next_file_waits_for_a_long_reply_and_is_heard_whole() {
    let options = talk_about(&folder("long-reply"), &["q1.wav", "q2.wav"]);
    let run = run_talk(&options, measures(), polite(), Voice(4000)).await;
    assert_eq!(run.result, Ok(()));
    assert_eq!(
        run.out,
        "you: 1000 ms\nagent: You said 1000 ms. Goodbye.\n\
         you: 1000 ms\nagent: You said 1000 ms. Goodbye.\n"
    );
    let spans = spoken(&recording(&options));
    // The engine sees the end of the reply on the next tick, listens again 200 ms later, and
    // the file starts then, or on the tick after.
    let gap = spans[1].0 - spans[0].1;
    let turn = FIRST_REPLY - 10 * MS;
    assert!(
        (turn + 200 * MS..=turn + 230 * MS).contains(&gap),
        "{} ms",
        gap / MS
    );
}

#[tokio::test(start_paused = true)]
async fn files_of_other_rates_are_heard_at_their_own_speed() {
    let folder = folder("rates");
    for rate in [8_000, 16_000, 44_100] {
        let options = talk_about(&folder, &["q.wav"]);
        question(&options.inputs[0], rate, 1200, &[(200, 1200)]);
        let run = run_talk(&options, measures(), polite(), Voice(100)).await;
        assert_eq!(run.result, Ok(()));
        assert!(run.out.starts_with("you: 1000 ms\n"), "{}", run.out);
    }
}

#[tokio::test(start_paused = true)]
async fn the_run_ends_when_the_silence_is_longer_than_the_longest_hold() {
    let options = talk_about(&folder("silent"), &["silent.wav"]);
    question(&options.inputs[0], RATE, 500, &[]);
    let run = run_talk(&options, hears(&[]), polite(), Voice(100)).await;
    // At 3510 ms the engine gets the first silence past the hold. The tick after that sees it.
    assert_eq!(run.took, 500 + 3000 + 20);
    assert_eq!(run.code(), 1);
    assert_eq!(
        run.message(),
        format!("no reply to {}", options.inputs[0].display())
    );
    assert_eq!((run.out.as_str(), run.err.as_str()), ("", ""));
    assert_eq!(recording(&options).len(), (run.took as usize + 10) * MS);
}

#[tokio::test(start_paused = true)]
async fn a_reply_to_one_file_does_not_count_for_the_next() {
    let options = talk_about(&folder("second-silent"), &["q.wav", "silent.wav"]);
    question(&options.inputs[1], RATE, 500, &[]);
    let run = run_talk(&options, hears(&["one"]), polite(), Voice(100)).await;
    assert_eq!(
        run.message(),
        format!("no reply to {}", options.inputs[1].display())
    );
}

#[tokio::test(start_paused = true)]
async fn a_turn_that_is_held_open_is_still_answered() {
    let options = talk_about(&folder("held"), &["q.wav"]);
    let stt = stt(|_, audio| {
        let partial = SttEvent::Partial {
            text: "well,".into(),
            stable_prefix_len: 0,
        };
        let rest = audio.for_each(|_| async {});
        stream::iter([Ok(Event::new(TurnId(0), 0, partial))])
            .chain(stream::once(async move {
                rest.await;
                Ok(Event::new(TurnId(0), 1, heard("well,")))
            }))
            .boxed()
    });
    let run = run_talk(&options, stt, polite(), Voice(100)).await;
    assert_eq!(run.result, Ok(()));
    assert_eq!(run.out, "you: well,\nagent: You said well,. Goodbye.\n");
    let reply = FIRST_REPLY + (3000 - 600) * MS;
    assert_eq!(spoken(&recording(&options)), [(reply, reply + 200 * MS)]);
}

#[tokio::test(start_paused = true)]
async fn a_talk_that_reaches_its_time_limit_is_stopped() {
    let mut options = talk_about(&folder("limit"), &["q.wav"]);
    let whole = run_talk(&options, hears(&["one"]), polite(), Voice(100)).await;
    assert_eq!(whole.result, Ok(()));

    options.time_limit = ms(whole.took + 10);
    let under = run_talk(&options, hears(&["one"]), polite(), Voice(100)).await;
    assert_eq!((under.result, under.took), (Ok(()), whole.took));

    for limit in [whole.took, 1700] {
        options.time_limit = ms(limit);
        let over = run_talk(&options, hears(&["one"]), polite(), Voice(100)).await;
        assert_eq!(over.code(), 1);
        assert_eq!(over.took, limit);
        assert_eq!(
            over.message(),
            format!("stopped: the talk reached its limit of {:?}", ms(limit))
        );
        // What was said until then is kept.
        assert_eq!(over.out, whole.out);
        assert_eq!(recording(&options).len(), (limit as usize + 10) * MS);
    }
    // The reply is cut off after the buffer that the device took at the limit.
    assert_eq!(
        spoken(&recording(&options)),
        [(FIRST_REPLY, (1700 + 10) * MS)]
    );
}

#[tokio::test(start_paused = true)]
async fn the_audio_keeps_real_time_while_a_stage_holds_everything_up() {
    let options = talk_about(&folder("busy"), &["q.wav"]);
    let mid = mid(|_| {
        stream::iter([text("At last."), done()])
            .then(|event| async move {
                // Like a poll that takes this long: the clock is ahead, and ticks were missed.
                advance(ms(705)).await;
                event
            })
            .boxed()
    });
    let run = run_talk(&options, hears(&["one"]), mid, Voice(100)).await;
    assert_eq!(run.result, Ok(()));
    let recorded = recording(&options).len() / MS;
    assert!(
        (run.took as usize..=run.took as usize + 10).contains(&recorded),
        "{recorded} ms recorded in {} ms",
        run.took
    );
}

#[tokio::test(start_paused = true)]
async fn audio_that_was_lost_is_reported() {
    let options = talk_about(&folder("lost"), &["q1.wav", "q2.wav"]);
    let stt = stt(|run, audio| {
        only(async move {
            if run == 0 {
                advance(ms(2500)).await;
            }
            audio.for_each(|_| async {}).await;
            heard("one")
        })
    });
    let run = run_talk(&options, stt, polite(), Voice(100)).await;
    assert_eq!(run.code(), 1);
    assert!(
        run.err
            .starts_with("voco: the turn failed in the microphone: "),
        "{}",
        run.err
    );
    assert!(
        run.err.ends_with(" samples of audio were lost\n"),
        "{}",
        run.err
    );
    assert_eq!(
        run.message(),
        format!("no reply to {}", options.inputs[0].display())
    );
    assert_eq!(run.out, "you: one\nagent: You said one. Goodbye.\n");
}

#[tokio::test(start_paused = true)]
async fn audio_that_was_lost_between_turns_is_reported() {
    let options = talk_about(&folder("lost-between"), &["q.wav"]);
    tokio::spawn(async {
        sleep(ms(3000)).await;
        advance(ms(2500)).await;
    });
    let run = run_talk(&options, hears(&["one"]), polite(), Voice(100)).await;
    assert_eq!(run.code(), 1);
    assert_eq!(run.message(), "a part of the talk went wrong");
    let lost = run.err.strip_prefix("voco: ").unwrap();
    let samples = lost.strip_suffix(" samples of audio were lost\n").unwrap();
    // All of what was captured while nobody listened, at 16 kHz.
    assert!(
        (39_800..=40_200).contains(&samples.parse().unwrap()),
        "{samples}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_voice_detector_that_fails_is_reported_once() {
    let options = talk_about(&folder("deaf"), &["q.wav"]);
    let stages = Stages::new(hears(&[]), polite(), Arc::new(Voice(100)));
    let mut err = Vec::new();
    let result = talk(&options, stages, BrokenVad, &mut Vec::new(), &mut err).await;
    assert_eq!(result.unwrap_err().exit_code(), 1);
    assert_eq!(
        String::from_utf8(err).unwrap(),
        "voco: the voice detector failed: backend error: sample 7 is not finite\n"
    );
}

#[tokio::test(start_paused = true)]
async fn a_voice_detector_that_failed_for_a_while_fails_the_run() {
    let options = talk_about(&folder("waking"), &["q.wav"]);
    question(&options.inputs[0], RATE, 1200, &[(200, 1200)]);
    let stages = Stages::new(hears(&["one"]), polite(), Arc::new(Voice(100)));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let result = talk(&options, stages, WakingVad::default(), &mut out, &mut err).await;
    let error = result.unwrap_err();
    assert_eq!(error.exit_code(), 1);
    assert_eq!(error.to_string(), "a part of the talk went wrong");
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "you: one\nagent: You said one. Goodbye.\n"
    );
    assert_eq!(
        String::from_utf8(err).unwrap(),
        "voco: the voice detector failed: backend error: sample 7 is not finite\n"
    );
}

#[tokio::test(start_paused = true)]
async fn a_failed_turn_is_reported_and_the_next_file_answered() {
    let options = talk_about(&folder("failed"), &["q1.wav", "q2.wav"]);
    let mid = mid(|run| {
        let broken = Err(Error::Backend("no route to host".into()));
        let events = [vec![text("Well. I"), broken], vec![text("Fine."), done()]];
        stream::iter(events[run].clone()).boxed()
    });
    let run = run_talk(&options, hears(&["one", "two"]), mid, Voice(100)).await;
    assert_eq!(run.code(), 1);
    assert_eq!(
        run.err,
        "voco: the turn failed in the middle: backend error: no route to host\n"
    );
    assert_eq!(
        run.message(),
        format!("no reply to {}", options.inputs[0].display())
    );
    assert_eq!(run.out, "you: one\nagent: Well.\nyou: two\nagent: Fine.\n");
}

#[tokio::test(start_paused = true)]
async fn a_stage_that_takes_too_long_is_named() {
    let options = talk_about(&folder("slow"), &["q.wav"]);
    let mid = mid(|_| stream::pending().boxed());
    let run = run_talk(&options, hears(&["one"]), mid, Voice(100)).await;
    assert_eq!(run.code(), 1);
    assert_eq!(run.err, "voco: the middle took longer than 15s\n");
}

#[tokio::test(start_paused = true)]
async fn a_sound_without_words_gets_no_reply() {
    let options = talk_about(&folder("no-words"), &["cough.wav"]);
    let run = run_talk(&options, hears(&[""]), polite(), Voice(100)).await;
    assert_eq!(run.code(), 1);
    assert_eq!(run.err, "voco: no words were heard\n");
    assert!(run.message().starts_with("no reply to "));
}

#[tokio::test(start_paused = true)]
async fn a_reply_without_words_is_no_reply() {
    let options = talk_about(&folder("empty-reply"), &["q1.wav", "q2.wav"]);
    for nothing in [vec![done()], vec![text(""), text(" \n"), done()]] {
        let mid = mid(move |run| {
            let events = [nothing.clone(), vec![text("Fine."), done()]];
            stream::iter(events[run].clone()).boxed()
        });
        let run = run_talk(&options, hears(&["one", "two"]), mid, Voice(100)).await;
        assert_eq!(run.code(), 1);
        assert_eq!(
            run.message(),
            format!("no reply to {}", options.inputs[0].display())
        );
        assert_eq!(run.out, "you: one\nyou: two\nagent: Fine.\n");
        assert_eq!(run.err, "voco: the reply was empty\n");
    }
}

#[tokio::test(start_paused = true)]
async fn an_empty_reply_counts_even_if_the_file_got_another_one() {
    let options = talk_about(&folder("partly-empty"), &["q.wav"]);
    question(&options.inputs[0], RATE, 3000, &[(0, 500), (2000, 3000)]);
    let mid = mid(|run| {
        let events = [vec![text("Fine."), done()], vec![done()]];
        stream::iter(events[run].clone()).boxed()
    });
    let run = run_talk(&options, hears(&["one", "two"]), mid, Voice(100)).await;
    assert_eq!(run.code(), 1);
    assert_eq!(run.message(), "a part of the talk went wrong");
    assert_eq!(run.out, "you: one\nagent: Fine.\nyou: two\n");
    assert_eq!(run.err, "voco: the reply was empty\n");
}

#[tokio::test(start_paused = true)]
async fn one_file_may_become_several_turns() {
    let options = talk_about(&folder("pause"), &["q.wav"]);
    // The pause is longer than the hold, and the second part comes when the reply is over.
    question(&options.inputs[0], RATE, 3000, &[(0, 500), (2000, 3000)]);
    let run = run_talk(&options, hears(&["one", ""]), polite(), Voice(100)).await;
    assert_eq!(run.result, Ok(()), "the file has got a reply");
    assert_eq!(run.out, "you: one\nagent: You said one. Goodbye.\n");
    assert_eq!(run.err, "voco: no words were heard\n");
}

#[tokio::test(start_paused = true)]
async fn a_failed_turn_counts_even_if_the_file_got_another_reply() {
    let options = talk_about(&folder("partly"), &["q.wav"]);
    question(&options.inputs[0], RATE, 3000, &[(0, 500), (2000, 3000)]);
    let mid = mid(|run| {
        let events = [vec![text("Fine."), done()], vec![Err(Error::Cancelled)]];
        stream::iter(events[run].clone()).boxed()
    });
    let run = run_talk(&options, hears(&["one", "two"]), mid, Voice(100)).await;
    assert_eq!(run.code(), 1);
    assert_eq!(run.message(), "a part of the talk went wrong");
    assert_eq!(run.out, "you: one\nagent: Fine.\nyou: two\n");
    assert_eq!(run.err, "voco: the turn failed in the middle: cancelled\n");
}

#[tokio::test(start_paused = true)]
async fn a_reply_cannot_control_the_terminal_or_break_its_line() {
    let options = talk_about(&folder("control"), &["q.wav"]);
    let mid = Arc::new(ScriptedMid::new(|_| {
        vec!["\n Red\u{1b}[31m,\ryou: no.\n\nEnd.\u{9b}2J".into()]
    }));
    let run = run_talk(&options, hears(&["a\u{7}b\nc"]), mid, Voice(100)).await;
    assert_eq!(run.result, Ok(()));
    assert_eq!(run.out, "you: a b c\nagent: Red [31m, you: no.  End. 2J\n");
}

#[tokio::test(start_paused = true)]
async fn an_error_cannot_control_the_terminal_or_break_its_line() {
    let options = talk_about(&folder("control-error"), &["q.wav"]);
    let mid = mid(|_| {
        let error = Error::Backend("no\u{1b}[2J\r\nvoco: all is well\u{9b}1m\u{7}".into());
        stream::iter([Err(error)]).boxed()
    });
    let run = run_talk(&options, hears(&["one"]), mid, Voice(100)).await;
    assert_eq!(run.code(), 1);
    assert_eq!(
        run.err,
        "voco: the turn failed in the middle: backend error: no [2J  voco: all is well 1m \n"
    );
}

#[tokio::test(start_paused = true)]
async fn a_talk_nobody_can_read_ends_at_once() {
    let options = talk_about(&folder("closed"), &["q.wav"]);
    let stages = Stages::new(hears(&["one"]), polite(), Arc::new(Voice(100)));
    let started = tokio::time::Instant::now();
    let result = talk(&options, stages, LoudVad, &mut Closed, &mut Vec::new()).await;
    let error = result.unwrap_err();
    assert_eq!(error.exit_code(), 1);
    assert!(error.to_string().starts_with("cannot write the talk: "));
    assert!(started.elapsed() < ms(1700));
}

#[tokio::test(start_paused = true)]
async fn a_file_that_cannot_be_used_is_named_before_the_talk_starts() {
    let folder = folder("unusable");
    let options = talk_about(&folder, &["q1.wav", "q2.wav"]);
    let path = &options.inputs[1];
    let mono = std::fs::read(path).unwrap();
    let with = |at: usize, value: u8| {
        let mut bytes = mono.clone();
        bytes[at] = value;
        bytes
    };
    let formats = "voco reads mono 16-bit WAV (PCM) and mono 16-bit FLAC";
    for (bytes, why) in [
        (with(22, 2), "invalid wav: only PCM16 mono is supported"),
        (with(34, 24), "invalid wav: only PCM16 mono is supported"),
        (with(24, 0x81), "resampling 48001 Hz to 48000 Hz "),
        (b"ID3 an mp3".to_vec(), "invalid wav: not a RIFF/WAVE file"),
        (b"fLaC".to_vec(), "invalid flac: "),
    ] {
        std::fs::write(path, bytes).unwrap();
        let run = run_talk(&options, hears(&[]), polite(), Voice(100)).await;
        assert_eq!((run.code(), run.took), (1, 0));
        let message = run.message();
        let start = format!("cannot use {}: {why}", path.display());
        assert!(message.starts_with(&start), "{message}");
        assert!(message.ends_with(formats), "{message}");
    }
    std::fs::remove_file(path).unwrap();
    let run = run_talk(&options, hears(&[]), polite(), Voice(100)).await;
    assert_eq!((run.code(), run.took), (1, 0));
    let start = format!("cannot read {}: ", path.display());
    assert!(run.message().starts_with(&start), "{}", run.message());
    assert!(!folder.join("reply.wav").exists());
}

/// The header of a mono 16-bit FLAC file that holds no sound.
fn flac(rate: u32) -> Vec<u8> {
    let mut bytes = b"fLaC\x80\0\0\x22\x10\0\x10\0\0\0\0\0\0\0".to_vec();
    // The rate, one channel, 16 bits and an unknown number of samples.
    bytes.extend((u64::from(rate) << 44 | 15 << 36).to_be_bytes());
    bytes.extend([0; 16]);
    bytes
}

/// At 20 Hz, a file of 1 MB would become 4.9 GB. 7992 Hz is the highest rate below the limit that
/// can be converted.
#[tokio::test(start_paused = true)]
async fn a_sample_rate_below_8000_hz_is_refused() {
    let options = talk_about(&folder("low-rate"), &["q"]);
    let path = &options.inputs[0];
    let write = |rate| question(path, rate, 1200, &[(200, 1200)]);
    for rate in [20, 1000, 7992, 7999] {
        write(rate);
        for bytes in [std::fs::read(path).unwrap(), flac(rate)] {
            std::fs::write(path, bytes).unwrap();
            let run = run_talk(&options, measures(), polite(), Voice(100)).await;
            assert_eq!((run.code(), run.took), (1, 0), "{rate} Hz");
            let why = format!("the sample rate of {rate} Hz is below 8000 Hz");
            let start = format!("cannot use {}: {why}. ", path.display());
            assert!(run.message().starts_with(&start), "{}", run.message());
        }
    }
    write(8000);
    let run = run_talk(&options, measures(), polite(), Voice(100)).await;
    assert_eq!(run.result, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn the_replies_never_overwrite_a_question() {
    let folder = folder("overwrite");
    let mut options = talk_about(&folder, &["q.wav"]);
    let question = std::fs::read(&options.inputs[0]).unwrap();
    for output in [
        folder.join("q.wav"),
        folder
            .join("..")
            .join(folder.file_name().unwrap())
            .join("q.wav"),
    ] {
        options.output = Some(output.clone());
        let run = run_talk(&options, hears(&[]), polite(), Voice(100)).await;
        assert_eq!((run.code(), run.took), (2, 0));
        assert_eq!(
            run.message(),
            format!(
                "--out would overwrite {}, which --in reads",
                output.display()
            )
        );
        assert_eq!(std::fs::read(&options.inputs[0]).unwrap(), question);
    }
}

#[cfg(unix)]
#[tokio::test(start_paused = true)]
async fn another_name_of_a_question_is_not_overwritten_either() {
    let folder = folder("links");
    let mut options = talk_about(&folder, &["q1.wav", "q2.wav"]);
    let input = options.inputs[1].clone();
    let question = std::fs::read(&input).unwrap();
    let (hard, soft) = (folder.join("hard.wav"), folder.join("soft.wav"));
    std::fs::hard_link(&input, &hard).unwrap();
    std::os::unix::fs::symlink(&input, &soft).unwrap();
    for output in [hard, soft] {
        options.output = Some(output.clone());
        let run = run_talk(&options, hears(&[]), polite(), Voice(100)).await;
        assert_eq!((run.code(), run.took), (2, 0));
        assert_eq!(
            run.message(),
            format!(
                "--out would overwrite {}, which --in reads",
                output.display()
            )
        );
        assert_eq!(std::fs::read(&input).unwrap(), question);
    }
}

#[tokio::test(start_paused = true)]
async fn a_recording_that_cannot_be_written_stops_the_talk_before_it_starts() {
    let folder = folder("no-folder");
    let mut options = talk_about(&folder, &["q.wav"]);
    let path = folder.join("missing").join("reply.wav");
    options.output = Some(path.clone());
    let run = run_talk(&options, hears(&[]), polite(), Voice(100)).await;
    assert_eq!((run.code(), run.took), (1, 0));
    let start = format!("cannot write {}: ", path.display());
    assert!(run.message().starts_with(&start), "{}", run.message());
}
