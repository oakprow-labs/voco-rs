#![allow(clippy::expect_used)]

mod common;

use common::*;
use voco_testdata::{
    Audio, Cache, Error, LicenseAllowList, Manifest, Store, read_audio, read_flac, read_wav,
    sha256_hex, write_wav,
};

fn ramp(n: usize) -> Vec<i32> {
    (0..n).map(|i| (i as i32 * 37) % 65_536 - 32_768).collect()
}

fn as_f32(samples: &[i32]) -> Vec<f32> {
    samples.iter().map(|&s| s as f32 / 32768.0).collect()
}

fn invalid_flac(bytes: &[u8]) -> bool {
    matches!(read_flac(bytes), Err(Error::InvalidFlac(_)))
}

#[test]
fn decodes_16_bit_mono_exactly() {
    let samples = ramp(1000);
    let audio = read_flac(&flac_verbatim(16_000, 1, 16, &samples)).expect("decode");
    assert_eq!(audio.sample_rate, 16_000);
    assert_eq!(audio.samples, as_f32(&samples));
}

#[test]
fn full_scale_samples_map_like_wav() {
    let samples = vec![i32::from(i16::MIN), -1, 0, 1, i32::from(i16::MAX)];
    let audio = read_flac(&flac_verbatim(16_000, 1, 16, &samples)).expect("decode");
    assert_eq!(audio.samples[0], -1.0);
    assert_eq!(audio.samples[4], 32767.0 / 32768.0);
    let wav = read_wav(&write_wav(&audio)).expect("wav");
    assert_eq!(wav.samples, audio.samples);
}

#[test]
fn frames_are_joined_in_order_across_block_boundaries() {
    for n in [
        FLAC_BLOCK - 1,
        FLAC_BLOCK,
        FLAC_BLOCK + 1,
        3 * FLAC_BLOCK + 5,
    ] {
        let samples = ramp(n);
        let audio = read_flac(&flac_verbatim(24_000, 1, 16, &samples)).expect("decode");
        assert_eq!(audio.samples, as_f32(&samples), "{n} samples");
        assert_eq!(audio.sample_rate, 24_000);
    }
}

#[test]
fn only_16_bit_mono_is_accepted() {
    assert!(invalid_flac(&flac_verbatim(16_000, 2, 16, &ramp(200))));
    assert!(invalid_flac(&flac_verbatim(16_000, 1, 24, &[0, 1, -1])));
    assert!(invalid_flac(&flac_verbatim(16_000, 1, 8, &[0, 1, -1])));
}

#[test]
fn malformed_input_is_an_error_not_a_panic() {
    let good = flac_verbatim(16_000, 1, 16, &ramp(500));
    assert!(invalid_flac(b""));
    assert!(invalid_flac(b"fLaC"));
    assert!(invalid_flac(b"RIFF\0\0\0\0WAVE"));
    for cut in [4, 20, 42, good.len() / 2, good.len() - 1] {
        assert!(invalid_flac(&good[..cut]), "cut at {cut}");
    }
    let mut flipped = good.clone();
    let last = flipped.len() - 1;
    flipped[last] ^= 0xff;
    assert!(invalid_flac(&flipped));
}

#[test]
fn read_audio_picks_the_decoder_from_the_magic_bytes() {
    let samples = ramp(300);
    let flac = flac_verbatim(16_000, 1, 16, &samples);
    assert_eq!(
        read_audio(&flac).expect("flac"),
        read_flac(&flac).expect("flac")
    );
    let wav = write_wav(&Audio {
        sample_rate: 16_000,
        samples: as_f32(&samples),
    });
    assert_eq!(read_audio(&wav).expect("wav"), read_wav(&wav).expect("wav"));
    assert!(read_audio(b"OggS....").is_err());
}

#[test]
fn the_store_loads_a_flac_clip() {
    let samples = ramp(16_000);
    let flac = flac_verbatim(16_000, 1, 16, &samples);
    let manifest = Manifest::parse(&manifest_text(&dataset_toml(
        "flacs",
        "CC-BY-4.0",
        &clip_toml("f", "clips/a.flac", &sha256_hex(&flac)),
    )))
    .expect("manifest");
    let dir = TempDir::new();
    let fetcher = FakeFetcher::new(&[("clips/a.flac", flac)]);
    let store = Store::new(
        manifest,
        Cache::new(dir.path()),
        LicenseAllowList::default(),
        &fetcher,
    );
    let loaded = store.load("f").expect("load");
    assert_eq!(loaded.audio.samples, as_f32(&samples));
}

#[test]
fn the_stated_rate_is_checked_for_flac_too() {
    let flac = flac_verbatim(22_050, 1, 16, &ramp(100));
    let manifest = Manifest::parse(&manifest_text(&dataset_toml(
        "flacs",
        "CC-BY-4.0",
        &clip_toml("f", "clips/a.flac", &sha256_hex(&flac)),
    )))
    .expect("manifest");
    let dir = TempDir::new();
    let fetcher = FakeFetcher::new(&[("clips/a.flac", flac)]);
    let store = Store::new(
        manifest,
        Cache::new(dir.path()),
        LicenseAllowList::default(),
        &fetcher,
    );
    assert!(store.load("f").is_err());
}
