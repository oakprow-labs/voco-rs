//! The figures for comparison. A reader holds them against the level that the program shows, so
//! they have to be on the same scale.

use std::time::Duration;

use voco_mic_test::above_background_db;
use voco_testdata::{
    Audio, Cache, LicenseAllowList, Manifest, NoFetcher, Store, SynthSpec, synthesize,
};

/// How far the voice lies above the hiss in dB, first as average powers and then as the program
/// shows it, and the words that the model gets wrong.
const IN_HISS: [(f32, f32, &str); 2] = [(15.0, 21.0, "9.9%"), (5.0, 11.0, "58%")];

#[test]
fn the_program_and_the_guide_give_a_hiss_as_the_program_shows_it() {
    let program = include_str!("../src/main.rs");
    let guide = include_str!("../../../docs/mic-test.md");
    for (_, shown, wrong) in IN_HISS {
        for text in [program, guide] {
            let row = text.lines().find(|line| line.contains(wrong)).unwrap();
            assert!(row.contains(&format!("about {shown} dB")), "{row}");
        }
    }
}

/// Needs the LibriSpeech clips of `voco-testdata` in its cache.
#[test]
fn the_program_shows_a_hiss_as_documented() {
    if std::env::var_os("VOCO_REAL_DATA").is_none() {
        eprintln!("skipped: needs the pinned real-data clips; set VOCO_REAL_DATA=1 to run");
        return;
    }
    let manifest = Manifest::bundled().unwrap();
    let clips = manifest.datasets().iter().flat_map(|d| &d.clips);
    let ids: Vec<_> = clips.map(|clip| clip.id.clone()).collect();
    let cache = Cache::user_default().unwrap();
    let store = Store::new(manifest, cache, LicenseAllowList::default(), NoFetcher);
    let books: Vec<_> = ids
        .iter()
        .filter(|id| id.starts_with("ls-"))
        .map(|id| store.load(id).unwrap().audio)
        .collect();
    assert_eq!(books.len(), 10);
    let hiss = SynthSpec::new(16_000, Duration::from_secs(40)).with_noise_amplitude(0.1);
    let hiss = synthesize(&hiss).unwrap().audio.samples;
    for (ratio, shown, _) in IN_HISS {
        let level = |voice: &Audio| {
            assert!(voice.samples.len() <= hiss.len());
            let wanted = power(&voice.samples) / 10_f32.powf(ratio / 10.0);
            let gain = (wanted / power(&hiss)).sqrt();
            let both = voice.samples.iter().zip(&hiss);
            let mixed: Vec<_> = both.map(|(voice, hiss)| voice + gain * hiss).collect();
            above_background_db(&mixed, voice.sample_rate)
        };
        let mut levels: Vec<_> = books.iter().map(level).collect();
        levels.sort_by(f32::total_cmp);
        assert!((levels[5] - shown).abs() <= 1.0, "{ratio}: {levels:?}");
    }
}

fn power(samples: &[f32]) -> f32 {
    samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32
}
