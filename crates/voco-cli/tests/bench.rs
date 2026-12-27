//! The latency report of `voco bench`: scripted delays on the paused clock, which give exact
//! times, and the program itself.
#![allow(clippy::panic, clippy::unwrap_used)]

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures::stream::{self, BoxStream};
use futures::{FutureExt, StreamExt};
use support::*;
use tokio::time::{Instant, sleep};
use voco_cli::{BenchOptions, CliError, Command, Stages, bench, parse};
use voco_core::{
    CancelToken, Capabilities, Error, Event, EventStream, Mid, MidInput, ScriptedMid, Stt, Tts,
    TtsInput, TtsOutput,
};
use voco_testdata::{Cache, LicenseAllowList, LoadedClip, Manifest, NoFetcher, Store, sha256_hex};

const CREDIT: &str = "Clips made for a test, CC0";

/// Speech in the given spans of milliseconds, in a clip of the given length.
type Shape<'a> = (u32, &'a [(u32, u32)]);
const SECOND: Shape = (1000, &[(0, 1000)]);

/// Clips `clip-1`, `clip-2` and so on, from a cache of the test's own.
fn clips(test: &str, shapes: &[Shape]) -> Vec<LoadedClip> {
    let folder = folder(test);
    let dataset = folder.join("made");
    fs::create_dir_all(&dataset).unwrap();
    let mut manifest = format!(
        "schema = 1\n[[dataset]]\nid = \"made\"\nname = \"Made\"\nlicense = \"CC0-1.0\"\n\
         license_url = \"https://x.test\"\nsource_url = \"https://x.test\"\n\
         attribution = \"{CREDIT}\"\n"
    );
    for (n, (total, loud)) in (1..).zip(shapes) {
        let path = dataset.join(format!("{n}.wav"));
        question(&path, RATE, *total, loud);
        let sha256 = sha256_hex(&fs::read(&path).unwrap());
        manifest += &format!(
            "[[dataset.clip]]\nid = \"clip-{n}\"\npath = \"{n}.wav\"\n\
             url = \"https://x.test/{n}.wav\"\nsha256 = \"{sha256}\"\nsample_rate = {RATE}\n"
        );
    }
    let manifest = Manifest::parse(&manifest).unwrap();
    let allowed = LicenseAllowList::new(["CC0-1.0"]);
    let store = Store::new(manifest, Cache::new(folder), allowed, NoFetcher);
    (1..=shapes.len())
        .map(|n| store.load(&format!("clip-{n}")).unwrap())
        .collect()
}

fn options(more: &[&str]) -> BenchOptions {
    let line = ["bench", "--mid", "echo", "--hardware", "my desk"];
    match parse([&line, more].concat()).unwrap() {
        Command::Bench(options) => options,
        other => panic!("{other:?}"),
    }
}

async fn run_bench(
    options: &BenchOptions,
    clips: &[LoadedClip],
    stt: Arc<dyn Stt>,
    mid: Arc<dyn Mid>,
    tts: Arc<dyn Tts>,
) -> Outcome {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let started = Instant::now();
    let stages = Stages::new(stt, mid, tts);
    let result = bench(options, stages, LoudVad, clips, &mut out, &mut err).await;
    Outcome {
        result,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
        took: started.elapsed().as_millis() as u64,
    }
}

/// The delays of turn `n` in milliseconds: the last words after the end of the turn, the first
/// text after the request, and the first audio after the first text. No stage has the same delay
/// twice, and none of them rises or falls from turn to turn.
fn delays(n: usize) -> [u64; 3] {
    let order = [7, 2, 10, 5, 1, 9, 3, 8, 4, 6][n];
    [order * 10, (11 - order) * 20, order * 3 % 11 * 10 + 5]
}

fn slow_stt() -> Arc<dyn Stt> {
    stt(|run, audio| {
        only(async move {
            audio.for_each(|_| async {}).await;
            sleep(ms(delays(run)[0])).await;
            heard("one")
        })
    })
}

fn slow_mid() -> Arc<dyn Mid> {
    mid(|run| {
        sleep(ms(delays(run)[1]))
            .map(|()| stream::iter([text("Fine."), done()]))
            .flatten_stream()
            .boxed()
    })
}

struct SlowVoice(std::sync::atomic::AtomicUsize);

impl Tts for SlowVoice {
    fn capabilities(&self) -> Capabilities {
        Voice(100).capabilities()
    }
    fn run(
        &self,
        input: BoxStream<'static, Event<TtsInput>>,
        cancel: CancelToken,
    ) -> EventStream<TtsOutput> {
        let run = self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        sleep(ms(delays(run)[2]))
            .map(move |()| Voice(100).run(input, cancel))
            .flatten_stream()
            .boxed()
    }
}

