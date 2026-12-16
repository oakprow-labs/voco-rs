/* voco C ABI, version 1. Working names; no stability promise before a publish
 * decision. Error codes are add-only. Structs start with their size. A session
 * is not thread-safe: use one session from one thread at a time. */
#ifndef VOCO_H
#define VOCO_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define VOCO_ABI_VERSION 1u

#define VOCO_OK 0
#define VOCO_NO_EVENT 1
#define VOCO_ERR_INVALID_ARG (-1)
#define VOCO_ERR_BUFFER_TOO_SMALL (-2)
#define VOCO_ERR_BAD_STATE (-3)
#define VOCO_ERR_BACKEND (-4)
#define VOCO_ERR_PANIC (-5)

typedef struct voco_session voco_session;

typedef struct voco_session_options {
    uint32_t size; /* set to sizeof(voco_session_options) */
    uint32_t flags; /* must be 0 */
} voco_session_options;

/* Compare with VOCO_ABI_VERSION before any other call. */
uint32_t voco_abi_version(void);

/* Creates a session that runs the scripted fake conversation. options may be
 * NULL. On error *out is NULL; read the message with voco_last_error(NULL). */
int32_t voco_session_new_scripted(const voco_session_options *options,
                                  voco_session **out);

/* NULL is allowed. */
void voco_session_free(voco_session *session);

/* Appends mono f32 samples; they are copied. */
int32_t voco_session_feed_audio(voco_session *session, const float *samples,
                                size_t len, uint32_t sample_rate);

/* Ends the input and runs the conversation; events are then ready. */
int32_t voco_session_finish_input(voco_session *session);

/* Drops queued events and stops the conversation. Idempotent. Before
 * voco_session_finish_input, later feed and finish calls still return VOCO_OK
 * but the session yields no events; after it, they return VOCO_ERR_BAD_STATE
 * as on a session that was not cancelled. */
int32_t voco_session_cancel(voco_session *session);

/* Pops the next event as a NUL-terminated JSON line. Returns VOCO_NO_EVENT when
 * none is queued. If cap is too small the event stays queued, *len is its
 * length without the NUL and the result is VOCO_ERR_BUFFER_TOO_SMALL. len may
 * be NULL. On VOCO_NO_EVENT *len is not written. */
int32_t voco_session_next_event(voco_session *session, char *buf, size_t cap,
                                size_t *len);

/* Copies the samples of the audio frame an event names by id. Sizing works as
 * for next_event. */
int32_t voco_session_read_audio(voco_session *session, uint64_t id, float *out,
                                size_t cap, size_t *len);

/* Last error message of the session, or of the calling thread when session is
 * NULL. Valid until the next failing call on it. A call that fails with
 * VOCO_ERR_PANIC sets the message of the session it was given, if not NULL,
 * and of the calling thread. */
const char *voco_last_error(const voco_session *session);

#ifdef __cplusplus
}
#endif

#endif
