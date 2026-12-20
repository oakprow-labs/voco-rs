use voco_audio::{AudioError, PlaybackBuffer};

fn ramp(n: usize) -> Vec<f32> {
    (1..=n).map(|i| i as f32).collect()
}

#[test]
fn zero_capacity_is_invalid() {
    assert!(matches!(
        PlaybackBuffer::new(0),
        Err(AudioError::InvalidConfig(_))
    ));
}

#[test]
fn a_new_buffer_is_empty() -> Result<(), AudioError> {
    let b = PlaybackBuffer::new(8)?;
    assert_eq!((b.len(), b.free(), b.capacity()), (0, 8, 8));
    assert!(b.is_empty());
    assert_eq!((b.played_frames(), b.underruns()), (0, 0));
    Ok(())
}

#[test]
fn push_exactly_full_accepts_everything() -> Result<(), AudioError> {
    let b = PlaybackBuffer::new(8)?;
    assert_eq!(b.push(&ramp(8)), 8);
    assert_eq!((b.len(), b.free()), (8, 0));
    Ok(())
}

#[test]
fn push_one_sample_under_full_leaves_room_for_one() -> Result<(), AudioError> {
    let b = PlaybackBuffer::new(8)?;
    assert_eq!(b.push(&ramp(7)), 7);
    assert_eq!(b.free(), 1);
    assert_eq!(b.push(&[8.0]), 1);
    assert_eq!(b.free(), 0);
    Ok(())
}

#[test]
fn push_one_sample_over_full_drops_the_excess() -> Result<(), AudioError> {
    let b = PlaybackBuffer::new(8)?;
    assert_eq!(b.push(&ramp(9)), 8);
    let mut out = [0.0; 8];
    assert_eq!(b.render(&mut out), 8);
    assert_eq!(out.to_vec(), ramp(8));
    Ok(())
}

#[test]
fn push_into_a_full_buffer_accepts_nothing() -> Result<(), AudioError> {
    let b = PlaybackBuffer::new(8)?;
    b.push(&ramp(8));
    assert_eq!(b.push(&[9.0]), 0);
    assert_eq!(b.len(), 8);
    Ok(())
}

#[test]
fn render_returns_frames_in_order_and_counts_them() -> Result<(), AudioError> {
    let b = PlaybackBuffer::new(8)?;
    b.push(&ramp(8));
    let mut out = [0.0; 5];
    assert_eq!(b.render(&mut out), 5);
    assert_eq!(out.to_vec(), ramp(5));
    assert_eq!((b.played_frames(), b.len(), b.underruns()), (5, 3, 0));
    Ok(())
}

#[test]
fn a_buffer_drained_exactly_is_not_an_underrun() -> Result<(), AudioError> {
    let b = PlaybackBuffer::new(8)?;
    b.push(&ramp(8));
    let mut out = [0.0; 8];
    assert_eq!(b.render(&mut out), 8);
    assert_eq!(b.underruns(), 0);
    Ok(())
}

#[test]
fn a_short_render_pads_with_silence_and_counts_one_underrun() -> Result<(), AudioError> {
    let b = PlaybackBuffer::new(8)?;
    b.push(&ramp(3));
    let mut out = [9.0; 8];
    assert_eq!(b.render(&mut out), 3);
    assert_eq!(out[..3].to_vec(), ramp(3));
    assert_eq!(out[3..].to_vec(), vec![0.0; 5]);
    assert_eq!((b.played_frames(), b.underruns()), (3, 1));
    Ok(())
}

#[test]
fn padding_is_not_counted_as_played() -> Result<(), AudioError> {
    let b = PlaybackBuffer::new(8)?;
    b.push(&ramp(3));
    let mut out = [0.0; 8];
    b.render(&mut out);
    b.render(&mut out);
    assert_eq!(b.played_frames(), 3);
    Ok(())
}

#[test]
fn a_starvation_episode_counts_once_until_a_full_render_ends_it() -> Result<(), AudioError> {
    let b = PlaybackBuffer::new(8)?;
    let mut out = [0.0; 4];
    b.push(&ramp(2));
    b.render(&mut out);
    b.render(&mut out);
    b.render(&mut out);
    assert_eq!(b.underruns(), 1);
    b.push(&ramp(4));
    assert_eq!(b.render(&mut out), 4);
    assert_eq!(b.underruns(), 1);
    b.render(&mut out);
    assert_eq!(b.underruns(), 2);
    Ok(())
}

#[test]
fn a_buffer_that_was_never_fed_is_idle_not_underrun() -> Result<(), AudioError> {
    let b = PlaybackBuffer::new(8)?;
    let mut out = [1.0; 4];
    assert_eq!(b.render(&mut out), 0);
    assert_eq!(out, [0.0; 4]);
    assert_eq!(b.underruns(), 0);
    Ok(())
}