/// Runs the bench over clips with one turn each, whose delays are those of [`delays`].
async fn with_delays(test: &str, count: usize, repeat: &str) -> Outcome {
    let clips = clips(test, &vec![SECOND; count]);
    let options = options(&["--repeat", repeat]);
    let voice = Arc::new(SlowVoice(0.into()));
    run_bench(&options, &clips, slow_stt(), slow_mid(), voice).await
}

/// The part of a report from the number of turns on.
fn figures(report: &str) -> &str {
    let at = report.rfind("\n\n| Stage |").unwrap();
    &report[report[..at].rfind('\n').unwrap() + 1..]
}

/// The rows of the table that has one for each clip played.
fn plays(report: &str) -> Vec<&str> {
    let (_, table) = report
        .split_once("| Round | Clip | Turns | Not completed |\n|---|---|---|---|\n")
        .unwrap();
    table.lines().take_while(|line| !line.is_empty()).collect()
}

#[tokio::test(start_paused = true)]
async fn one_turn_is_its_own_p50_and_p90() {
    let run = with_delays("bench-one", 1, "1").await;
    assert_eq!(run.result, Ok(()));
    assert_eq!(run.err, "");
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    // 600 ms of silence end a turn. The first audio comes 70 + 80 + 105 ms later, and the device
    // takes it on its next step, which it makes every 10 ms.
    assert_eq!(
        run.out,
        format!(
            "\
# voco bench

- Program: voco {}, {build} build
- Hardware: my desk
- Speculation: off
- Sound card: none, so its own delay is not included
- Clips: {CREDIT}

| Round | Clip | Turns | Not completed |
|---|---|---|---|
| 1 | clip-1 | 1 | 0 |

1 turn, 0 not completed

| Stage | n | incomplete | p50 ms | p90 ms |
|---|---|---|---|---|
| VAD and endpointing | 1 | 0 | 600.0 | 600.0 |
| STT final after endpoint | 1 | 0 | 70.0 | 70.0 |
| LLM time to first token | 1 | 0 | 80.0 | 80.0 |
| TTS first audio | 1 | 0 | 105.0 | 105.0 |
| Total | 1 | 0 | 860.0 | 860.0 |
",
            env!("CARGO_PKG_VERSION")
        )
    );
}

#[tokio::test(start_paused = true)]
async fn the_p90_of_nine_turns_is_the_slowest() {
    let run = with_delays("bench-nine", 9, "1").await;
    assert_eq!(run.result, Ok(()));
    assert_eq!(
        figures(&run.out),
        "\
9 turns, 0 not completed

| Stage | n | incomplete | p50 ms | p90 ms |
|---|---|---|---|---|
| VAD and endpointing | 9 | 0 | 600.0 | 600.0 |
| STT final after endpoint | 9 | 0 | 50.0 | 100.0 |
| LLM time to first token | 9 | 0 | 120.0 | 200.0 |
| TTS first audio | 9 | 0 | 55.0 | 105.0 |
| Total | 9 | 0 | 820.0 | 890.0 |
"
    );
}

const TEN_TURNS: &str = "\
10 turns, 0 not completed

| Stage | n | incomplete | p50 ms | p90 ms |
|---|---|---|---|---|
| VAD and endpointing | 10 | 0 | 600.0 | 600.0 |
| STT final after endpoint | 10 | 0 | 50.0 | 90.0 |
| LLM time to first token | 10 | 0 | 100.0 | 180.0 |
| TTS first audio | 10 | 0 | 55.0 | 95.0 |
| Total | 10 | 0 | 820.0 | 870.0 |
";

#[tokio::test(start_paused = true)]
async fn the_p90_of_ten_turns_is_the_second_slowest() {
    let run = with_delays("bench-ten", 10, "1").await;
    assert_eq!(run.result, Ok(()));
    assert_eq!(figures(&run.out), TEN_TURNS);
}

#[tokio::test(start_paused = true)]
async fn the_turns_of_every_round_are_counted_together() {
    let run = with_delays("bench-rounds", 5, "2").await;
    assert_eq!(run.result, Ok(()));
    let expected: Vec<_> = (1..=2)
        .flat_map(|round| (1..=5).map(move |clip| format!("| {round} | clip-{clip} | 1 | 0 |")))
        .collect();
    assert_eq!(plays(&run.out), expected);
    assert_eq!(run.out.matches("\n- Clips: ").count(), 1);
    assert_eq!(figures(&run.out), TEN_TURNS);
}

