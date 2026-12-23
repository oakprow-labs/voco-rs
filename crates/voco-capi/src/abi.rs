#![allow(unsafe_code)]
#![allow(non_camel_case_types)]

use std::cell::RefCell;
use std::ffi::{CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::{ptr, slice};

use voco_core::AudioFrame;
use voco_ffi::{Session, SessionError};

/// The version of this C interface, returned by [`voco_abi_version`].
pub const VOCO_ABI_VERSION: u32 = 1;

/// Success.
pub const VOCO_OK: i32 = 0;
/// Success, but no event was queued.
pub const VOCO_NO_EVENT: i32 = 1;
/// An argument was null, out of range or otherwise invalid.
pub const VOCO_ERR_INVALID_ARG: i32 = -1;
/// The caller's buffer is too small for the event or audio.
pub const VOCO_ERR_BUFFER_TOO_SMALL: i32 = -2;
/// The call is not allowed in the session's current state.
pub const VOCO_ERR_BAD_STATE: i32 = -3;
/// The session's backend failed.
pub const VOCO_ERR_BACKEND: i32 = -4;
/// A panic was caught at the interface. The session, if any, may be in an unspecified state.
pub const VOCO_ERR_PANIC: i32 = -5;

/// An opaque handle to a session. Create it with `voco_session_new_scripted` and release it with `voco_session_free`.
#[repr(C)]
pub struct voco_session {
    _private: [u8; 0],
}

/// Options for `voco_session_new_scripted`. The caller sets `size` to the size of the struct it was built against.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct voco_session_options {
    /// The size in bytes of this struct as the caller defines it. It lets later versions add fields; a value smaller than the first version's struct is refused.
    pub size: u32,
    /// Reserved. Must be 0.
    pub flags: u32,
}

const OPTIONS_V1_SIZE: u32 = size_of::<voco_session_options>() as u32;

thread_local! {
    static THREAD_ERROR: RefCell<CString> = RefCell::new(CString::default());
}

struct Handle {
    session: Session,
    error: CString,
}

fn message(text: &str) -> CString {
    CString::new(text.replace('\0', " ")).unwrap_or_default()
}

fn fail_thread(code: i32, text: &str) -> i32 {
    THREAD_ERROR.with(|e| *e.borrow_mut() = message(text));
    code
}

fn fail(handle: &mut Handle, code: i32, text: &str) -> i32 {
    handle.error = message(text);
    code
}

const PANIC_MESSAGE: &str = "internal panic";

fn guard(call: impl FnOnce() -> i32) -> i32 {
    catch_unwind(AssertUnwindSafe(call))
        .unwrap_or_else(|_| fail_thread(VOCO_ERR_PANIC, PANIC_MESSAGE))
}

/// Like [`guard`], and on a panic also sets the error of `session` when it is
/// not null.
///
/// # Safety
/// As for [`handle`]: `session` is null or live and unshared.
unsafe fn guard_session(session: *mut voco_session, call: impl FnOnce() -> i32) -> i32 {
    catch_unwind(AssertUnwindSafe(call)).unwrap_or_else(|_| {
        // SAFETY: the caller guarantees `session` is null or live and unshared;
        // any borrow of it inside `call` ended with the unwind.
        if let Some(h) = unsafe { handle(session) } {
            h.error = message(PANIC_MESSAGE);
        }
        fail_thread(VOCO_ERR_PANIC, PANIC_MESSAGE)
    })
}

/// Borrows the handle behind `session`, or `None` for null.
///
/// # Safety
/// `session` is null or came from `voco_session_new_scripted` and has not been
/// freed, and no other call uses it at the same time.
unsafe fn handle<'a>(session: *mut voco_session) -> Option<&'a mut Handle> {
    // SAFETY: the caller guarantees the pointer is null or a live `Handle`.
    unsafe { session.cast::<Handle>().as_mut() }
}

fn session_error(handle: &mut Handle, error: SessionError) -> i32 {
    match error {
        SessionError::BadState(text) => fail(handle, VOCO_ERR_BAD_STATE, text),
        SessionError::Backend(text) => fail(handle, VOCO_ERR_BACKEND, &text),
        other => fail(handle, VOCO_ERR_BACKEND, &other.to_string()),
    }
}

/// The [`VOCO_ABI_VERSION`] this library was built with.
#[unsafe(no_mangle)]
pub extern "C" fn voco_abi_version() -> u32 {
    VOCO_ABI_VERSION
}

