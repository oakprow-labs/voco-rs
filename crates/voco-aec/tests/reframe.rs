use voco_aec::{Aec, AecError, PassthroughAec, Reframer};

fn ramp(len: usize) -> Vec<f32> {
    (0..len).map(|i| i as f32 / 512.0 - 0.25).collect()
}

fn collect(
    reframer: &mut Reframer,
    chunk: &[f32],
    frames: &mut Vec<Vec<f32>>,
) -> Result<usize, AecError> {
    reframer.push(chunk, |frame| {
        frames.push(frame.to_vec());
        Ok(())
    })
}

#[test]
fn zero_frame_length_is_refused() {
    assert!(matches!(Reframer::new(0), Err(AecError::InvalidConfig(_))));
    let one = Reframer::new(1).unwrap();
    assert_eq!(one.frame_len(), 1);
    assert_eq!(one.pending(), 0);
}

#[test]
fn frame_length_is_bounded_at_one_second_of_192_khz() {
    assert_eq!(Reframer::MAX_FRAME_LEN, 192_000);
    let under = Reframer::new(Reframer::MAX_FRAME_LEN - 1).unwrap();
    assert_eq!(under.frame_len(), Reframer::MAX_FRAME_LEN - 1);
    let at = Reframer::new(Reframer::MAX_FRAME_LEN).unwrap();
    assert_eq!(at.frame_len(), Reframer::MAX_FRAME_LEN);
    for len in [Reframer::MAX_FRAME_LEN + 1, usize::MAX / 4 + 1, usize::MAX] {
        assert!(
            matches!(Reframer::new(len), Err(AecError::InvalidConfig(_))),
            "{len}"
        );
    }
}

#[test]
fn a_whole_frame_at_the_bound_passes_through() {
    let mut reframer = Reframer::new(Reframer::MAX_FRAME_LEN).unwrap();
    let chunk = ramp(Reframer::MAX_FRAME_LEN);
    let mut frames = Vec::new();
    assert_eq!(collect(&mut reframer, &chunk, &mut frames).unwrap(), 1);
    assert_eq!(frames, [chunk]);
}

#[test]
fn a_frame_length_of_one_passes_every_sample_alone() {
    let mut reframer = Reframer::new(1).unwrap();
    let mut frames = Vec::new();
    assert_eq!(
        collect(&mut reframer, &[0.1, 0.2, 0.3], &mut frames).unwrap(),
        3
    );
    assert_eq!(frames, vec![vec![0.1], vec![0.2], vec![0.3]]);
    assert_eq!(reframer.pending(), 0);
}

#[test]
fn chunks_of_one_sample_make_a_frame_at_the_last_sample() {
    let input = ramp(4);
    let mut reframer = Reframer::new(4).unwrap();
    let mut frames = Vec::new();
    for (i, sample) in input.iter().enumerate() {
        let emitted = collect(&mut reframer, &[*sample], &mut frames).unwrap();
        if i < 3 {
            assert_eq!(emitted, 0);
            assert_eq!(reframer.pending(), i + 1);
        } else {
            assert_eq!(emitted, 1);
            assert_eq!(reframer.pending(), 0);
        }
    }
    assert_eq!(frames, vec![input]);
}

#[test]
fn a_chunk_one_short_of_a_frame_is_kept_until_the_next_sample() {
    let input = ramp(160);
    let mut reframer = Reframer::new(160).unwrap();
    let mut frames = Vec::new();
    assert_eq!(
        collect(&mut reframer, &input[..159], &mut frames).unwrap(),
        0
    );
    assert_eq!(reframer.pending(), 159);
    assert!(frames.is_empty());
    assert_eq!(
        collect(&mut reframer, &input[159..], &mut frames).unwrap(),
        1
    );
    assert_eq!(reframer.pending(), 0);
    assert_eq!(frames, vec![input]);
}

#[test]
fn a_chunk_of_exactly_one_frame_is_one_frame() {
    let input = ramp(160);
    let mut reframer = Reframer::new(160).unwrap();
    let mut frames = Vec::new();
    assert_eq!(collect(&mut reframer, &input, &mut frames).unwrap(), 1);
    assert_eq!(reframer.pending(), 0);
    assert_eq!(frames, vec![input]);
}