#[tokio::test(start_paused = true)]
async fn a_clip_may_become_several_turns_and_is_a_conversation_of_its_own() {
    let pause = (3000, &[(0, 500), (2000, 3000)][..]);
    let clips = clips("bench-pause", &[pause, SECOND]);
    let mid = Arc::new(ScriptedMid::new(|_| vec!["Fine.".into()]));
    let run = run_bench(
        &options(&[]),
        &clips,
        hears(&["one", "two", "three"]),
        mid.clone(),
        Arc::new(Voice(100)),
    )
    .await;
    assert_eq!(run.result, Ok(()));
    assert_eq!(
        plays(&run.out),
        ["| 1 | clip-1 | 2 | 0 |", "| 1 | clip-2 | 1 | 0 |"]
    );
    assert!(figures(&run.out).starts_with("3 turns, 0 not completed\n"));
    // The second turn is told the first. The next clip is not told of them.
    let told = mid.requests();
    let told = told.iter().map(|input| match input {
        MidInput::History(_) => "history",
        MidInput::UserText { text, .. } => text,
        other => panic!("{other:?}"),
    });
    assert_eq!(told.collect::<Vec<_>>(), ["one", "history", "two", "three"]);
}

/// What `voco bench` says when `clips` had no reply.
fn no_reply(clips: &str) -> String {
    format!(
        "{clips} clips played got no reply that was played to its end. The lines above name what \
         failed. A clip with 0 turns in the table was not heard as speech"
    )
}

#[tokio::test(start_paused = true)]
async fn turns_that_were_not_completed_are_counted_and_named() {
    let clips = clips("bench-incomplete", &[SECOND; 4]);
    let mid = mid(|run| match run {
        0 => stream::iter([Err(Error::Backend("no route to host".into()))]).boxed(),
        1 => stream::pending().boxed(),
        _ => stream::iter([text("Fine."), done()]).boxed(),
    });
    let stt = hears(&["one", "", "three", "four"]);
    let run = run_bench(&options(&[]), &clips, stt, mid, Arc::new(Voice(100))).await;
    assert_eq!(run.code(), 1);
    assert_eq!(run.message(), no_reply("3 of the 4"));
    assert_eq!(
        run.err,
        "voco: clip-1: the turn failed in the middle: backend error: no route to host\n\
         voco: clip-2: no words were heard\n\
         voco: clip-3: the middle took longer than 15s\n"
    );
    assert_eq!(
        plays(&run.out),
        [
            "| 1 | clip-1 | 1 | 1 |",
            "| 1 | clip-2 | 1 | 1 |",
            "| 1 | clip-3 | 1 | 1 |",
            "| 1 | clip-4 | 1 | 0 |"
        ]
    );
    assert_eq!(
        figures(&run.out),
        "\
4 turns, 3 not completed

| Stage | n | incomplete | p50 ms | p90 ms |
|---|---|---|---|---|
| VAD and endpointing | 4 | 0 | 600.0 | 600.0 |
| STT final after endpoint | 4 | 0 | 0.0 | 0.0 |
| LLM time to first token | 1 | 2 | 0.0 | 0.0 |
| TTS first audio | 1 | 0 | 0.0 | 0.0 |
| Total | 1 | 3 | 610.0 | 610.0 |
"
    );
}

#[tokio::test(start_paused = true)]
async fn turns_that_fail_beside_a_completed_one_fail_the_run_even_if_the_next_clip_goes_well() {
    let pauses = (5000, &[(0, 500), (2000, 2500), (4000, 5000)][..]);
    let clips = clips("bench-partly", &[pauses, SECOND]);
    let mid = mid(|run| {
        let good = vec![text("Fine."), done()];
        let events = match run {
            0 | 3 => good,
            _ => vec![Err(Error::Cancelled)],
        };
        stream::iter(events).boxed()
    });
    let stt = hears(&["one", "two", "three", "four"]);
    let run = run_bench(&options(&[]), &clips, stt, mid, Arc::new(Voice(100))).await;
    assert_eq!(
        plays(&run.out),
        ["| 1 | clip-1 | 3 | 2 |", "| 1 | clip-2 | 1 | 0 |"]
    );
    assert!(figures(&run.out).starts_with("4 turns, 2 not completed\n"));
    assert_eq!(run.code(), 1);
    assert_eq!(run.message(), "a part of the run went wrong");
}