/// Creates a session that runs the scripted fake conversation.
///
/// # Safety
/// `options` is null or points to a `voco_session_options` of at least
/// `options.size` bytes; `out` is null or valid for one pointer write.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn voco_session_new_scripted(
    options: *const voco_session_options,
    out: *mut *mut voco_session,
) -> i32 {
    guard(|| {
        if out.is_null() {
            return fail_thread(VOCO_ERR_INVALID_ARG, "out is null");
        }
        // SAFETY: `out` is non-null and the caller guarantees it is writable.
        unsafe { out.write(ptr::null_mut()) };
        if !options.is_null() {
            // SAFETY: the caller guarantees the size field is readable.
            let size = unsafe { options.cast::<u32>().read() };
            if size < OPTIONS_V1_SIZE {
                return fail_thread(VOCO_ERR_INVALID_ARG, "options.size is too small");
            }
            // SAFETY: `size` covers the whole v1 struct.
            if unsafe { (*options).flags } != 0 {
                return fail_thread(VOCO_ERR_INVALID_ARG, "options.flags must be 0");
            }
        }
        let handle = Box::new(Handle {
            session: Session::scripted(),
            error: CString::default(),
        });
        // SAFETY: `out` is non-null and writable, checked above.
        unsafe { out.write(Box::into_raw(handle).cast()) };
        VOCO_OK
    })
}

/// Frees a session. Null is allowed.
///
/// # Safety
/// `session` is null or a live session, and is not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn voco_session_free(session: *mut voco_session) {
    if !session.is_null() {
        // SAFETY: the caller guarantees `session` came from `Box::into_raw` of a
        // `Handle` and is not used again.
        drop(unsafe { Box::from_raw(session.cast::<Handle>()) });
    }
}

/// Appends mono f32 samples; the samples are copied.
///
/// # Safety
/// `session` is live; `samples` is valid for `len` floats (or null if `len` is 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn voco_session_feed_audio(
    session: *mut voco_session,
    samples: *const f32,
    len: usize,
    sample_rate: u32,
) -> i32 {
    let call = || {
        // SAFETY: the caller guarantees `session` is live and unshared.
        let Some(h) = (unsafe { handle(session) }) else {
            return fail_thread(VOCO_ERR_INVALID_ARG, "session is null");
        };
        if sample_rate == 0 || (samples.is_null() && len > 0) {
            return fail(h, VOCO_ERR_INVALID_ARG, "bad samples or sample_rate");
        }
        let data = if len == 0 {
            Vec::new()
        } else {
            // SAFETY: non-null and valid for `len` floats per the caller.
            unsafe { slice::from_raw_parts(samples, len) }.to_vec()
        };
        match h.session.feed(AudioFrame::new(data, sample_rate)) {
            Ok(()) => VOCO_OK,
            Err(e) => session_error(h, e),
        }
    };
    // SAFETY: the caller guarantees `session` is null or live and unshared.
    unsafe { guard_session(session, call) }
}

/// Ends the input and runs the conversation; events are then ready to pull.
///
/// # Safety
/// `session` is live and unshared.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn voco_session_finish_input(session: *mut voco_session) -> i32 {
    let call = || {
        // SAFETY: the caller guarantees `session` is live and unshared.
        let Some(h) = (unsafe { handle(session) }) else {
            return fail_thread(VOCO_ERR_INVALID_ARG, "session is null");
        };
        match h.session.finish() {
            Ok(()) => VOCO_OK,
            Err(e) => session_error(h, e),
        }
    };
    // SAFETY: the caller guarantees `session` is null or live and unshared.
    unsafe { guard_session(session, call) }
}

/// Drops queued events and stops the conversation. Idempotent.
///
/// Before `voco_session_finish_input`, later feed and finish calls still
/// return `VOCO_OK` but the session yields no events; after it, they return
/// `VOCO_ERR_BAD_STATE` as on a session that was not cancelled.
///
/// # Safety
/// `session` is live and unshared.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn voco_session_cancel(session: *mut voco_session) -> i32 {
    let call = || {
        // SAFETY: the caller guarantees `session` is live and unshared.
        let Some(h) = (unsafe { handle(session) }) else {
            return fail_thread(VOCO_ERR_INVALID_ARG, "session is null");
        };
        h.session.cancel();
        VOCO_OK
    };
    // SAFETY: the caller guarantees `session` is null or live and unshared.
    unsafe { guard_session(session, call) }
}

/// Pops the next event as a NUL-terminated JSON line into `buf`.
///
/// Returns `VOCO_NO_EVENT` when none is queued. If `cap` is too small the event
/// stays queued, `*len` gets the length without the NUL and the result is
/// `VOCO_ERR_BUFFER_TOO_SMALL`. On `VOCO_NO_EVENT` `*len` is not written.
///
/// # Safety
/// `session` is live and unshared; `buf` is valid for `cap` bytes (or null with
/// `cap` 0); `len` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn voco_session_next_event(
    session: *mut voco_session,
    buf: *mut c_char,
    cap: usize,
    len: *mut usize,
) -> i32 {
    let call = || {
        // SAFETY: the caller guarantees `session` is live and unshared.
        let Some(h) = (unsafe { handle(session) }) else {
            return fail_thread(VOCO_ERR_INVALID_ARG, "session is null");
        };
        if buf.is_null() && cap > 0 {
            return fail(h, VOCO_ERR_INVALID_ARG, "buf is null");
        }
        let Some(event) = h.session.peek_event() else {
            return VOCO_NO_EVENT;
        };
        let bytes = event.as_bytes();
        if !len.is_null() {
            // SAFETY: `len` is non-null and writable per the caller.
            unsafe { len.write(bytes.len()) };
        }
        if cap < bytes.len() + 1 {
            return fail(h, VOCO_ERR_BUFFER_TOO_SMALL, "buffer too small for event");
        }
        // SAFETY: `buf` is valid for `cap >= bytes.len() + 1` bytes and cannot
        // overlap the event text, which lives inside the session.
        unsafe {
            ptr::copy_nonoverlapping(bytes.as_ptr(), buf.cast::<u8>(), bytes.len());
            buf.add(bytes.len()).write(0);
        }
        h.session.pop_event();
        VOCO_OK
    };
    // SAFETY: the caller guarantees `session` is null or live and unshared.
    unsafe { guard_session(session, call) }
}

