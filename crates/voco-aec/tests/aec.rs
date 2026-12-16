use voco_aec::{Aec, AecError, PassthroughAec};

fn ramp(len: usize) -> Vec<f32> {
    (0..len).map(|i| i as f32 / 512.0 - 0.25).collect()
}

#[test]
fn the_default_is_sixteen_kilohertz_with_ten_millisecond_frames() {
    let aec = PassthroughAec::default();
    assert_eq!(aec.sample_rate(), 16_000);
    assert_eq!(aec.frame_len(), 160);
}

#[test]
fn new_takes_rate_and_frame_length() {
    let aec = PassthroughAec::new(48_000, 480).unwrap();
    assert_eq!(aec.sample_rate(), 48_000);
    assert_eq!(aec.frame_len(), 480);
    let one = PassthroughAec::new(1, 1).unwrap();
    assert_eq!((one.sample_rate(), one.frame_len()), (1, 1));
}

#[test]
fn zero_rate_or_frame_length_is_refused() {
    assert!(matches!(
        PassthroughAec::new(0, 160),
        Err(AecError::InvalidConfig(_))
    ));
    assert!(matches!(
        PassthroughAec::new(16_000, 0),
        Err(AecError::InvalidConfig(_))
    ));
}

#[test]
fn process_copies_the_near_end_whatever_the_far_end() {
    let mut aec = PassthroughAec::default();
    let near = ramp(160);
    let mut out = vec![9.0; 160];
    aec.process(&near, &mut out).unwrap();
    assert_eq!(out, near);
    aec.push_far_end(&vec![0.5; 160]).unwrap();
    aec.process(&near, &mut out).unwrap();
    assert_eq!(out, near);
}

#[test]
fn a_far_end_frame_of_the_wrong_length_is_refused() {
    let mut aec = PassthroughAec::default();
    for got in [0, 159, 161] {
        assert_eq!(
            aec.push_far_end(&vec![0.0; got]),
            Err(AecError::InvalidFrameLength { expected: 160, got })
        );
    }
    assert!(aec.push_far_end(&[0.0; 160]).is_ok());
}

#[test]
fn a_near_end_frame_of_the_wrong_length_is_refused() {
    let mut aec = PassthroughAec::default();
    for got in [0, 159, 161] {
        let mut out = vec![0.0; got];
        assert_eq!(
            aec.process(&vec![0.0; got], &mut out),
            Err(AecError::InvalidFrameLength { expected: 160, got })
        );
    }
}

#[test]
fn an_output_of_the_wrong_length_is_refused_and_left_alone() {
    let mut aec = PassthroughAec::default();
    for got in [159, 161] {
        let mut out = vec![7.0; got];
        assert_eq!(
            aec.process(&ramp(160), &mut out),
            Err(AecError::InvalidFrameLength { expected: 160, got })
        );
        assert!(out.iter().all(|s| *s == 7.0));
    }
}

#[test]
fn reset_keeps_it_usable() {
    let mut aec = PassthroughAec::default();
    aec.push_far_end(&[0.1; 160]).unwrap();
    aec.reset();
    let mut out = [0.0; 160];
    aec.process(&ramp(160), &mut out).unwrap();
    assert_eq!(out[..], ramp(160)[..]);
}

#[test]
fn it_works_behind_a_trait_object() {
    let mut stage: Box<dyn Aec + Send> = Box::new(PassthroughAec::default());
    let mut out = [0.0; 160];
    stage.push_far_end(&[0.3; 160]).unwrap();
    stage.process(&ramp(160), &mut out).unwrap();
    assert_eq!(out[..], ramp(160)[..]);
}

#[test]
fn errors_explain_themselves() {
    assert_eq!(
        AecError::InvalidFrameLength {
            expected: 160,
            got: 3
        }
        .to_string(),
        "frame has 3 samples, expected 160"
    );
    assert_eq!(
        AecError::InvalidConfig("zero".into()).to_string(),
        "invalid configuration: zero"
    );
    assert_eq!(
        AecError::Backend("x".into()).to_string(),
        "backend error: x"
    );
    let boxed: Box<dyn std::error::Error> = Box::new(AecError::Backend("x".into()));
    assert_eq!(boxed.to_string(), "backend error: x");
}
