use std::fmt::Display;

use crate::AudioError;

pub(crate) fn downmix(interleaved: &[f32], channels: usize, mono: &mut [f32]) {
    if channels == 0 {
        return;
    }
    let scale = channels as f32;
    for (frame, out) in interleaved.chunks_exact(channels).zip(mono) {
        *out = frame.iter().sum::<f32>() / scale;
    }
}

pub(crate) fn upmix(mono: &[f32], channels: usize, interleaved: &mut [f32]) {
    if channels == 0 {
        return;
    }
    let mut samples = mono.iter().copied().chain(std::iter::repeat(0.0));
    for frame in interleaved.chunks_exact_mut(channels) {
        frame.fill(samples.next().unwrap_or(0.0));
    }
}

pub(crate) fn fixed_buffer(requested: usize, supported: Option<(u32, u32)>) -> Option<u32> {
    let (min, max) = supported?;
    if requested == 0 || min > max {
        return None;
    }
    let requested = u32::try_from(requested).unwrap_or(u32::MAX);
    Some(requested.clamp(min, max))
}

pub(crate) fn channel_count(role: &str, channels: u16) -> Result<usize, AudioError> {
    if channels == 0 {
        return Err(AudioError::Device(format!(
            "default {role} device reports no channels"
        )));
    }
    Ok(usize::from(channels))
}

pub(crate) fn device_error(context: &str, err: impl Display) -> AudioError {
    AudioError::Device(format!("{context}: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downmix_averages_the_channels_of_each_frame() {
        let mut mono = [0.0; 3];
        downmix(&[1.0, 0.0, 0.5, -0.5, -1.0, -1.0], 2, &mut mono);
        assert_eq!(mono, [0.5, 0.0, -1.0]);
    }

    #[test]
    fn downmix_of_one_channel_is_a_copy() {
        let mut mono = [0.0; 3];
        downmix(&[0.25, -0.5, 1.0], 1, &mut mono);
        assert_eq!(mono, [0.25, -0.5, 1.0]);
    }

    #[test]
    fn downmix_of_six_channels_averages_all_six() {
        let mut mono = [0.0; 1];
        downmix(&[0.5, 0.5, 0.5, 0.5, 0.0, 1.0], 6, &mut mono);
        assert_eq!(mono, [0.5]);
    }

    #[test]
    fn downmix_ignores_a_trailing_partial_frame_and_extra_room() {
        let mut mono = [9.0; 3];
        downmix(&[1.0, 1.0, 0.5, 0.5, 7.0], 2, &mut mono);
        assert_eq!(mono, [1.0, 0.5, 9.0]);
    }

    #[test]
    fn downmix_of_zero_channels_touches_nothing() {
        let mut mono = [9.0; 2];
        downmix(&[1.0, 2.0], 0, &mut mono);
        assert_eq!(mono, [9.0, 9.0]);
    }

    #[test]
    fn upmix_copies_each_sample_to_every_channel() {
        let mut out = [0.0; 6];
        upmix(&[0.5, -0.25], 3, &mut out);
        assert_eq!(out, [0.5, 0.5, 0.5, -0.25, -0.25, -0.25]);
    }

    #[test]
    fn upmix_of_one_channel_is_a_copy() {
        let mut out = [0.0; 2];
        upmix(&[0.5, -0.25], 1, &mut out);
        assert_eq!(out, [0.5, -0.25]);
    }

    #[test]
    fn upmix_fills_missing_mono_samples_with_silence() {
        let mut out = [9.0; 6];
        upmix(&[0.5], 2, &mut out);
        assert_eq!(out, [0.5, 0.5, 0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn upmix_of_zero_channels_touches_nothing() {
        let mut out = [9.0; 2];
        upmix(&[1.0, 2.0], 0, &mut out);
        assert_eq!(out, [9.0, 9.0]);
    }

    #[test]
    fn upmix_then_downmix_returns_the_mono_signal() {
        let mono = [0.125, -0.5, 1.0, 0.0];
        let mut wide = [0.0; 8];
        upmix(&mono, 2, &mut wide);
        let mut back = [0.0; 4];
        downmix(&wide, 2, &mut back);
        assert_eq!(back, mono);
    }

    #[test]
    fn fixed_buffer_keeps_a_request_inside_the_range() {
        assert_eq!(fixed_buffer(480, Some((64, 4096))), Some(480));
    }

    #[test]
    fn fixed_buffer_accepts_exactly_the_minimum_and_the_maximum() {
        assert_eq!(fixed_buffer(64, Some((64, 4096))), Some(64));
        assert_eq!(fixed_buffer(4096, Some((64, 4096))), Some(4096));
    }

    #[test]
    fn fixed_buffer_clamps_one_frame_outside_the_range() {
        assert_eq!(fixed_buffer(63, Some((64, 4096))), Some(64));
        assert_eq!(fixed_buffer(4097, Some((64, 4096))), Some(4096));
    }

    #[test]
    fn fixed_buffer_clamps_a_request_too_large_for_u32() {
        assert_eq!(fixed_buffer(usize::MAX, Some((64, 4096))), Some(4096));
    }

    #[test]
    fn fixed_buffer_leaves_the_default_when_the_range_is_unknown_or_the_request_empty() {
        assert_eq!(fixed_buffer(480, None), None);
        assert_eq!(fixed_buffer(0, Some((64, 4096))), None);
    }

    #[test]
    fn fixed_buffer_accepts_a_range_of_one_size() {
        assert_eq!(fixed_buffer(480, Some((64, 64))), Some(64));
    }

    #[test]
    fn fixed_buffer_treats_an_inverted_range_as_unknown() {
        assert_eq!(fixed_buffer(480, Some((65, 64))), None);
        assert_eq!(fixed_buffer(480, Some((4096, 64))), None);
        assert_eq!(fixed_buffer(480, Some((u32::MAX, 0))), None);
    }

    #[test]
    fn channel_count_accepts_one_or_more_channels() {
        assert_eq!(channel_count("output", 1), Ok(1));
        assert_eq!(channel_count("output", 8), Ok(8));
    }

    #[test]
    fn channel_count_rejects_zero_channels_naming_the_role() {
        match channel_count("input", 0) {
            Err(AudioError::Device(message)) => assert!(message.contains("input")),
            other => panic!("expected a device error, got {other:?}"),
        }
    }

    #[test]
    fn device_error_carries_the_context_and_the_cause() {
        assert_eq!(
            device_error("build output stream", "device busy"),
            AudioError::Device("build output stream: device busy".into())
        );
    }
}