#[tokio::test(start_paused = true)]
async fn an_empty_reply_is_counted_as_not_completed_and_named() {
    let clips = clips("bench-empty", &[SECOND; 2]);
    let mid = mid(|run| match run {
        0 => stream::iter([done()]).boxed(),
        _ => stream::iter([text("Fine."), done()]).boxed(),
    });
    let stt = hears(&["one", "two"]);
    let run = run_bench(&options(&[]), &clips, stt, mid, Arc::new(Voice(100))).await;
    assert_eq!(run.code(), 1);
    assert_eq!(run.message(), no_reply("1 of the 2"));
    assert_eq!(run.err, "voco: clip-1: the reply was empty\n");
    assert_eq!(
        plays(&run.out),
        ["| 1 | clip-1 | 1 | 1 |", "| 1 | clip-2 | 1 | 0 |"]
    );
    assert!(figures(&run.out).starts_with("2 turns, 1 not completed\n"));
}

#[tokio::test(start_paused = true)]
async fn a_clip_without_speech_has_no_turn() {
    let clips = clips("bench-silent", &[(500, &[])]);
    let voice = Arc::new(Voice(100));
    let run = run_bench(&options(&[]), &clips, hears(&[]), polite(), voice).await;
    assert_eq!(run.message(), no_reply("1 of the 1"));
    assert_eq!(plays(&run.out), ["| 1 | clip-1 | 0 | 0 |"]);
    assert!(run.out.ends_with("| Total | 0 | 0 | - | - |\n"));
}

#[tokio::test(start_paused = true)]
async fn a_run_that_reaches_its_time_limit_reports_what_it_has() {
    let clips = clips("bench-limit", &[SECOND; 3]);
    let answered = &["one", "two", "three"];
    let whole = |options: BenchOptions, texts| {
        let clips = &clips;
        async move {
            let voice = Arc::new(Voice(100));
            run_bench(&options, clips, hears(texts), polite(), voice).await
        }
    };
    let took = whole(options(&[]), answered).await.took;
    assert_eq!(took, 3 * (1000 + 3000 + 20));

    let mut under = options(&[]);
    under.time_limit = ms(took + 10);
    assert_eq!(whole(under, answered).await.result, Ok(()));

    // The second reply has begun and not ended. The limit is what is reported, even if the first
    // clip got no reply.
    let mut over = options(&[]);
    over.time_limit = ms(took / 3 + 1700);
    for (texts, missed) in [(answered, 0), (&["", "two", "three"], 1)] {
        let run = whole(over.clone(), texts).await;
        assert_eq!(run.took, took / 3 + 1700);
        assert_eq!(run.code(), 1);
        assert_eq!(
            run.message(),
            format!(
                "stopped: the run reached its limit of {:?}, so the report is not whole",
                over.time_limit
            )
        );
        let first = format!("| 1 | clip-1 | 1 | {missed} |");
        assert_eq!(plays(&run.out), [&first, "| 1 | clip-2 | 1 | 1 |"]);
        let count = format!("2 turns, {} not completed\n", missed + 1);
        assert!(figures(&run.out).starts_with(&count));
    }
}

#[tokio::test(start_paused = true)]
async fn the_report_names_the_system_if_nobody_names_the_machine() {
    let clips = clips("bench-label", &[SECOND]);
    let mut options = options(&[]);
    options.hardware = None;
    let voice = Arc::new(Voice(100));
    let run = run_bench(&options, &clips, hears(&["one"]), polite(), voice).await;
    let mut lines = run.out.lines();
    let label = lines
        .find_map(|line| line.strip_prefix("- Hardware: "))
        .unwrap();
    let system = format!(", {} {}", std::env::consts::OS, std::env::consts::ARCH);
    assert!(label.ends_with(&system), "{label}");
    let count = std::thread::available_parallelism().unwrap();
    assert!(label.contains(&format!(", {count} logical CPU")), "{label}");
}

#[tokio::test(start_paused = true)]
async fn a_name_cannot_break_the_report() {
    let clips = clips("bench-name", &[SECOND]);
    let mut options = options(&[]);
    options.hardware = Some("my\n| desk\u{1b}[31m".into());
    let voice = Arc::new(Voice(100));
    let run = run_bench(&options, &clips, hears(&["one"]), polite(), voice).await;
    assert!(run.out.contains("\n- Hardware: my | desk [31m\n"));
}

#[tokio::test(start_paused = true)]
async fn a_report_nobody_can_read_ends_the_run_before_it_plays() {
    let clips = clips("bench-closed", &[SECOND]);
    let stages = Stages::new(hears(&["one"]), polite(), Arc::new(Voice(100)));
    let started = Instant::now();
    let result = bench(
        &options(&[]),
        stages,
        LoudVad,
        &clips,
        &mut Closed,
        &mut Vec::new(),
    )
    .await;
    let error = result.unwrap_err();
    assert_eq!(error.exit_code(), 1);
    assert!(error.to_string().starts_with("cannot write the report: "));
    assert_eq!(started.elapsed(), ms(0));
}

