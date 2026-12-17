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

const BLACKMAN_ZERO_CROSSINGS: f64 = 8.0;

fn sinc_ref(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
    }
}

fn blackman_ref(t: f64) -> f64 {
    let p = std::f64::consts::PI * t;
    0.42 + 0.5 * p.cos() + 0.08 * (2.0 * p).cos()
}

/// Output n is the input convolved with a Blackman-windowed sinc, cut off at
/// min(1, to/from) of the input Nyquist, evaluated at input time n * from / to
/// and normalised to unit sum; the input is zero outside its length.
fn reference(from: u64, to: u64, input: &[f32]) -> Vec<f64> {
    let scale = (to as f64 / from as f64).min(1.0);
    let half = (BLACKMAN_ZERO_CROSSINGS / scale).ceil() as i64;
    let len = (input.len() as u64 * to + from / 2) / from;
    (0..len)
        .map(|n| {
            let t = (n * from) as f64 / to as f64;
            let base = t.floor() as i64;
            let (mut acc, mut norm) = (0.0, 0.0);
            for j in base - half + 1..=base + half {
                let d = j as f64 - t;
                let w = scale * sinc_ref(scale * d) * blackman_ref(d / half as f64);
                norm += w;
                if (0..input.len() as i64).contains(&j) {
                    acc += w * f64::from(input[j as usize]);
                }
            }
            acc / norm
        })
        .collect()
}

fn assert_matches_reference(
    from: u32,
    to: u32,
    input: &[f32],
    chunk: usize,
) -> Result<(), AudioError> {
    let out = run(from, to, input, chunk)?;
    let expected = reference(u64::from(from), u64::from(to), input);
    assert_eq!(out.len(), expected.len(), "{from}->{to} length");
    let worst = out
        .iter()
        .zip(&expected)
        .map(|(a, b)| (f64::from(*a) - b).abs())
        .fold(0.0, f64::max);
    assert!(worst < 1e-4, "{from}->{to} worst error {worst}");
    Ok(())
}

const REFUSED_BEFORE: [(u32, u32); 4] = [
    (11_025, 32_000),
    (11_025, 96_000),
    (11_025, 192_000),
    (22_050, 192_000),
];

#[test]
fn pairs_that_need_more_than_1024_phases_are_accepted() -> Result<(), AudioError> {
    for (from, to) in REFUSED_BEFORE {
        Resampler::new(from, to)?;
    }
    Ok(())
}

#[test]
fn the_formerly_refused_pairs_match_a_direct_windowed_sinc() -> Result<(), AudioError> {
    for (from, to) in REFUSED_BEFORE {
        for hz in [220.0, 1_000.0, 3_000.0] {
            let input = tone(hz, from, 1_500);
            assert_matches_reference(from, to, &input, 256)?;
        }
    }
    Ok(())
}

#[test]
fn the_phase_limit_and_one_over_both_match_a_direct_windowed_sinc() -> Result<(), AudioError> {
    for (from, to) in [(1, 1_024), (1, 1_025), (2, 2_049), (3, 2_560)] {
        let input = tone(0.1, from, 200);
        assert_matches_reference(from, to, &input, 17)?;
    }
    Ok(())
}

#[test]
fn the_formerly_refused_pairs_keep_length_and_do_not_depend_on_chunking() -> Result<(), AudioError>
{
    for (from, to) in REFUSED_BEFORE {
        let input = tone(440.0, from, from as usize / 4);
        let whole = run(from, to, &input, input.len())?;
        let expected = (input.len() as u64 * u64::from(to) + u64::from(from) / 2) / u64::from(from);
        assert_eq!(whole.len() as u64, expected, "{from}->{to}");
        assert_eq!(whole, run(from, to, &input, 97)?, "{from}->{to}");
    }
    Ok(())
}

#[test]
fn the_formerly_refused_pairs_keep_the_level_of_a_tone() -> Result<(), AudioError> {
    for (from, to) in REFUSED_BEFORE {
        let out = run(from, to, &tone(1_000.0, from, from as usize / 2), 441)?;
        let middle = &out[out.len() / 4..out.len() * 3 / 4];
        let expected = 0.5 / 2.0_f32.sqrt();
        assert!(
            (rms(middle) - expected).abs() < 0.01 * expected,
            "{from}->{to}"
        );
    }
    Ok(())
}

#[test]
fn upsampling_of_up_to_2560_phases_is_accepted_and_one_over_is_invalid() -> Result<(), AudioError> {
    Resampler::new(1, 2_560)?;
    assert!(matches!(
        Resampler::new(1, 2_561),
        Err(AudioError::InvalidConfig(_))
    ));
    Ok(())
}

#[test]
fn downsampling_that_needs_more_than_1024_phases_stays_invalid() {
    assert!(matches!(
        Resampler::new(1_027, 1_025),
        Err(AudioError::InvalidConfig(_))
    ));
}

#[cfg(target_os = "linux")]
fn fingerprint(from: u32, to: u32) -> Result<u64, AudioError> {
    let input = tone(1_234.0, from, 3_000);
    let out = run(from, to, &input, 211)?;
    Ok(out.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, v| {
        (h ^ u64::from(v.to_bits())).wrapping_mul(0x0100_0000_01b3)
    }))
}

// The expected hashes were taken on Linux before this change; the sine and cosine
// of other platforms' maths libraries round differently, so the bits are checked there only.
#[cfg(target_os = "linux")]
#[test]
fn pairs_within_the_table_limit_produce_the_same_bits_as_before() -> Result<(), AudioError> {
    let got = [
        (16_000, 48_000),
        (44_100, 16_000),
        (1, 1_024),
        (4_095, 1_024),
    ]
    .iter()
    .map(|&(f, t)| fingerprint(f, t))
    .collect::<Result<Vec<u64>, AudioError>>()?;
    assert_eq!(
        got,
        vec![
            11_143_923_035_684_260_401,
            5_351_670_667_018_755_774,
            7_276_253_352_137_832_363,
            12_303_919_203_905_825_353
        ]
    );
    Ok(())
}
