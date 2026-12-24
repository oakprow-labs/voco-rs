use std::ffi::OsString;
use std::future::ready;
use std::io::Write;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::available_parallelism;

use futures::stream::BoxStream;
use futures::{FutureExt, StreamExt};
use voco_audio::CAPTURE_SAMPLE_RATE;
use voco_core::{
    AudioFrame, CancelToken, Capabilities, EchoMid, Error, Event, EventStream, Mid, MidInput,
    MidOutput, ScriptedTts, Stt, SttEvent, Tts, TtsInput, TtsOutput, TurnId,
};
use voco_mid_openai_compat::{OpenAiCompatConfig, OpenAiCompatMid};
use voco_stt_wenet::{WenetOptions, WenetStt};
use voco_tts_phonon::{BUILT_WITHOUT_AVX2, PhononOptions, PhononTts};

use crate::{CliError, Middle, Stages};

const STT_DIR: &str = "VOCO_STT_WENET_DIR";
const TTS_DIR: &str = "VOCO_PHONON_DIR";
const API_KEY: &str = "VOCO_LLM_API_KEY";
const THREADS: &str = "RAYON_NUM_THREADS";

/// Looks up an environment variable.
pub(crate) type Variables<'a> = &'a dyn Fn(&str) -> Option<OsString>;

/// Builds the stages that the options and `variables` ask for. Says on `err` which are stand-ins,
/// and what makes the models slower than they could be.
pub(crate) fn build(
    middle: &Middle,
    stt_dir: &Option<PathBuf>,
    tts_dir: &Option<PathBuf>,
    variables: Variables,
    err: &mut dyn Write,
) -> Result<Stages, CliError> {
    let plan = plan(middle, stt_dir, tts_dir, variables)?;
    for note in plan.notes {
        // The run itself does not depend on it.
        _ = writeln!(err, "voco: {note}");
    }
    let stt: Arc<dyn Stt> = match plan.stt {
        None => Arc::new(DurationStt),
        Some(dir) => Arc::new(
            WenetStt::load(dir, plan.stt_options)
                .map_err(|e| cannot_start("speech-to-text", &e))?,
        ),
    };
    let tts: Arc<dyn Tts> = match plan.tts {
        None => Arc::new(ToneTts),
        Some(dir) => Arc::new(
            PhononTts::open(dir, PhononOptions::default())
                .map_err(|e| cannot_start("text-to-speech", &e))?,
        ),
    };
    let mut stages = Stages::new(stt, plan.mid, tts);
    stages.about = plan.about.into();
    Ok(stages)
}

/// What the stages are to be, before a model is loaded.
struct Plan {
    /// The directory of the model. `None` stands for the stand-in.
    stt: Option<PathBuf>,
    stt_options: WenetOptions,
    mid: Arc<dyn Mid>,
    /// As `stt`.
    tts: Option<PathBuf>,
    /// What a report says about the stages, in the order of a turn.
    about: [String; 3],
    notes: Vec<&'static str>,
}

fn plan(
    middle: &Middle,
    stt_dir: &Option<PathBuf>,
    tts_dir: &Option<PathBuf>,
    variables: Variables,
) -> Result<Plan, CliError> {
    let directory = |given: &Option<PathBuf>, name| {
        let variable = || variables(name).filter(|dir| !dir.is_empty());
        given.clone().or_else(|| variable().map(PathBuf::from))
    };
    let stt = directory(stt_dir, STT_DIR);
    let tts = directory(tts_dir, TTS_DIR);
    let stt_options = WenetOptions::default();
    Ok(Plan {
        mid: build_middle(middle, variables)?,
        about: [
            about_stt(stt.is_some().then_some(stt_options.threads)),
            about_middle(middle),
            about_tts(tts.is_some(), tts_threads(variables)),
        ],
        notes: notes(stt.is_some(), tts.is_some(), variables),
        stt,
        stt_options,
        tts,
    })
}

fn cannot_start(stage: &str, error: &Error) -> CliError {
    CliError::Failed(format!("{stage} cannot start: {error}"))
}

fn about_stt(threads: Option<NonZeroUsize>) -> String {
    match threads {
        None => "Speech-to-text: a stand-in, so its row is not that of a model".into(),
        Some(threads) => format!("Speech-to-text: WeNet on {}", counted(threads.get())),
    }
}

fn about_middle(middle: &Middle) -> String {
    match middle {
        Middle::Echo => "Middle: scripted, it repeats the words at once, so its row is not that \
                         of a language model"
            .into(),
        Middle::OpenAiCompat { model, system, .. } => {
            let instructions = if system.is_some() {
                ", with instructions"
            } else {
                ""
            };
            format!(
                "Middle: the language model {model} on an OpenAI-compatible server{instructions}"
            )
        }
    }
}

