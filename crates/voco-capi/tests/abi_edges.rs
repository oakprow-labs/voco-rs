#![allow(unsafe_code)]

use std::ffi::{CStr, c_char};
use std::ptr;

use voco_capi::*;

const FRAME_SAMPLES: usize = 272;
const SENTINEL: f32 = 7.0;

fn new_session() -> *mut voco_session {
    let mut session = ptr::null_mut();
    // SAFETY: `session` is a valid out-pointer; null options select the defaults.
    let code = unsafe { voco_session_new_scripted(ptr::null(), &mut session) };
    assert_eq!(code, VOCO_OK);
    session
}

fn finished_session() -> *mut voco_session {
    let session = new_session();
    let samples = [0.0f32; 160];
    for _ in 0..3 {
        // SAFETY: `session` is live and `samples` holds 160 floats.
        let code = unsafe { voco_session_feed_audio(session, samples.as_ptr(), 160, 16_000) };
        assert_eq!(code, VOCO_OK);
    }
    // SAFETY: `session` is live.
    assert_eq!(unsafe { voco_session_finish_input(session) }, VOCO_OK);
    session
}

fn last_error(session: *const voco_session) -> String {
    // SAFETY: `session` is null or live, and the string is copied at once.
    unsafe { CStr::from_ptr(voco_last_error(session)) }
        .to_string_lossy()
        .into_owned()
}

fn free(session: *mut voco_session) {
    // SAFETY: `session` is live and not used again.
    unsafe { voco_session_free(session) };
}

fn read(session: *mut voco_session, id: u64, buf: &mut [f32], len: &mut usize) -> i32 {
    // SAFETY: `buf` is valid for `buf.len()` floats and `len` is a valid out-pointer.
    unsafe { voco_session_read_audio(session, id, buf.as_mut_ptr(), buf.len(), len) }
}

#[test]
fn read_audio_with_capacity_exactly_the_frame_size_copies_it() {
    let session = finished_session();
    let mut buf = vec![SENTINEL; FRAME_SAMPLES];
    let mut len = 0;
    assert_eq!(read(session, 0, &mut buf, &mut len), VOCO_OK);
    assert_eq!(len, FRAME_SAMPLES);
    assert!(buf.iter().all(|s| *s == 0.0));
    free(session);
}

#[test]
fn read_audio_with_one_float_to_spare_leaves_the_spare_untouched() {
    let session = finished_session();
    let mut buf = vec![SENTINEL; FRAME_SAMPLES + 1];
    let mut len = 0;
    assert_eq!(read(session, 0, &mut buf, &mut len), VOCO_OK);
    assert_eq!(len, FRAME_SAMPLES);
    assert!(buf[..FRAME_SAMPLES].iter().all(|s| *s == 0.0));
    assert_eq!(buf[FRAME_SAMPLES], SENTINEL);
    free(session);
}

#[test]
fn read_audio_with_one_float_short_reports_the_size_and_writes_nothing() {
    let session = finished_session();
    let mut buf = vec![SENTINEL; FRAME_SAMPLES - 1];
    let mut len = 0;
    assert_eq!(
        read(session, 0, &mut buf, &mut len),
        VOCO_ERR_BUFFER_TOO_SMALL
    );
    assert_eq!(len, FRAME_SAMPLES);
    assert!(buf.iter().all(|s| *s == SENTINEL));
    assert_eq!(last_error(session), "buffer too small for audio");
    free(session);
}

#[test]
fn a_short_read_keeps_the_frame_for_a_retry() {
    let session = finished_session();
    let mut short = vec![SENTINEL; FRAME_SAMPLES - 1];
    let mut len = 0;
    assert_eq!(
        read(session, 0, &mut short, &mut len),
        VOCO_ERR_BUFFER_TOO_SMALL
    );
    let mut buf = vec![SENTINEL; len];
    assert_eq!(read(session, 0, &mut buf, &mut len), VOCO_OK);
    assert_eq!(len, FRAME_SAMPLES);
    assert!(buf.iter().all(|s| *s == 0.0));
    free(session);
}

#[test]
fn read_audio_with_no_buffer_and_zero_capacity_sizes_the_frame() {
    let session = finished_session();
    let mut len = 0;
    // SAFETY: `out` is null with capacity 0 and `len` is a valid out-pointer.
    let code = unsafe { voco_session_read_audio(session, 0, ptr::null_mut(), 0, &mut len) };
    assert_eq!((code, len), (VOCO_ERR_BUFFER_TOO_SMALL, FRAME_SAMPLES));
    free(session);
}

