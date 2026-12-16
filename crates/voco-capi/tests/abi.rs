#![allow(unsafe_code)]

use std::ffi::{CStr, c_char};
use std::ptr;

use voco_capi::*;

const GOLDEN: &str = include_str!("../../voco-wire/tests/golden/fake_conversation.jsonl");

fn new_session() -> *mut voco_session {
    let mut session = ptr::null_mut();
    // SAFETY: `session` is a valid out-pointer; null options select the defaults.
    let code = unsafe { voco_session_new_scripted(ptr::null(), &mut session) };
    assert_eq!(code, VOCO_OK);
    assert!(!session.is_null());
    session
}

fn run_input(session: *mut voco_session) {
    let samples = [0.0f32; 160];
    for _ in 0..3 {
        // SAFETY: `session` is live and `samples` holds 160 floats.
        let code = unsafe { voco_session_feed_audio(session, samples.as_ptr(), 160, 16_000) };
        assert_eq!(code, VOCO_OK);
    }
    // SAFETY: `session` is live.
    assert_eq!(unsafe { voco_session_finish_input(session) }, VOCO_OK);
}

fn next_event(session: *mut voco_session, cap: usize) -> (i32, String, usize) {
    let mut buf = vec![0 as c_char; cap];
    let mut len = 0usize;
    // SAFETY: `buf` has `cap` bytes and `len` is a valid out-pointer.
    let code = unsafe { voco_session_next_event(session, buf.as_mut_ptr(), cap, &mut len) };
    let text = if code == VOCO_OK {
        // SAFETY: on success the library wrote a NUL-terminated string into `buf`.
        unsafe { CStr::from_ptr(buf.as_ptr()) }
            .to_string_lossy()
            .into_owned()
    } else {
        String::new()
    };
    (code, text, len)
}

#[test]
fn abi_version_matches_the_constant() {
    assert_eq!(voco_abi_version(), VOCO_ABI_VERSION);
    assert_eq!(VOCO_ABI_VERSION, 1);
}

#[test]
fn scripted_session_reproduces_the_golden_log() {
    let session = new_session();
    run_input(session);
    let mut log = String::new();
    loop {
        let (code, text, _) = next_event(session, 4096);
        if code == VOCO_NO_EVENT {
            break;
        }
        assert_eq!(code, VOCO_OK);
        log.push_str(&text);
        log.push('\n');
    }
    assert_eq!(log, GOLDEN);
    // SAFETY: `session` is live and not used again.
    unsafe { voco_session_free(session) };
}

#[test]
fn a_small_buffer_reports_the_size_and_keeps_the_event() {
    let session = new_session();
    run_input(session);
    let first = GOLDEN.lines().next().unwrap();
    let (code, _, len) = next_event(session, first.len());
    assert_eq!(code, VOCO_ERR_BUFFER_TOO_SMALL);
    assert_eq!(len, first.len());
    let (code, text, _) = next_event(session, first.len() + 1);
    assert_eq!(code, VOCO_OK);
    assert_eq!(text, first);
    // SAFETY: `session` is live and not used again.
    unsafe { voco_session_free(session) };
}

#[test]
fn audio_is_read_by_the_id_in_the_event() {
    let session = new_session();
    run_input(session);
    let mut out = vec![1.0f32; 272];
    let mut len = 0usize;
    // SAFETY: `out` holds 272 floats and `len` is a valid out-pointer.
    let code = unsafe { voco_session_read_audio(session, 0, out.as_mut_ptr(), 272, &mut len) };
    assert_eq!((code, len), (VOCO_OK, 272));
    assert!(out.iter().all(|s| *s == 0.0));
    // SAFETY: as above, with a buffer one float short.
    let code = unsafe { voco_session_read_audio(session, 0, out.as_mut_ptr(), 271, &mut len) };
    assert_eq!((code, len), (VOCO_ERR_BUFFER_TOO_SMALL, 272));
    // SAFETY: as above, with an id that does not exist.
    let code = unsafe { voco_session_read_audio(session, 1, out.as_mut_ptr(), 272, &mut len) };
    assert_eq!(code, VOCO_ERR_INVALID_ARG);
    // SAFETY: `session` is live and not used again.
    unsafe { voco_session_free(session) };
}