#[test]
fn pause_renders_silence_and_holds_the_counter() -> Result<(), AudioError> {
    let b = PlaybackBuffer::new(8)?;
    b.push(&ramp(8));
    b.pause();
    assert!(b.is_paused());
    let mut out = [1.0; 4];
    assert_eq!(b.render(&mut out), 0);
    assert_eq!(out, [0.0; 4]);
    assert_eq!((b.played_frames(), b.len(), b.underruns()), (0, 8, 0));
    b.resume();
    assert!(!b.is_paused());
    assert_eq!(b.render(&mut out), 4);
    assert_eq!(out.to_vec(), ramp(4));
    assert_eq!(b.played_frames(), 4);
    Ok(())
}

#[test]
fn flush_drops_unplayed_frames_and_returns_their_count() -> Result<(), AudioError> {
    let b = PlaybackBuffer::new(16)?;
    b.push(&ramp(10));
    let mut out = [0.0; 4];
    b.render(&mut out);
    assert_eq!(b.flush(), 6);
    assert_eq!(b.len(), 0);
    Ok(())
}

#[test]
fn the_counter_after_a_flush_counts_only_what_was_handed_out() -> Result<(), AudioError> {
    let b = PlaybackBuffer::new(16)?;
    b.push(&ramp(10));
    let mut out = [0.0; 4];
    b.render(&mut out);
    b.flush();
    assert_eq!(b.played_frames(), 4);
    b.render(&mut out);
    assert_eq!(b.played_frames(), 4);
    b.push(&ramp(4));
    b.render(&mut out);
    assert_eq!(b.played_frames(), 8);
    Ok(())
}

#[test]
fn silence_after_a_flush_is_not_an_underrun() -> Result<(), AudioError> {
    let b = PlaybackBuffer::new(16)?;
    b.push(&ramp(10));
    b.flush();
    let mut out = [0.0; 4];
    b.render(&mut out);
    b.render(&mut out);
    assert_eq!(b.underruns(), 0);
    Ok(())
}

#[test]
fn flushing_twice_drops_nothing_the_second_time() -> Result<(), AudioError> {
    let b = PlaybackBuffer::new(16)?;
    b.push(&ramp(10));
    assert_eq!(b.flush(), 10);
    assert_eq!(b.flush(), 0);
    assert_eq!(b.played_frames(), 0);
    Ok(())
}

#[test]
fn flushing_a_full_buffer_drops_exactly_its_capacity_and_leaves_room_for_all_of_it()
-> Result<(), AudioError> {
    let b = PlaybackBuffer::new(8)?;
    assert_eq!(b.push(&ramp(9)), 8);
    assert_eq!(b.free(), 0);
    assert_eq!(b.flush(), 8);
    assert_eq!(b.free(), 8);
    assert_eq!(b.played_frames(), 0);
    Ok(())
}

#[test]
fn a_flush_after_the_last_frame_was_rendered_drops_nothing() -> Result<(), AudioError> {
    let b = PlaybackBuffer::new(8)?;
    b.push(&ramp(8));
    let mut out = [0.0; 8];
    assert_eq!(b.render(&mut out), 8);
    assert_eq!(b.flush(), 0);
    assert_eq!(b.played_frames(), 8);
    assert_eq!(b.underruns(), 0);
    Ok(())
}

#[test]
fn a_flush_one_frame_before_the_end_drops_that_frame_and_plays_the_rest_as_counted()
-> Result<(), AudioError> {
    let b = PlaybackBuffer::new(8)?;
    b.push(&ramp(8));
    let mut out = [0.0; 7];
    assert_eq!(b.render(&mut out), 7);
    assert_eq!(b.flush(), 1);
    assert_eq!(b.played_frames(), 7);
    assert_eq!(b.played_frames() + 1, 8);
    Ok(())
}

#[test]
fn flush_leaves_the_paused_state_alone() -> Result<(), AudioError> {
    let b = PlaybackBuffer::new(16)?;
    b.push(&ramp(10));
    b.pause();
    b.flush();
    assert!(b.is_paused());
    b.push(&ramp(4));
    let mut out = [0.0; 4];
    assert_eq!(b.render(&mut out), 0);
    b.resume();
    assert_eq!(b.render(&mut out), 4);
    Ok(())
}

#[test]
fn clones_share_one_buffer() -> Result<(), AudioError> {
    let b = PlaybackBuffer::new(8)?;
    let producer = b.clone();
    producer.push(&ramp(3));
    assert_eq!(b.len(), 3);
    let mut out = [0.0; 3];
    b.render(&mut out);
    assert_eq!(producer.played_frames(), 3);
    Ok(())
}
