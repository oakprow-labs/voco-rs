use std::io::Write;

use tokio::time::Instant;
use voco_core::LatencyReport;
use voco_engine::{EngineEvent, TurnOutcome};
use voco_testdata::{Cache, Error, LicenseAllowList, LoadedClip, Manifest, NoFetcher, Store};
use voco_vad::Vad;

use crate::backends::{self, Variables};
use crate::print::{note, plain, trouble};
use crate::run::{Rig, failed, resample};
use crate::{BenchOptions, CliError, Stages, hardware};

/// The dataset whose clips the program plays.
const DATASET: &str = "librispeech";

/// Reads the clips that the program plays from the test-data cache of the user.
pub(crate) fn clips() -> Result<Vec<LoadedClip>, CliError> {
    let manifest = Manifest::bundled().map_err(failed)?;
    let cache = Cache::user_default().ok_or_else(|| {
        failed("no directory for the test clips: set XDG_CACHE_HOME to an absolute path")
    })?;
    read(manifest, cache)
}

/// Reads all clips of [`DATASET`] in `manifest` from `cache`.
fn read(manifest: Manifest, cache: Cache) -> Result<Vec<LoadedClip>, CliError> {
    let mut clips = Vec::new();
    for dataset in manifest.datasets().iter().filter(|set| set.id == DATASET) {
        for clip in &dataset.clips {
            clips.push((clip.id.clone(), cache.clip_path(dataset, clip)));
        }
    }
    let root = cache.root().display().to_string();
    let store = Store::new(manifest, cache, LicenseAllowList::default(), NoFetcher);
    clips
        .iter()
        .map(|(id, path)| {
            store.load(id).map_err(|error| match error {
                Error::Fetch(_) => failed(format!(
                    "the clip {id} is missing or damaged in {root}. Fetch the test clips, about \
                     65 MB, with: cargo run -p voco-testdata --features fetch --bin voco-fetch"
                )),
                other => failed(format!(
                    "cannot use the clip {id}, {}: {other}",
                    path.display()
                )),
            })
        })
        .collect()
}

/// Builds the stages that the options and `variables` ask for.
pub(crate) fn stages(
    options: &BenchOptions,
    variables: Variables,
    err: &mut dyn Write,
) -> Result<Stages, CliError> {
    let (stt, tts) = (&options.stt_dir, &options.tts_dir);
    backends::build(&options.middle, stt, tts, variables, err)
}

/// Measures how fast the replies to `clips` begin, and writes a Markdown report to `out`.
///
/// Each clip is played as [`talk`](crate::talk) plays a recording, and is a conversation of its
/// own: the middle is not told what was said in earlier clips. A clip may become several turns.
/// The report has a table with the turns of each clip and a [`LatencyReport`] over the traces of
/// all turns, also of those that were not completed. What went wrong goes to `err`.
///
/// The model directories and the middle in `options` are not looked at: `stages` are used. The
/// report describes them only if [`run`](crate::run) has built them.
///
/// It must run on a tokio runtime with time enabled.
///
/// # Errors
///
/// Returns [`CliError::Failed`] if there is no clip or one cannot be resampled, `repeat` is 0,
/// the engine refuses a stage, `out` cannot be written, the time limit is reached, a clip gets
/// no reply that is played to its end, a turn fails or gets an empty reply, or audio is lost.
/// For the last four the report is written all the same. A reply that the model stopped at its
/// length limit is no error.
pub async fn bench<V: Vad>(
    options: &BenchOptions,
    stages: Stages,
    vad: V,
    clips: &[LoadedClip],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), CliError> {
    if clips.is_empty() {
        return Err(failed("there is no clip to play"));
    }
    if options.repeat == 0 {
        return Err(failed("the clips cannot be played 0 times"));
    }
    let recordings = clips
        .iter()
        .map(|clip| Ok((clip.clip.clone(), resample(&clip.audio)?)))
        .collect::<Result<Vec<_>, CliError>>()?;
    let header = header(options, &stages, clips);
    let mut rig = Rig::new(stages, vad, false)?;
    say(out, &header)?;

    let started = Instant::now();
    let mut traces = Vec::new();
    let (mut turns, mut incomplete) = (0, 0);
    let (mut played, mut unanswered) = (0, 0);
    let (mut went_wrong, mut late) = (false, false);
    let rounds = (1..=options.repeat).flat_map(|round| recordings.iter().map(move |r| (round, r)));
    for (round, recording) in rounds {
        let clip = &recording.0;
        let (mut heard, mut completed) = (0, 0);
        let left = options.time_limit.saturating_sub(started.elapsed());
        let reception = rig
            .converse(vec![recording.clone()], left, |event, replied| {
                if let EngineEvent::TurnEnded { outcome, trace, .. } = event {
                    heard += 1;
                    completed += usize::from(replied && *outcome == TurnOutcome::Completed);
                    traces.extend(*trace);
                }
                if let Some(text) = trouble(event, replied) {
                    note(err, &format!("{clip}: {text}"));
                }
                Ok(())
            })
            .await?;
        let missed = heard - completed;
        say(out, &format!("| {round} | {clip} | {heard} | {missed} |\n"))?;
        turns += heard;
        incomplete += missed;
        played += 1;
        unanswered += reception.unanswered.len();
        went_wrong |= reception.trouble;
        late = reception.late;
        if late {
            break;
        }
    }
    let plural = if turns == 1 { "" } else { "s" };
    let report = LatencyReport::from_traces(&traces);
    say(
        out,
        &format!("\n{turns} turn{plural}, {incomplete} not completed\n\n{report}"),
    )?;

    if late {
        return Err(failed(format!(
            "stopped: the run reached its limit of {:?}, so the report is not whole",
            options.time_limit
        )));
    }
    if unanswered > 0 {
        return Err(failed(format!(
            "{unanswered} of the {played} clips played got no reply that was played to its end. \
             The lines above name what failed. A clip with 0 turns in the table was not heard as \
             speech"
        )));
    }
    if went_wrong {
        return Err(failed("a part of the run went wrong"));
    }
    Ok(())
}

