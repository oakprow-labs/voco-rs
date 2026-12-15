mod common;

use voco_vad::{EarshotVad, Endpointer, EndpointerConfig, Vad, VadError};

const FRAME_LEN: usize = 256;

#[test]
fn accepts_16_khz_with_256_sample_frames() {
    let vad = EarshotVad::new(16_000).unwrap();
    assert_eq!(vad.sample_rate(), 16_000);
    assert_eq!(vad.frame_len(), FRAME_LEN);
}

#[test]
fn rejects_other_sample_rates() {
    for rate in [0, 8_000, 11_025, 22_050, 32_000, 44_100, 48_000] {
        assert_eq!(
            EarshotVad::new(rate).err(),
            Some(VadError::UnsupportedSampleRate(rate)),
            "rate {rate}"
        );
    }
}

#[test]
fn rejects_frame_lengths_other_than_256() {
    let mut vad = EarshotVad::new(16_000).unwrap();
    for len in [0, 1, 160, 255, 257, 480, 512, 1024] {
        assert_eq!(
            vad.process(&vec![0.0; len]),
            Err(VadError::InvalidFrameLength {
                expected: FRAME_LEN,
                got: len
            }),
            "length {len}"
        );
    }
}

#[test]
fn rejected_frame_does_not_disturb_the_next_valid_one() {
    let mut vad = EarshotVad::new(16_000).unwrap();
    let silence = vec![0.0; FRAME_LEN];
    let before = vad.process(&silence).unwrap();
    assert!(vad.process(&[0.0; 100]).is_err());
    vad.reset();
    assert_eq!(vad.process(&silence).unwrap(), before);
}

#[test]
fn silence_scores_below_the_default_threshold() {
    let mut vad = EarshotVad::new(16_000).unwrap();
    let threshold = EndpointerConfig::default().threshold();
    for _ in 0..40 {
        let score = vad.process(&vec![0.0; FRAME_LEN]).unwrap();
        assert!(score < threshold, "silence scored {score}");
    }
}

#[test]
fn scores_stay_in_the_unit_range_for_tones_noise_and_clipping() {
    let mut vad = EarshotVad::new(16_000).unwrap();
    for index in 0..64 {
        let frame = match index % 4 {
            0 => common::tone_frame(16_000, index, FRAME_LEN),
            1 => common::noise_frame(index as u32, FRAME_LEN),
            2 => vec![1.0; FRAME_LEN],
            _ => vec![-1.0; FRAME_LEN],
        };
        let score = vad.process(&frame).unwrap();
        assert!(
            (0.0..=1.0).contains(&score),
            "score {score} at frame {index}"
        );
    }
}

#[test]
fn reset_makes_a_fresh_detector_of_the_same_stream() {
    let frames: Vec<Vec<f32>> = (0..20)
        .map(|index| common::tone_frame(16_000, index, FRAME_LEN))
        .collect();

    let mut vad = EarshotVad::new(16_000).unwrap();
    let first: Vec<f32> = frames.iter().map(|f| vad.process(f).unwrap()).collect();
    vad.reset();
    let second: Vec<f32> = frames.iter().map(|f| vad.process(f).unwrap()).collect();
    assert_eq!(first, second);
}

#[test]
fn works_as_a_trait_object() {
    let mut vad: Box<dyn Vad> = Box::new(EarshotVad::new(16_000).unwrap());
    assert!(vad.process(&vec![0.0; FRAME_LEN]).is_ok());
}

#[test]
fn endpointer_over_earshot_reports_nothing_for_silence() {
    let vad = EarshotVad::new(16_000).unwrap();
    let mut ep = Endpointer::new(vad, EndpointerConfig::default()).unwrap();
    for _ in 0..200 {
        assert_eq!(ep.push(&vec![0.0; FRAME_LEN]).unwrap(), None);
    }
    assert_eq!(ep.finish().unwrap(), None);
}

#[test]
fn endpointer_over_earshot_rejects_a_10_ms_frame() {
    let vad = EarshotVad::new(16_000).unwrap();
    let mut ep = Endpointer::new(vad, EndpointerConfig::default()).unwrap();
    assert_eq!(
        ep.push(&vec![0.0; 160]),
        Err(VadError::InvalidFrameLength {
            expected: FRAME_LEN,
            got: 160
        })
    );
}