#[tokio::test(start_paused = true)]
async fn without_a_clip_there_is_no_report() {
    let voice = Arc::new(Voice(100));
    let run = run_bench(&options(&[]), &[], hears(&[]), polite(), voice).await;
    assert_eq!(
        run.result,
        Err(CliError::Failed("there is no clip to play".into()))
    );
    assert_eq!(run.out, "");
}

#[tokio::test(start_paused = true)]
async fn clips_that_are_never_played_give_no_report() {
    let clips = clips("bench-never", &[SECOND]);
    let mut options = options(&[]);
    options.repeat = 0;
    let voice = Arc::new(Voice(100));
    let run = run_bench(&options, &clips, hears(&[]), polite(), voice).await;
    assert_eq!(
        run.result,
        Err(CliError::Failed(
            "the clips cannot be played 0 times".into()
        ))
    );
    assert_eq!(run.out, "");
}

/// Where the program looks in `cache` for the first clip. The names are joined one by one, as
/// [`Cache::user_default`] does it: Windows would keep the slash of "voco/testdata".
fn first_clip(cache: &Path) -> PathBuf {
    let manifest = Manifest::bundled().unwrap();
    let (dataset, clip) = manifest.clip("ls-1089-134686-0000").unwrap();
    Cache::new(cache.join("voco").join("testdata")).clip_path(dataset, clip)
}

/// Runs the built program with the test clips looked for in `cache`.
fn with_cache(cache: &Path) -> (Option<i32>, String, String) {
    let line = ["bench", "--mid", "echo"].map(Into::into);
    let run = binary(&line, &[("XDG_CACHE_HOME", cache.to_str().unwrap())]);
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (run.status.code(), text(run.stdout), text(run.stderr))
}

#[test]
fn clips_that_are_missing_or_damaged_are_never_downloaded_but_explained() {
    let cache = folder("bench-no-clips");
    let damaged = first_clip(&cache);
    for present in [false, true] {
        if present {
            fs::create_dir_all(damaged.parent().unwrap()).unwrap();
            fs::write(&damaged, b"half a clip").unwrap();
        }
        let (code, out, err) = with_cache(&cache);
        assert_eq!((code, out.as_str()), (Some(1), ""), "{err}");
        assert_eq!(err.lines().count(), 1, "{err}");
        for part in [
            "voco: the clip ls-1089-134686-0000 is missing or damaged in ",
            cache.to_str().unwrap(),
            "cargo run -p voco-testdata --features fetch --bin voco-fetch",
        ] {
            assert!(err.contains(part), "{err}");
        }
    }
    assert_eq!(fs::read(&damaged).unwrap(), b"half a clip");
}

#[test]
fn a_clip_that_cannot_be_read_is_named_with_its_path() {
    let cache = folder("bench-unreadable-clip");
    let path = first_clip(&cache);
    fs::create_dir_all(&path).unwrap();
    let (code, out, err) = with_cache(&cache);
    assert_eq!((code, out.as_str()), (Some(1), ""), "{err}");
    let expected = format!(
        "voco: cannot use the clip ls-1089-134686-0000, {}: i/o error: ",
        path.display()
    );
    assert!(err.starts_with(&expected), "{err}");
    assert_eq!(err.lines().count(), 1, "{err}");
}

/// Only where the clips have been fetched. The times are those of the paused clock.
#[tokio::test(start_paused = true)]
async fn the_ten_clips_give_a_report() {
    let (code, out, err) = voco(&["bench", "--mid", "echo"], &[]).await;
    if err.contains("voco-fetch") {
        println!("skipped: the test clips are not in the cache");
        return;
    }
    print!("{out}{err}");
    assert_eq!(code, 0);
    assert_eq!(plays(&out).len(), 10);
    assert!(plays(&out).iter().all(|row| row.starts_with("| 1 | ls-")));
    for line in [
        "\n- Speech-to-text: a stand-in",
        "\n- Middle: scripted",
        "\n- Text-to-speech: a stand-in",
        "\n- Clips: LibriSpeech ASR corpus by ",
    ] {
        assert!(out.contains(line), "{line}");
    }
}

#[tokio::test]
async fn the_help_names_the_bench_and_its_flags() {
    let (_, out, _) = voco(&["--help"], &[]).await;
    for word in ["voco bench", "--repeat", "--hardware"] {
        assert!(out.contains(word), "{word}");
    }
}