fn say(out: &mut dyn Write, text: &str) -> Result<(), CliError> {
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|e| failed(format!("cannot write the report: {e}")))
}

fn header(options: &BenchOptions, stages: &Stages, clips: &[LoadedClip]) -> String {
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let hardware = options.hardware.clone().unwrap_or_else(hardware::label);
    let mut facts = vec![
        format!("Program: voco {}, {build} build", env!("CARGO_PKG_VERSION")),
        format!("Hardware: {hardware}"),
    ];
    facts.extend_from_slice(&stages.about);
    facts.push("Speculation: off".into());
    facts.push("Sound card: none, so its own delay is not included".into());
    let mut credits: Vec<_> = clips.iter().map(|clip| &clip.attribution).collect();
    credits.dedup();
    facts.extend(credits.iter().map(|credit| format!("Clips: {credit}")));
    let facts: String = facts
        .iter()
        .map(|fact| format!("- {}\n", plain(fact)))
        .collect();
    format!(
        "# voco bench\n\n{facts}\n\
         | Round | Clip | Turns | Not completed |\n|---|---|---|---|\n"
    )
}

#[cfg(test)]
mod tests {
    use std::{env, fs, process};

    use voco_testdata::{Audio, sha256_hex, write_wav};

    use super::*;
    use crate::{Command, parse};

    #[test]
    fn the_test_data_has_ten_librispeech_clips() {
        let manifest = Manifest::bundled().unwrap();
        let sets = manifest.datasets().iter().filter(|set| set.id == DATASET);
        assert_eq!(sets.map(|set| set.clips.len()).collect::<Vec<_>>(), [10]);
    }

    #[test]
    fn every_clip_of_the_dataset_is_read_and_no_other() {
        let root = env::temp_dir().join(format!("voco-cli-clips-{}", process::id()));
        let wav = write_wav(&Audio {
            sample_rate: 16_000,
            samples: vec![0.0; 160],
        });
        let sha256 = sha256_hex(&wav);
        let mut manifest = "schema = 1\n".to_owned();
        for set in ["before", DATASET, "after"] {
            manifest += &format!(
                "[[dataset]]\nid = \"{set}\"\nname = \"Made\"\nlicense = \"CC0-1.0\"\n\
                 license_url = \"https://x.test\"\nsource_url = \"https://x.test\"\n\
                 attribution = \"Made for a test\"\n"
            );
            fs::create_dir_all(root.join(set)).unwrap();
            for n in 1..=3 {
                fs::write(root.join(set).join(format!("{n}.wav")), &wav).unwrap();
                manifest += &format!(
                    "[[dataset.clip]]\nid = \"{set}-{n}\"\npath = \"{n}.wav\"\n\
                     url = \"https://x.test/{n}.wav\"\nsha256 = \"{sha256}\"\n\
                     sample_rate = 16000\n"
                );
            }
        }
        let clips = read(Manifest::parse(&manifest).unwrap(), Cache::new(&root));
        fs::remove_dir_all(&root).unwrap();
        let read: Vec<_> = clips.unwrap().into_iter().map(|clip| clip.clip).collect();
        assert_eq!(read, [1, 2, 3].map(|n| format!("{DATASET}-{n}")));
    }

    // The program builds no stage where the real clips are missing, so only these tests show
    // everywhere what it makes of its flags.

    /// The options in `flags`, and the stages that the program builds from them.
    fn built(flags: &[&str]) -> (BenchOptions, Result<Stages, CliError>) {
        let Command::Bench(options) = parse([&["bench"], flags].concat()).unwrap() else {
            panic!("not a bench")
        };
        let stages = stages(&options, &|_| None, &mut Vec::new());
        (options, stages)
    }

    #[test]
    fn the_flags_choose_the_stages() {
        let server = ["--llm-url", "http://localhost", "--llm-model", "small"];
        for (more, end) in [
            (&[][..], ""),
            (&["--system", "Be brief."], ", with instructions"),
        ] {
            let (options, stages) = built(&[&server, more].concat());
            let header = header(&options, &stages.unwrap(), &[]);
            let middle = format!(
                "\n- Middle: the language model small on an OpenAI-compatible server{end}\n"
            );
            assert!(header.contains(&middle), "{header}");
        }
        for (flag, stage) in [
            ("--stt-dir", "speech-to-text"),
            ("--tts-dir", "text-to-speech"),
        ] {
            let (_, stages) = built(&["--mid", "echo", flag, "no-such-dir"]);
            let error = stages.err().unwrap().to_string();
            let start = format!("{stage} cannot start: ");
            assert!(error.starts_with(&start), "{error}");
            assert!(error.contains("no-such-dir"), "{error}");
        }
    }

    #[test]
    fn the_report_tells_what_the_program_built() {
        let (options, stages) = built(&["--mid", "echo", "--hardware", "my desk"]);
        let header = header(&options, &stages.unwrap(), &[]);
        let expected = "\n- Hardware: my desk\n\
             - Speech-to-text: a stand-in, so its row is not that of a model\n\
             - Middle: scripted, it repeats the words at once, so its row is not that of a \
             language model\n\
             - Text-to-speech: a stand-in, so its row is not that of a model\n\
             - Speculation: off\n";
        assert!(header.contains(expected), "{header}");
    }
}