#[test]
fn cancel_drops_queued_events_and_later_input() {
    let session = new_session();
    run_input(session);
    // SAFETY: `session` is live.
    assert_eq!(unsafe { voco_session_cancel(session) }, VOCO_OK);
    assert_eq!(next_event(session, 4096).0, VOCO_NO_EVENT);
    // SAFETY: `session` is live and not used again.
    unsafe { voco_session_free(session) };
}

#[test]
fn feeding_after_finish_is_a_state_error_with_a_message() {
    let session = new_session();
    run_input(session);
    let samples = [0.0f32; 1];
    // SAFETY: `session` is live and `samples` holds one float.
    let code = unsafe { voco_session_feed_audio(session, samples.as_ptr(), 1, 16_000) };
    assert_eq!(code, VOCO_ERR_BAD_STATE);
    // SAFETY: `session` is live; the returned string is valid until the next call.
    let message = unsafe { CStr::from_ptr(voco_last_error(session)) };
    assert!(!message.to_bytes().is_empty());
    // SAFETY: `session` is live and not used again.
    unsafe { voco_session_free(session) };
}

#[test]
fn null_and_bad_arguments_are_errors_not_crashes() {
    // SAFETY: each call passes null where the contract says null is rejected.
    unsafe {
        assert_eq!(
            voco_session_new_scripted(ptr::null(), ptr::null_mut()),
            VOCO_ERR_INVALID_ARG
        );
        assert_eq!(
            voco_session_finish_input(ptr::null_mut()),
            VOCO_ERR_INVALID_ARG
        );
        assert_eq!(voco_session_cancel(ptr::null_mut()), VOCO_ERR_INVALID_ARG);
        voco_session_free(ptr::null_mut());
        assert!(!voco_last_error(ptr::null()).is_null());
    }
    let too_small = voco_session_options { size: 1, flags: 0 };
    let mut session = ptr::null_mut();
    // SAFETY: `too_small` and `session` are valid for the call.
    let code = unsafe { voco_session_new_scripted(&too_small, &mut session) };
    assert_eq!(code, VOCO_ERR_INVALID_ARG);
    assert!(session.is_null());
}

#[test]
fn error_codes_are_stable() {
    assert_eq!(
        [
            VOCO_OK,
            VOCO_NO_EVENT,
            VOCO_ERR_INVALID_ARG,
            VOCO_ERR_BUFFER_TOO_SMALL,
            VOCO_ERR_BAD_STATE,
            VOCO_ERR_BACKEND,
            VOCO_ERR_PANIC
        ],
        [0, 1, -1, -2, -3, -4, -5]
    );
}

#[test]
fn no_event_leaves_len_unwritten() {
    let session = new_session();
    let mut buf = [0 as c_char; 16];
    let mut len = 99usize;
    // SAFETY: `session` is live, `buf` has 16 bytes and `len` is a valid out-pointer.
    let code = unsafe { voco_session_next_event(session, buf.as_mut_ptr(), 16, &mut len) };
    assert_eq!((code, len), (VOCO_NO_EVENT, 99));
    // SAFETY: `session` is live and not used again.
    unsafe { voco_session_free(session) };
}

#[test]
fn input_after_a_cancel_before_finish_is_accepted_and_yields_no_events() {
    let session = new_session();
    let samples = [0.0f32; 160];
    // SAFETY: `session` is live and `samples` holds 160 floats.
    unsafe {
        assert_eq!(voco_session_cancel(session), VOCO_OK);
        assert_eq!(
            voco_session_feed_audio(session, samples.as_ptr(), 160, 16_000),
            VOCO_OK
        );
        assert_eq!(voco_session_finish_input(session), VOCO_OK);
    }
    assert_eq!(next_event(session, 4096).0, VOCO_NO_EVENT);
    // SAFETY: `session` is live and not used again.
    unsafe { voco_session_free(session) };
}

#[test]
fn input_after_finish_then_cancel_is_a_state_error() {
    let session = new_session();
    run_input(session);
    let samples = [0.0f32; 1];
    // SAFETY: `session` is live and `samples` holds one float.
    unsafe {
        assert_eq!(voco_session_cancel(session), VOCO_OK);
        assert_eq!(
            voco_session_feed_audio(session, samples.as_ptr(), 1, 16_000),
            VOCO_ERR_BAD_STATE
        );
        assert_eq!(voco_session_finish_input(session), VOCO_ERR_BAD_STATE);
    }
    assert_eq!(next_event(session, 4096).0, VOCO_NO_EVENT);
    // SAFETY: `session` is live and not used again.
    unsafe { voco_session_free(session) };
}
