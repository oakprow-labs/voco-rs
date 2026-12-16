use voco_audio::{AudioError, Resampler};

fn tone(hz: f32, rate: u32, n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| 0.5 * (2.0 * std::f32::consts::PI * hz * i as f32 / rate as f32).sin())
        .collect()
}

fn run(from: u32, to: u32, input: &[f32], chunk: usize) -> Result<Vec<f32>, AudioError> {
    let mut r = Resampler::new(from, to)?;
    let mut out = Vec::new();
    for piece in input.chunks(chunk) {
        out.extend(r.process(piece)?);
    }
    out.extend(r.finish()?);
    Ok(out)
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

#[test]
fn a_zero_rate_is_invalid() {
    assert!(matches!(
        Resampler::new(0, 16_000),
        Err(AudioError::InvalidConfig(_))
    ));
    assert!(matches!(
        Resampler::new(16_000, 0),
        Err(AudioError::InvalidConfig(_))
    ));
}

#[test]
fn a_ratio_of_one_passes_samples_through_unchanged_and_undelayed() {
    let input = tone(440.0, 16_000, 1000);
    let mut r = Resampler::new(16_000, 16_000).unwrap();
    assert_eq!(r.process(&input).unwrap(), input);
    assert!(r.finish().unwrap().is_empty());
}

#[test]
fn forty_eight_to_sixteen_khz_gives_one_third_of_the_samples() -> Result<(), AudioError> {
    let out = run(48_000, 16_000, &tone(440.0, 48_000, 48_000), 480)?;
    assert_eq!(out.len(), 16_000);
    Ok(())
}

#[test]
fn sixteen_to_forty_eight_khz_gives_three_times_the_samples() -> Result<(), AudioError> {
    let out = run(16_000, 48_000, &tone(440.0, 16_000, 16_000), 160)?;
    assert_eq!(out.len(), 48_000);
    Ok(())
}

#[test]
fn down_and_back_up_keeps_the_length() -> Result<(), AudioError> {
    let input = tone(440.0, 48_000, 48_000);
    let down = run(48_000, 16_000, &input, 480)?;
    let up = run(16_000, 48_000, &down, 160)?;
    assert_eq!((down.len(), up.len()), (16_000, 48_000));
    Ok(())
}

#[test]
fn a_length_that_is_not_a_multiple_rounds_to_the_nearest() -> Result<(), AudioError> {
    assert_eq!(
        run(48_000, 16_000, &tone(440.0, 48_000, 1000), 480)?.len(),
        333
    );
    assert_eq!(
        run(48_000, 16_000, &tone(440.0, 48_000, 1001), 480)?.len(),
        334
    );
    Ok(())
}

#[test]
fn tiny_inputs_follow_the_rounding_rule() -> Result<(), AudioError> {
    assert_eq!(run(48_000, 16_000, &[0.1], 1)?.len(), 0);
    assert_eq!(run(48_000, 16_000, &[0.1, 0.1], 2)?.len(), 1);
    assert_eq!(run(48_000, 16_000, &[], 1)?.len(), 0);
    Ok(())
}

#[test]
fn the_total_length_does_not_depend_on_the_chunking() -> Result<(), AudioError> {
    let input = tone(440.0, 48_000, 4801);
    let lengths = [1, 7, 480, 4801]
        .iter()
        .map(|&chunk| run(48_000, 16_000, &input, chunk).map(|v| v.len()))
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(lengths, vec![1600, 1600, 1600, 1600]);
    Ok(())
}

#[test]
fn a_tone_below_nyquist_keeps_its_level() -> Result<(), AudioError> {
    let out = run(48_000, 16_000, &tone(440.0, 48_000, 48_000), 480)?;
    let middle = &out[2_000..14_000];
    let expected = 0.5 / 2.0_f32.sqrt();
    assert!(
        (rms(middle) - expected).abs() < 0.05 * expected,
        "{}",
        rms(middle)
    );
    Ok(())
}

const COMMON_RATES: [u32; 12] = [
    8_000, 11_025, 16_000, 22_050, 24_000, 32_000, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000,
];

#[test]
fn every_common_rate_converts_to_and_from_sixteen_and_forty_eight_khz() -> Result<(), AudioError> {
    for rate in COMMON_RATES {
        for hub in [16_000, 48_000] {
            Resampler::new(rate, hub)?;
            Resampler::new(hub, rate)?;
        }
    }
    Ok(())
}

#[test]
fn the_largest_kernel_table_among_common_rates_is_accepted() -> Result<(), AudioError> {
    Resampler::new(192_000, 11_025)?;
    Resampler::new(32_000, 11_025)?;
    Ok(())
}

#[test]
fn a_kernel_table_up_to_the_cap_is_accepted() -> Result<(), AudioError> {
    Resampler::new(4_095, 1)?;
    Resampler::new(4_096, 1)?;
    Ok(())
}

#[test]
fn a_kernel_table_just_over_the_cap_is_invalid() {
    assert!(matches!(
        Resampler::new(4_097, 1),
        Err(AudioError::InvalidConfig(_))
    ));
}

#[test]
fn a_table_of_many_phases_up_to_the_cap_is_accepted() -> Result<(), AudioError> {
    Resampler::new(4_095, 1_024)?;
    Ok(())
}

#[test]
fn a_table_of_many_phases_just_over_the_cap_is_invalid() {
    assert!(matches!(
        Resampler::new(4_097, 1_024),
        Err(AudioError::InvalidConfig(_))
    ));
}

#[test]
fn huge_downsampling_ratios_are_invalid_without_building_the_filter() {
    for from in [1_000_000, u32::MAX] {
        assert!(matches!(
            Resampler::new(from, 1),
            Err(AudioError::InvalidConfig(_))
        ));
    }
}
