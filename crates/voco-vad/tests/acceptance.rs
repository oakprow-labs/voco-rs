#![allow(clippy::expect_used)]

mod common;

use std::path::PathBuf;
use std::time::Duration;

use voco_testdata::{
    Audio, Clip, Manifest, Segment, SegmentLabel, Store, SynthSpec, read_wav, synthesize,
};
use voco_vad::{EarshotVad, Endpointer, EndpointerConfig, Vad, VadEvent};

/// Allowed distance between a labelled speech edge and the reported event.
/// Within means `<=`: a distance equal to the tolerance passes.
const TOLERANCE: Duration = Duration::from_millis(100);
const GATE: &str = "VOCO_REAL_DATA";

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../voco-testdata/tests/fixtures")
}

fn fixture_clip(id: &str) -> (Audio, Vec<Segment>) {
    let text = std::fs::read_to_string(fixtures().join("manifest.toml")).expect("manifest");
    let manifest = Manifest::parse(&text).expect("parses");
    let (_, clip) = manifest.clip(id).expect("clip listed");
    let audio = read_wav(&std::fs::read(fixtures().join(&clip.path)).expect("wav")).expect("wav");
    (audio, clip.segments.clone())
}

fn detect<V: Vad>(vad: V, audio: &Audio) -> Vec<VadEvent> {
    let frame_len = vad.frame_len();
    let mut endpointer = Endpointer::new(vad, EndpointerConfig::default()).expect("config");
    let mut events: Vec<VadEvent> = audio
        .samples
        .chunks_exact(frame_len)
        .filter_map(|frame| endpointer.push(frame).expect("frame"))
        .collect();
    events.extend(endpointer.finish().expect("finish"));
    events
}

fn distance(a: Duration, b: Duration) -> Duration {
    a.abs_diff(b)
}

fn check(events: &[VadEvent], segments: &[Segment], tolerance: Duration) -> Result<(), String> {
    let speech: Vec<&Segment> = segments
        .iter()
        .filter(|s| s.label == SegmentLabel::Speech)
        .collect();
    if events.len() != speech.len() * 2 {
        return Err(format!(
            "expected {} events, got {events:?}",
            speech.len() * 2
        ));
    }
    for (segment, pair) in speech.iter().zip(events.chunks_exact(2)) {
        let (VadEvent::SpeechStarted { at: start }, VadEvent::SpeechStopped { at: stop }) =
            (pair[0], pair[1])
        else {
            return Err(format!("events out of order: {pair:?}"));
        };
        if distance(start, segment.start) > tolerance {
            return Err(format!("start {start:?} vs {:?}", segment.start));
        }
        if distance(stop, segment.end) > tolerance {
            return Err(format!("stop {stop:?} vs {:?}", segment.end));
        }
    }
    Ok(())
}

fn earshot() -> EarshotVad {
    EarshotVad::new(16_000).expect("16 kHz")
}

fn labelled(start_ms: u64, end_ms: u64) -> Segment {
    let spec = SynthSpec::new(16_000, Duration::from_millis(end_ms + 100)).with_speech(
        Duration::from_millis(start_ms),
        Duration::from_millis(end_ms),
    );
    synthesize(&spec).expect("valid range").segments.remove(0)
}

fn rms_events(pattern: &str) -> Vec<VadEvent> {
    let mut endpointer = common::endpointer(16_000, common::config(3, 3)).expect("config");
    common::run(&mut endpointer, pattern, 16_000)
        .expect("run")
        .into_iter()
        .map(|(_, event)| event)
        .collect()
}

#[test]
fn check_passes_just_inside_the_tolerance() {
    let events = rms_events("..SSSSSSSS....");
    let off = (TOLERANCE - Duration::from_millis(common::FRAME_MS)).as_millis() as u64;
    let shifted = labelled(20 + off, 100 + off);
    assert_eq!(check(&events, &[shifted], TOLERANCE), Ok(()));
}

#[test]
fn check_passes_exactly_at_the_tolerance() {
    let events = rms_events("..SSSSSSSS....");
    let segment = labelled(
        20 + TOLERANCE.as_millis() as u64,
        100 + TOLERANCE.as_millis() as u64,
    );
    assert_eq!(check(&events, &[segment], TOLERANCE), Ok(()));
}

#[test]
fn check_fails_just_outside_the_tolerance() {
    let events = rms_events("..SSSSSSSS....");
    let over = TOLERANCE.as_millis() as u64 + common::FRAME_MS;
    assert!(check(&events, &[labelled(20 + over, 100 + over)], TOLERANCE).is_err());
    assert!(check(&events, &[labelled(20, 100 + over)], TOLERANCE).is_err());
}

#[test]
fn check_fails_on_a_missing_or_extra_event() {
    let events = rms_events("..SSSSSSSS....");
    assert!(check(&events, &[], TOLERANCE).is_err());
    assert!(check(&[], &[labelled(20, 100)], TOLERANCE).is_err());
}

#[test]
fn earshot_finds_the_speech_edges_of_the_generated_clip() {
    let (audio, segments) = fixture_clip("tone-bursts-16k");
    let events = detect(earshot(), &audio);
    assert_eq!(check(&events, &segments, TOLERANCE), Ok(()), "{events:?}");
}

#[test]
fn earshot_reports_no_speech_in_the_hiss_clip() {
    let (audio, segments) = fixture_clip("hiss-16k");
    assert!(segments.is_empty());
    assert_eq!(detect(earshot(), &audio), vec![]);
}

#[test]
fn earshot_finds_the_speech_edges_of_the_real_clips() {
    if std::env::var_os(GATE).is_none() {
        eprintln!("skipped: needs the pinned real-data clips; set {GATE}=1 to run");
        return;
    }
    let manifest = Manifest::bundled().expect("bundled manifest parses");
    let store = Store::new(
        manifest.clone(),
        voco_testdata::Cache::user_default().expect("user cache directory"),
        voco_testdata::LicenseAllowList::default(),
        voco_testdata::NoFetcher,
    );
    let clips: Vec<&Clip> = manifest.datasets().iter().flat_map(|d| &d.clips).collect();
    assert!(
        clips.iter().any(|c| !c.segments.is_empty()),
        "no labelled real clips in the bundled manifest"
    );
    for clip in clips {
        let loaded = store.load(&clip.id).expect("clip cached and checksummed");
        assert_eq!(loaded.audio.sample_rate, 16_000, "clip {}", clip.id);
        let events = detect(earshot(), &loaded.audio);
        assert_eq!(
            check(&events, &loaded.segments, TOLERANCE),
            Ok(()),
            "clip {}",
            clip.id
        );
    }
}
