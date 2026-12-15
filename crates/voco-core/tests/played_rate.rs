use voco_core::{Error, HeardTextTracker, PlayedUpTo, TextRange};

fn convert(frames: u64, device_rate: u32, tts_rate: u32) -> u64 {
    let converted = PlayedUpTo::from_device_frames(frames, device_rate, tts_rate);
    assert!(
        converted.is_ok(),
        "{frames} frames at {device_rate} to {tts_rate}: {converted:?}"
    );
    converted.map_or(0, |played| played.0)
}

#[test]
fn equal_rates_are_the_identity() {
    for rate in [1, 16_000, 24_000, 44_100, 48_000, u32::MAX] {
        for frames in [0, 1, 2, 95, 96, 12_345, u64::MAX - 1, u64::MAX] {
            assert_eq!(convert(frames, rate, rate), frames, "{frames} at {rate}");
        }
    }
}

#[test]
fn halving_the_rate_rounds_down() {
    assert_eq!(convert(1, 48_000, 24_000), 0);
    assert_eq!(convert(2, 48_000, 24_000), 1);
    assert_eq!(convert(3, 48_000, 24_000), 1);
    assert_eq!(convert(4, 48_000, 24_000), 2);
    assert_eq!(convert(48_000, 48_000, 24_000), 24_000);
    assert_eq!(convert(48_001, 48_000, 24_000), 24_000);
}

#[test]
fn a_non_integer_ratio_rounds_down() {
    assert_eq!(convert(1, 44_100, 16_000), 0);
    assert_eq!(convert(2, 44_100, 16_000), 0);
    assert_eq!(convert(3, 44_100, 16_000), 1);
    assert_eq!(convert(440, 44_100, 16_000), 159);
    assert_eq!(convert(441, 44_100, 16_000), 160);
    assert_eq!(convert(1_000, 44_100, 16_000), 362);
    assert_eq!(convert(44_099, 44_100, 16_000), 15_999);
    assert_eq!(convert(44_100, 44_100, 16_000), 16_000);
}

#[test]
fn raising_the_rate_scales_up_exactly() {
    assert_eq!(convert(1, 16_000, 48_000), 3);
    assert_eq!(convert(2, 16_000, 48_000), 6);
    assert_eq!(convert(16_000, 16_000, 48_000), 48_000);
    assert_eq!(convert(1, 16_000, 44_100), 2);
    assert_eq!(convert(160, 16_000, 44_100), 441);
}

#[test]
fn zero_frames_is_zero_at_any_rates() {
    for (device, tts) in [
        (48_000, 24_000),
        (44_100, 16_000),
        (16_000, 48_000),
        (1, u32::MAX),
        (u32::MAX, 1),
    ] {
        assert_eq!(convert(0, device, tts), 0, "{device} to {tts}");
    }
}

#[test]
fn the_largest_count_converts_down_without_overflow() {
    assert_eq!(convert(u64::MAX, 48_000, 24_000), 9_223_372_036_854_775_807);
    assert_eq!(convert(u64::MAX, 48_000, 16_000), 6_148_914_691_236_517_205);
    assert_eq!(convert(u64::MAX, 44_100, 16_000), 6_692_696_262_570_358_862);
    assert_eq!(
        convert(u64::MAX, 48_000, 44_100),
        16_947_946_117_720_650_546
    );
    assert_eq!(
        convert(u64::MAX, u32::MAX, u32::MAX - 1),
        18_446_744_069_414_584_318
    );
    assert_eq!(
        convert(u64::MAX - 1, u32::MAX, u32::MAX - 1),
        18_446_744_069_414_584_317
    );
    assert_eq!(
        convert(u64::from(u32::MAX) - 1, u32::MAX, u32::MAX - 1),
        4_294_967_293
    );
    assert_eq!(
        convert(u64::MAX, u32::MAX, 1),
        u64::MAX / u64::from(u32::MAX)
    );
}

#[test]
fn the_largest_count_that_fits_converts_up_exactly() {
    assert_eq!(convert(u64::MAX / 3, 16_000, 48_000), u64::MAX);
    assert_eq!(convert(u64::MAX / 3 - 1, 16_000, 48_000), u64::MAX - 3);
}

#[test]
fn a_count_too_large_to_convert_up_saturates() {
    assert_eq!(convert(u64::MAX / 3 + 1, 16_000, 48_000), u64::MAX);
    assert_eq!(convert(u64::MAX, 16_000, 48_000), u64::MAX);
    assert_eq!(convert(u64::MAX, 16_000, 44_100), u64::MAX);
    assert_eq!(convert(u64::MAX, 1, u32::MAX), u64::MAX);
}

#[test]
fn a_zero_rate_is_an_error() {
    for (device, tts) in [(0, 16_000), (48_000, 0), (0, 0)] {
        for frames in [0, 1, u64::MAX] {
            assert!(
                matches!(
                    PlayedUpTo::from_device_frames(frames, device, tts),
                    Err(Error::Unsupported(_))
                ),
                "{frames} frames at {device} to {tts}"
            );
        }
    }
}

fn tracker_with_one_chunk(tts_frames: usize) -> HeardTextTracker {
    let mut tracker = HeardTextTracker::new();
    tracker.push_text("hello there");
    let pushed = tracker.push_audio(tts_frames, TextRange { start: 0, end: 6 });
    assert!(pushed.is_ok(), "{pushed:?}");
    tracker
}

fn heard_after(tracker: &HeardTextTracker, device_frames: u64, device: u32, tts: u32) -> &str {
    let played = PlayedUpTo::from_device_frames(device_frames, device, tts);
    assert!(played.is_ok(), "{played:?}");
    played.map_or("", |played| tracker.heard_text(played))
}

#[test]
fn a_chunk_is_heard_exactly_when_its_last_device_frame_has_played() {
    let tracker = tracker_with_one_chunk(96);
    assert_eq!(heard_after(&tracker, 287, 48_000, 16_000), "");
    assert_eq!(heard_after(&tracker, 288, 48_000, 16_000), "hello ");
    assert_eq!(heard_after(&tracker, 289, 48_000, 16_000), "hello ");

    let tracker = tracker_with_one_chunk(160);
    assert_eq!(heard_after(&tracker, 440, 44_100, 16_000), "");
    assert_eq!(heard_after(&tracker, 441, 44_100, 16_000), "hello ");

    let tracker = tracker_with_one_chunk(96);
    assert_eq!(heard_after(&tracker, 31, 16_000, 48_000), "");
    assert_eq!(heard_after(&tracker, 32, 16_000, 48_000), "hello ");
}