fn about_tts(real: bool, threads: Option<usize>) -> String {
    if !real {
        return "Text-to-speech: a stand-in, so its row is not that of a model".into();
    }
    // The model computes on the threads of the crate `xn`, which counts them like rayon.
    let every = || available_parallelism().map_or(1, NonZeroUsize::get);
    let threads = counted(threads.unwrap_or_else(every));
    let slow = if BUILT_WITHOUT_AVX2 {
        ", built without AVX2"
    } else {
        ""
    };
    format!("Text-to-speech: Phonon on {threads}{slow}")
}

fn counted(threads: usize) -> String {
    let plural = if threads == 1 { "" } else { "s" };
    format!("{threads} thread{plural}")
}

/// How many threads rayon was told to use, if that is something it takes.
fn tts_threads(variables: Variables) -> Option<usize> {
    let threads = variables(THREADS)?.to_str()?.parse().ok()?;
    (threads > 0).then_some(threads)
}

fn notes(real_stt: bool, real_tts: bool, variables: Variables) -> Vec<&'static str> {
    let mut notes = Vec::new();
    match (real_stt, real_tts) {
        (false, false) => notes.push(
            "the speech models are stand-ins: they tell how long you spoke and answer with a tone",
        ),
        (false, true) => notes
            .push("speech-to-text is a stand-in without --stt-dir: it tells how long you spoke"),
        (true, false) => {
            notes.push("text-to-speech is a stand-in without --tts-dir: it answers with a tone");
        }
        (true, true) => {}
    }
    if cfg!(debug_assertions) && (real_stt || real_tts) {
        notes.push("the models are far too slow in a debug build: build with --release");
    }
    if BUILT_WITHOUT_AVX2 && real_tts {
        notes.push(
            "text-to-speech starts later than it could: build with \
             RUSTFLAGS=\"-C target-cpu=x86-64-v3\" if the CPU has AVX2",
        );
    }
    // Setting it from here would need unsafe code.
    if real_tts && tts_threads(variables).is_none() {
        notes.push("text-to-speech uses every core: set RAYON_NUM_THREADS=2, two are enough");
    }
    notes
}

fn build_middle(middle: &Middle, variables: Variables) -> Result<Arc<dyn Mid>, CliError> {
    let Middle::OpenAiCompat { url, model, system } = middle else {
        return Ok(Arc::new(EchoMid::new()));
    };
    let mut config = OpenAiCompatConfig::new(url, model);
    if let Some(system) = system {
        config = config.system(system);
    }
    let key = api_key(variables)?;
    if let Some(key) = &key {
        config = config.api_key(key);
    }
    let mid = OpenAiCompatMid::new(config).map_err(|error| match error {
        Error::Unsupported(why) => CliError::Usage(format!("--llm-url: {why}")),
        error => cannot_start("the middle", &error),
    })?;
    Ok(match key {
        None => Arc::new(mid),
        Some(key) => Arc::new(Discreet { mid, key }),
    })
}

fn api_key(variables: Variables) -> Result<Option<String>, CliError> {
    let refuse = |why| CliError::Usage(format!("{API_KEY} {why}"));
    let key = variables(API_KEY).unwrap_or_default();
    let key = key.to_str().ok_or_else(|| refuse("is not UTF-8 text"))?;
    // The server takes the key without the space around it, and may repeat it like that.
    let key = key.trim();
    // A request cannot carry any other, and would fail only when the first turn is answered.
    if !key.chars().all(|c| matches!(c, ' '..='~')) {
        return Err(refuse(
            "has a character in it that is not printable ASCII, such as a line break or a curly quote",
        ));
    }
    Ok((!key.is_empty()).then(|| key.to_owned()))
}

/// Keeps the API key out of the errors of a server, which may repeat what it was sent.
struct Discreet {
    mid: OpenAiCompatMid,
    key: String,
}

impl Mid for Discreet {
    fn capabilities(&self) -> Capabilities {
        self.mid.capabilities()
    }

    fn run(
        &self,
        input: BoxStream<'static, Event<MidInput>>,
        cancel: CancelToken,
    ) -> EventStream<MidOutput> {
        let key = self.key.clone();
        self.mid
            .run(input, cancel)
            .map(move |event| {
                event.map(|mut event| {
                    if let MidOutput::Error { message } = &mut event.kind {
                        *message = message.replace(&key, &format!("[{API_KEY}]"));
                    }
                    event
                })
            })
            .boxed()
    }
}

/// Stands in for speech-to-text: its words are how much audio it was given.
struct DurationStt;

impl Stt for DurationStt {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
            .takes_audio(true)
            .emits_text(true)
            .sample_rates(vec![CAPTURE_SAMPLE_RATE])
    }

    fn run(
        &self,
        audio: BoxStream<'static, AudioFrame>,
        cancel: CancelToken,
    ) -> EventStream<SttEvent> {
        audio
            .fold(0, |samples, frame| ready(samples + frame.samples.len()))
            .map(|samples| {
                let seconds = samples as f64 / f64::from(CAPTURE_SAMPLE_RATE);
                let text = SttEvent::Final {
                    text: format!("{seconds:.1} seconds of audio"),
                    start_ms: 0,
                    end_ms: (seconds * 1000.0) as u64,
                };
                Ok(Event::new(TurnId(0), 0, text))
            })
            .into_stream()
            .take_while(move |_| ready(!cancel.is_cancelled()))
            .boxed()
    }
}