#[test]
fn a_chunk_one_past_a_frame_keeps_one_sample() {
    let input = ramp(161);
    let mut reframer = Reframer::new(160).unwrap();
    let mut frames = Vec::new();
    assert_eq!(collect(&mut reframer, &input, &mut frames).unwrap(), 1);
    assert_eq!(reframer.pending(), 1);
    assert_eq!(frames, vec![input[..160].to_vec()]);
    assert_eq!(reframer.flush(), &input[160..]);
}

#[test]
fn many_frames_at_once_come_out_in_order() {
    let input = ramp(160 * 7 + 3);
    let mut reframer = Reframer::new(160).unwrap();
    let mut frames = Vec::new();
    assert_eq!(collect(&mut reframer, &input, &mut frames).unwrap(), 7);
    assert_eq!(reframer.pending(), 3);
    for (i, frame) in frames.iter().enumerate() {
        assert_eq!(frame[..], input[i * 160..(i + 1) * 160]);
    }
}

#[test]
fn the_remainder_is_carried_across_pushes() {
    let input = ramp(1000);
    let mut reframer = Reframer::new(160).unwrap();
    let mut frames = Vec::new();
    let mut start = 0;
    for len in [100, 100, 161, 0, 319, 1, 159, 160] {
        collect(&mut reframer, &input[start..start + len], &mut frames).unwrap();
        start += len;
        assert_eq!(reframer.pending(), start % 160);
    }
    assert_eq!(start, 1000);
    assert_eq!(frames.len(), 6);
    assert_eq!(frames.concat()[..], input[..960]);
    assert_eq!(reframer.flush(), &input[960..]);
}

#[test]
fn an_empty_chunk_changes_nothing() {
    let mut reframer = Reframer::new(4).unwrap();
    let mut frames = Vec::new();
    assert_eq!(collect(&mut reframer, &[], &mut frames).unwrap(), 0);
    collect(&mut reframer, &[1.0, 2.0], &mut frames).unwrap();
    assert_eq!(collect(&mut reframer, &[], &mut frames).unwrap(), 0);
    assert_eq!(reframer.pending(), 2);
    assert!(frames.is_empty());
}

#[test]
fn reset_drops_the_remainder() {
    let mut reframer = Reframer::new(4).unwrap();
    let mut frames = Vec::new();
    collect(&mut reframer, &[1.0, 2.0, 3.0], &mut frames).unwrap();
    reframer.reset();
    assert_eq!(reframer.pending(), 0);
    assert!(reframer.flush().is_empty());
    collect(&mut reframer, &[5.0, 6.0, 7.0, 8.0, 9.0], &mut frames).unwrap();
    assert_eq!(frames, vec![vec![5.0, 6.0, 7.0, 8.0]]);
    assert_eq!(reframer.pending(), 1);
}

#[test]
fn flush_returns_the_remainder_as_a_short_frame_and_empties_it() {
    let mut reframer = Reframer::new(4).unwrap();
    let mut frames = Vec::new();
    collect(&mut reframer, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &mut frames).unwrap();
    assert_eq!(reframer.flush(), &[5.0, 6.0]);
    assert_eq!(reframer.pending(), 0);
    assert!(reframer.flush().is_empty());
}

#[test]
fn flush_with_nothing_pending_is_empty() {
    let mut reframer = Reframer::new(4).unwrap();
    assert!(reframer.flush().is_empty());
    let mut frames = Vec::new();
    collect(&mut reframer, &[1.0, 2.0, 3.0, 4.0], &mut frames).unwrap();
    assert!(reframer.flush().is_empty());
}

#[test]
fn flush_padded_fills_the_frame_with_zeros() {
    let mut reframer = Reframer::new(4).unwrap();
    let mut frames = Vec::new();
    collect(&mut reframer, &[1.0, 2.0, 3.0, 4.0, 5.0], &mut frames).unwrap();
    assert_eq!(reframer.flush_padded(), Some(&[5.0, 0.0, 0.0, 0.0][..]));
    assert_eq!(reframer.pending(), 0);
    assert_eq!(reframer.flush_padded(), None);
}

