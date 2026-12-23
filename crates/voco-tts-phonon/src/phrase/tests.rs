use voco_core::{HeardTextTracker, PlayedUpTo, TextRange, TtsOutput};

use super::Phrase;

/// The length and the text range of every frame of a phrase spoken in chunks of these lengths.
fn frames(text: TextRange, chunks: &[usize]) -> Vec<(usize, TextRange)> {
    spoken(text, chunks.iter().map(|&len| vec![0.5; len]))
        .into_iter()
        .map(|(samples, range)| (samples.len(), range))
        .collect()
}

fn spoken(
    text: TextRange,
    chunks: impl IntoIterator<Item = Vec<f32>>,
) -> Vec<(Vec<f32>, TextRange)> {
    let mut phrase = Phrase::new(text);
    let mut outputs: Vec<_> = chunks
        .into_iter()
        .flat_map(|chunk| phrase.push(&chunk))
        .collect();
    outputs.extend(phrase.finish());
    outputs
        .into_iter()
        .map(|output| match output {
            TtsOutput::Audio {
                frame,
                covers_text_range,
            } => {
                assert_eq!(frame.sample_rate, 24_000);
                (frame.samples, covers_text_range)
            }
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn only_the_last_ten_milliseconds_cover_the_text() {
    assert_eq!(frames(3..9, &[1]), [(1, 3..9)]);
    assert_eq!(frames(3..9, &[240]), [(240, 3..9)]);
    assert_eq!(frames(3..9, &[241]), [(1, 3..3), (240, 3..9)]);
}

#[test]
fn a_frame_is_at_most_eighty_milliseconds() {
    assert_eq!(frames(0..5, &[2160]), [(1920, 0..0), (240, 0..5)]);
    let split = [(1920, 0..0), (1, 0..0), (240, 0..5)];
    assert_eq!(frames(0..5, &[2161]), split);
}

#[test]
fn chunks_of_any_size_add_up() {
    let expected = [(60, 0..0), (100, 0..0), (240, 0..5)];
    assert_eq!(frames(0..5, &[100, 0, 100, 100, 100]), expected);
}

#[test]
fn a_phrase_without_audio_has_no_frames() {
    assert_eq!(frames(0..5, &[]), []);
    assert_eq!(frames(0..5, &[0]), []);
}

#[test]
fn samples_keep_their_order_and_stay_in_range() {
    let chunk = vec![1.49, -2.0, f32::NAN, f32::INFINITY, 1.0, -1.0, 0.25];
    let samples: Vec<_> = spoken(0..1, [chunk, vec![0.5; 240]])
        .into_iter()
        .flat_map(|(samples, _)| samples)
        .collect();
    assert_eq!(samples[..7], [1.0, -1.0, 0.0, 1.0, 1.0, -1.0, 0.25]);
    assert_eq!(samples.len(), 247);
}

#[test]
fn a_phrase_is_heard_only_once_its_last_sample_has_played() {
    let mut heard = HeardTextTracker::new();
    heard.push_text("One. Two.");
    for (range, chunks) in [(0..4, [1920, 1920]), (4..9, [1920, 1920])] {
        for (len, covers) in frames(range, &chunks) {
            heard.push_audio(len, covers).unwrap();
        }
    }
    for (played, text) in [
        (1, ""),
        (3839, ""),
        (3840, "One."),
        (3841, "One."),
        (7679, "One."),
        (7680, "One. Two."),
    ] {
        assert_eq!(heard.heard_text(PlayedUpTo(played)), text, "{played}");
    }
}