/// How much longer than the scripted silence the tone is: 50 ms for each byte of text.
const STRETCH: usize = 50;
const TONE_HZ: f32 = 440.0;
const TONE_LEVEL: f32 = 0.2;

/// Stands in for text-to-speech: a tone as long as the text would take to say.
struct ToneTts;

impl Tts for ToneTts {
    fn capabilities(&self) -> Capabilities {
        ScriptedTts.capabilities()
    }

    fn run(
        &self,
        input: BoxStream<'static, Event<TtsInput>>,
        cancel: CancelToken,
    ) -> EventStream<TtsOutput> {
        ScriptedTts
            .run(input, cancel)
            .map(|event| {
                event.map(|mut event| {
                    if let TtsOutput::Audio { frame, .. } = &mut event.kind {
                        *frame = tone(frame);
                    }
                    event
                })
            })
            .boxed()
    }
}

fn tone(silence: &AudioFrame) -> AudioFrame {
    let step = std::f32::consts::TAU * TONE_HZ / silence.sample_rate as f32;
    let samples = (0..silence.samples.len() * STRETCH)
        .map(|i| TONE_LEVEL * (i as f32 * step).sin())
        .collect();
    AudioFrame::new(samples, silence.sample_rate)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use futures::stream;
    use tokio::time::timeout;

    use super::*;

    #[test]
    fn a_report_tells_what_each_stage_was() {
        let one = NonZeroUsize::MIN;
        assert_eq!(about_stt(Some(one)), "Speech-to-text: WeNet on 1 thread");
        assert!(about_stt(None).starts_with("Speech-to-text: a stand-in, "));

        assert!(about_middle(&Middle::Echo).starts_with("Middle: scripted, "));
        let server = |system: Option<&str>| Middle::OpenAiCompat {
            url: "http://me:secret@localhost".into(),
            model: "small".into(),
            system: system.map(Into::into),
        };
        let small = "Middle: the language model small on an OpenAI-compatible server";
        assert_eq!(about_middle(&server(None)), small);
        assert_eq!(
            about_middle(&server(Some("Be brief."))),
            format!("{small}, with instructions")
        );

        assert!(about_tts(false, Some(2)).starts_with("Text-to-speech: a stand-in, "));
        let two = "Text-to-speech: Phonon on 2 threads";
        assert!(about_tts(true, Some(2)).starts_with(two));
        assert_eq!(
            about_tts(true, Some(2)).contains("without AVX2"),
            BUILT_WITHOUT_AVX2
        );
        let every = available_parallelism().unwrap().get();
        assert!(
            about_tts(true, None).starts_with(&format!("Text-to-speech: Phonon on {every} thread"))
        );
    }

    /// The program can tell this in a report only once it has loaded the models.
    #[test]
    fn a_report_gives_the_threads_that_the_variable_sets() {
        let dir = Some("no-such-dir".into());
        let three = |name: &str| (name == THREADS).then(|| "3".into());
        let [stt, _, tts] = plan(&Middle::Echo, &dir, &dir, &three).unwrap().about;
        assert_eq!(stt, "Speech-to-text: WeNet on 1 thread");
        let three = "Text-to-speech: Phonon on 3 threads";
        assert!(tts.starts_with(three), "{tts}");
    }

    #[test]
    fn the_threads_are_those_that_rayon_takes() {
        let threads = |value: &'static str| tts_threads(&move |_| Some(value.into()));
        assert_eq!([threads("1"), threads("64")], [Some(1), Some(64)]);
        for odd in ["", "0", "-1", "two", " 2"] {
            assert_eq!(threads(odd), None, "{odd:?}");
        }
        assert_eq!(tts_threads(&|_| None), None);
    }

    /// The engine also drops the stream of a turn that it stops, so no talk shows this.
    #[tokio::test(start_paused = true)]
    async fn the_middle_that_hides_the_key_stops_when_it_is_cancelled() {
        let config = OpenAiCompatConfig::new("http://localhost:1", "small");
        let mid = OpenAiCompatMid::new(config).unwrap();
        let mid = Discreet {
            mid,
            key: "sk".into(),
        };
        let cancel = CancelToken::new();
        let mut run = mid.run(stream::pending().boxed(), cancel.clone());
        let limit = Duration::from_secs(1);
        assert!(timeout(limit, run.next()).await.is_err());
        cancel.cancel();
        assert!(timeout(limit, run.next()).await.unwrap().is_none());
    }
}