#[test]
fn flush_padded_one_short_of_a_frame_pads_one_zero() {
    let mut reframer = Reframer::new(4).unwrap();
    let mut frames = Vec::new();
    collect(&mut reframer, &[1.0, 2.0, 3.0], &mut frames).unwrap();
    assert_eq!(reframer.flush_padded(), Some(&[1.0, 2.0, 3.0, 0.0][..]));
}

#[test]
fn flush_padded_with_nothing_pending_gives_no_frame() {
    let mut reframer = Reframer::new(4).unwrap();
    assert_eq!(reframer.flush_padded(), None);
    let mut frames = Vec::new();
    collect(&mut reframer, &[1.0, 2.0, 3.0, 4.0], &mut frames).unwrap();
    assert_eq!(reframer.flush_padded(), None);
}

#[test]
fn padding_does_not_leak_into_later_frames() {
    let mut reframer = Reframer::new(4).unwrap();
    let mut frames = Vec::new();
    collect(&mut reframer, &[1.0], &mut frames).unwrap();
    reframer.flush_padded();
    collect(&mut reframer, &[2.0, 3.0, 4.0, 5.0, 6.0, 7.0], &mut frames).unwrap();
    assert_eq!(frames, vec![vec![2.0, 3.0, 4.0, 5.0]]);
    assert_eq!(reframer.flush(), &[6.0, 7.0]);
}

#[test]
fn an_error_from_the_callback_stops_the_push_and_drops_the_remainder() {
    let input = ramp(10);
    let mut reframer = Reframer::new(4).unwrap();
    let mut seen = 0;
    let result = reframer.push(&input, |_| {
        seen += 1;
        Err(AecError::Backend("stop".into()))
    });
    assert_eq!(result, Err(AecError::Backend("stop".into())));
    assert_eq!(seen, 1);
    assert_eq!(reframer.pending(), 0);
    let mut frames = Vec::new();
    collect(&mut reframer, &[1.0, 2.0, 3.0, 4.0], &mut frames).unwrap();
    assert_eq!(frames, vec![vec![1.0, 2.0, 3.0, 4.0]]);
}

#[test]
fn an_error_on_a_buffered_frame_drops_the_remainder() {
    let mut reframer = Reframer::new(4).unwrap();
    let mut frames = Vec::new();
    collect(&mut reframer, &[1.0, 2.0], &mut frames).unwrap();
    let result = reframer.push(&[3.0, 4.0, 5.0], |_| Err(AecError::Backend("x".into())));
    assert!(result.is_err());
    assert_eq!(reframer.pending(), 0);
}

#[test]
fn every_frame_has_exactly_frame_len_samples() {
    let input = ramp(5000);
    let mut reframer = Reframer::new(480).unwrap();
    let mut start = 0;
    for len in [1, 479, 480, 481, 997, 13, 2549] {
        reframer
            .push(&input[start..start + len], |frame| {
                assert_eq!(frame.len(), 480);
                Ok(())
            })
            .unwrap();
        start += len;
    }
    assert_eq!(start, 5000);
    assert_eq!(reframer.pending(), 5000 % 480);
}

#[test]
fn a_round_trip_through_passthrough_gives_back_the_same_samples_bit_for_bit() {
    let input: Vec<f32> = (0..16_000u32)
        .map(|i| f32::from_bits(0x3c00_0000 ^ i.wrapping_mul(2_654_435_761) >> 9))
        .collect();
    let mut aec = PassthroughAec::default();
    let mut near = Reframer::new(aec.frame_len()).unwrap();
    let mut far = Reframer::new(aec.frame_len()).unwrap();
    let mut out = vec![0.0; aec.frame_len()];
    let mut processed = Vec::new();
    let mut start = 0;
    for len in [1, 159, 160, 161, 333, 4000, 7, 11_179] {
        let chunk = &input[start..start + len];
        far.push(chunk, |frame| aec.push_far_end(frame)).unwrap();
        near.push(chunk, |frame| {
            aec.process(frame, &mut out)?;
            processed.extend_from_slice(&out);
            Ok(())
        })
        .unwrap();
        start += len;
    }
    assert_eq!(start, input.len());
    assert_eq!(processed.len(), 16_000);
    let bits = |s: &[f32]| s.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    assert_eq!(bits(&processed), bits(&input));
}