#[test]
fn read_audio_accepts_a_null_len() {
    let session = finished_session();
    let mut buf = vec![SENTINEL; FRAME_SAMPLES];
    // SAFETY: `buf` holds `FRAME_SAMPLES` floats and `len` may be null.
    let code = unsafe {
        voco_session_read_audio(session, 0, buf.as_mut_ptr(), FRAME_SAMPLES, ptr::null_mut())
    };
    assert_eq!(code, VOCO_OK);
    assert!(buf.iter().all(|s| *s == 0.0));
    free(session);
}

#[test]
fn read_audio_with_a_null_buffer_and_capacity_is_an_invalid_argument() {
    let session = finished_session();
    let mut len = 99;
    // SAFETY: `len` is a valid out-pointer; the null buffer is the case under test.
    let code = unsafe { voco_session_read_audio(session, 0, ptr::null_mut(), 1, &mut len) };
    assert_eq!((code, len), (VOCO_ERR_INVALID_ARG, 99));
    assert_eq!(last_error(session), "out is null");
    free(session);
}

#[test]
fn read_audio_on_a_null_session_is_an_invalid_argument() {
    let mut buf = [SENTINEL; 4];
    let mut len = 99;
    assert_eq!(
        read(ptr::null_mut(), 0, &mut buf, &mut len),
        VOCO_ERR_INVALID_ARG
    );
    assert_eq!(len, 99);
    assert_eq!(last_error(ptr::null()), "session is null");
}

#[test]
fn an_unknown_audio_id_is_refused_without_writing_len_or_buffer() {
    let session = finished_session();
    for id in [1, 2, u64::MAX] {
        let mut buf = vec![SENTINEL; FRAME_SAMPLES];
        let mut len = 99;
        assert_eq!(read(session, id, &mut buf, &mut len), VOCO_ERR_INVALID_ARG);
        assert_eq!(len, 99);
        assert!(buf.iter().all(|s| *s == SENTINEL));
        assert_eq!(last_error(session), "no audio with that id");
    }
    free(session);
}

#[test]
fn audio_before_finish_is_unknown() {
    let session = new_session();
    let mut buf = vec![SENTINEL; FRAME_SAMPLES];
    let mut len = 99;
    assert_eq!(read(session, 0, &mut buf, &mut len), VOCO_ERR_INVALID_ARG);
    assert_eq!(len, 99);
    free(session);
}

#[test]
fn audio_stays_readable_after_all_events_are_consumed() {
    let session = finished_session();
    let mut buf = [0 as c_char; 4096];
    loop {
        let mut len = 0;
        // SAFETY: `buf` has 4096 bytes and `len` is a valid out-pointer.
        let code = unsafe { voco_session_next_event(session, buf.as_mut_ptr(), 4096, &mut len) };
        if code == VOCO_NO_EVENT {
            break;
        }
        assert_eq!(code, VOCO_OK);
    }
    for _ in 0..2 {
        let mut out = vec![SENTINEL; FRAME_SAMPLES];
        let mut len = 0;
        assert_eq!(read(session, 0, &mut out, &mut len), VOCO_OK);
        assert_eq!(len, FRAME_SAMPLES);
    }
    free(session);
}

#[test]
fn cancel_drops_the_audio() {
    let session = finished_session();
    // SAFETY: `session` is live.
    assert_eq!(unsafe { voco_session_cancel(session) }, VOCO_OK);
    let mut buf = vec![SENTINEL; FRAME_SAMPLES];
    let mut len = 99;
    assert_eq!(read(session, 0, &mut buf, &mut len), VOCO_ERR_INVALID_ARG);
    assert_eq!(len, 99);
    free(session);
}

#[test]
fn freeing_null_is_a_no_op() {
    // SAFETY: null is allowed.
    unsafe {
        voco_session_free(ptr::null_mut());
        voco_session_free(ptr::null_mut());
    }
}

#[test]
fn the_thread_error_starts_empty_and_is_not_null() {
    std::thread::spawn(|| {
        // SAFETY: a null session selects the thread error.
        let text = unsafe { voco_last_error(ptr::null()) };
        assert!(!text.is_null());
        assert_eq!(last_error(ptr::null()), "");
    })
    .join()
    .unwrap();
}

#[test]
fn a_refused_call_sets_the_session_error_and_not_the_thread_error() {
    std::thread::spawn(|| {
        let session = new_session();
        // SAFETY: `session` is live and the null samples with length 3 is the case under test.
        let code = unsafe { voco_session_feed_audio(session, ptr::null(), 3, 16_000) };
        assert_eq!(code, VOCO_ERR_INVALID_ARG);
        assert_eq!(last_error(session), "bad samples or sample_rate");
        assert_eq!(last_error(ptr::null()), "");
        free(session);
    })
    .join()
    .unwrap();
}