/// Copies the samples of the audio frame an event refers to by `id`.
///
/// # Safety
/// `session` is live and unshared; `out` is valid for `cap` floats (or null with
/// `cap` 0); `len` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn voco_session_read_audio(
    session: *mut voco_session,
    id: u64,
    out: *mut f32,
    cap: usize,
    len: *mut usize,
) -> i32 {
    let call = || {
        // SAFETY: the caller guarantees `session` is live and unshared.
        let Some(h) = (unsafe { handle(session) }) else {
            return fail_thread(VOCO_ERR_INVALID_ARG, "session is null");
        };
        if out.is_null() && cap > 0 {
            return fail(h, VOCO_ERR_INVALID_ARG, "out is null");
        }
        let Some(frame) = h.session.audio(id) else {
            return fail(h, VOCO_ERR_INVALID_ARG, "no audio with that id");
        };
        let samples = frame.samples.len();
        if !len.is_null() {
            // SAFETY: `len` is non-null and writable per the caller.
            unsafe { len.write(samples) };
        }
        if cap < samples {
            return fail(h, VOCO_ERR_BUFFER_TOO_SMALL, "buffer too small for audio");
        }
        if samples > 0 {
            // SAFETY: `out` is valid for `cap >= samples` floats and cannot
            // overlap the frame, which lives inside the session.
            unsafe { ptr::copy_nonoverlapping(frame.samples.as_ptr(), out, samples) };
        }
        VOCO_OK
    };
    // SAFETY: the caller guarantees `session` is null or live and unshared.
    unsafe { guard_session(session, call) }
}

/// The last error message of `session`, or of the calling thread when null.
///
/// The pointer stays valid until the next call on that session (or thread) that
/// fails, or until the session is freed. A call that fails with
/// `VOCO_ERR_PANIC` sets the message of the session it was given, if not null,
/// and of the calling thread.
///
/// # Safety
/// `session` is null or live and unshared.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn voco_last_error(session: *const voco_session) -> *const c_char {
    // SAFETY: the caller guarantees `session` is null or live and unshared.
    match unsafe { handle(session.cast_mut()) } {
        Some(h) => h.error.as_ptr(),
        None => THREAD_ERROR.with(|e| e.borrow().as_ptr()),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CStr;

    use super::*;

    fn last_error(session: *const voco_session) -> String {
        // SAFETY: `session` is null or live, and the string is read at once.
        unsafe { CStr::from_ptr(voco_last_error(session)) }
            .to_string_lossy()
            .into_owned()
    }

    fn new_session() -> *mut voco_session {
        let mut session = ptr::null_mut();
        // SAFETY: `session` is a valid out-pointer; null options select the defaults.
        let code = unsafe { voco_session_new_scripted(ptr::null(), &mut session) };
        assert_eq!(code, VOCO_OK);
        session
    }

    #[test]
    fn a_panic_with_a_session_sets_the_session_and_thread_errors() {
        let session = new_session();
        THREAD_ERROR.with(|e| *e.borrow_mut() = CString::default());
        // SAFETY: `session` is live and unshared.
        let code = unsafe { guard_session(session, || panic!("boom")) };
        assert_eq!(code, VOCO_ERR_PANIC);
        assert_eq!(last_error(session), "internal panic");
        assert_eq!(last_error(ptr::null()), "internal panic");
        // SAFETY: `session` is live and not used again.
        unsafe { voco_session_free(session) };
    }

    #[test]
    fn a_panic_without_a_session_sets_the_thread_error() {
        THREAD_ERROR.with(|e| *e.borrow_mut() = CString::default());
        // SAFETY: a null session is allowed.
        let code = unsafe { guard_session(ptr::null_mut(), || panic!("boom")) };
        assert_eq!(code, VOCO_ERR_PANIC);
        assert_eq!(last_error(ptr::null()), "internal panic");
    }

    #[test]
    fn a_call_that_does_not_panic_keeps_the_session_error() {
        let session = new_session();
        // SAFETY: `session` is live and `samples` is null with length 0.
        let code = unsafe { voco_session_feed_audio(session, ptr::null(), 0, 0) };
        assert_eq!(code, VOCO_ERR_INVALID_ARG);
        let before = last_error(session);
        // SAFETY: `session` is live and unshared.
        assert_eq!(unsafe { guard_session(session, || VOCO_OK) }, VOCO_OK);
        assert_eq!(last_error(session), before);
        // SAFETY: `session` is live and not used again.
        unsafe { voco_session_free(session) };
    }
}