#[test]
fn a_null_session_call_sets_the_thread_error() {
    std::thread::spawn(|| {
        // SAFETY: a null session is refused.
        let code = unsafe { voco_session_cancel(ptr::null_mut()) };
        assert_eq!(code, VOCO_ERR_INVALID_ARG);
        assert_eq!(last_error(ptr::null()), "session is null");
    })
    .join()
    .unwrap();
}

#[test]
fn the_session_error_survives_a_later_success() {
    let session = new_session();
    let samples = [0.0f32; 4];
    // SAFETY: `session` is live and `samples` holds 4 floats.
    unsafe {
        assert_eq!(
            voco_session_feed_audio(session, samples.as_ptr(), 4, 0),
            VOCO_ERR_INVALID_ARG
        );
        assert_eq!(
            voco_session_feed_audio(session, samples.as_ptr(), 4, 16_000),
            VOCO_OK
        );
    }
    assert_eq!(last_error(session), "bad samples or sample_rate");
    free(session);
}

#[test]
fn feeding_a_zero_length_frame_is_accepted_with_or_without_a_pointer() {
    let session = new_session();
    let samples = [0.0f32; 1];
    // SAFETY: `session` is live; with length 0 neither pointer is read.
    unsafe {
        assert_eq!(
            voco_session_feed_audio(session, samples.as_ptr(), 0, 16_000),
            VOCO_OK
        );
        assert_eq!(
            voco_session_feed_audio(session, ptr::null(), 0, 16_000),
            VOCO_OK
        );
        assert_eq!(voco_session_finish_input(session), VOCO_OK);
    }
    free(session);
}

#[test]
fn feeding_a_zero_length_frame_still_needs_a_sample_rate() {
    let session = new_session();
    // SAFETY: `session` is live; with length 0 the pointer is not read.
    let code = unsafe { voco_session_feed_audio(session, ptr::null(), 0, 0) };
    assert_eq!(code, VOCO_ERR_INVALID_ARG);
    free(session);
}

#[test]
fn feeding_a_null_pointer_with_a_length_is_refused_and_the_session_survives() {
    let session = new_session();
    // SAFETY: `session` is live; the null pointer with length 1 is the case under test.
    let code = unsafe { voco_session_feed_audio(session, ptr::null(), 1, 16_000) };
    assert_eq!(code, VOCO_ERR_INVALID_ARG);
    let samples = [0.0f32; 1];
    // SAFETY: `session` is live and `samples` holds one float.
    unsafe {
        assert_eq!(
            voco_session_feed_audio(session, samples.as_ptr(), 1, 16_000),
            VOCO_OK
        );
        assert_eq!(voco_session_finish_input(session), VOCO_OK);
    }
    free(session);
}

fn call_every_function(session: *mut voco_session) -> [i32; 5] {
    let samples = [0.0f32; 1];
    let mut event = [0 as c_char; 64];
    let mut audio = [0.0f32; 1];
    let mut len = 0;
    // SAFETY: `session` is live; every buffer is valid for the capacity passed.
    unsafe {
        [
            voco_session_feed_audio(session, samples.as_ptr(), 1, 16_000),
            voco_session_finish_input(session),
            voco_session_cancel(session),
            voco_session_next_event(session, event.as_mut_ptr(), 64, &mut len),
            voco_session_read_audio(session, 0, audio.as_mut_ptr(), 1, &mut len),
        ]
    }
}

#[test]
fn every_call_after_a_cancel_before_finish_returns_a_code() {
    let session = new_session();
    // SAFETY: `session` is live.
    assert_eq!(unsafe { voco_session_cancel(session) }, VOCO_OK);
    assert_eq!(
        call_every_function(session),
        [
            VOCO_OK,
            VOCO_OK,
            VOCO_OK,
            VOCO_NO_EVENT,
            VOCO_ERR_INVALID_ARG
        ]
    );
    free(session);
}

#[test]
fn every_call_after_a_cancel_after_finish_returns_a_code() {
    let session = finished_session();
    // SAFETY: `session` is live.
    assert_eq!(unsafe { voco_session_cancel(session) }, VOCO_OK);
    assert_eq!(
        call_every_function(session),
        [
            VOCO_ERR_BAD_STATE,
            VOCO_ERR_BAD_STATE,
            VOCO_OK,
            VOCO_NO_EVENT,
            VOCO_ERR_INVALID_ARG
        ]
    );
    free(session);
}

#[test]
fn a_cancelled_session_still_reports_a_message_for_its_refusals() {
    let session = finished_session();
    // SAFETY: `session` is live.
    assert_eq!(unsafe { voco_session_cancel(session) }, VOCO_OK);
    call_every_function(session);
    assert!(!last_error(session).is_empty());
    free(session);
}
