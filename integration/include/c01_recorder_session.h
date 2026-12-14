#ifndef RETROCYCLES_C01_RECORDER_SESSION_H
#define RETROCYCLES_C01_RECORDER_SESSION_H

/*
 * Phase 2B — child-side recorder session ABI.
 *
 * The game process is the protocol child of the C01 capture launcher. It links
 * the Rust bridge as a static library and drives one recorder session through
 * these entry points. The wire bytes are identical to the ones the
 * deterministic test child exchanges, so the launcher and the verifier accept
 * either child without configuration.
 *
 * Callback contract (both sides):
 *   rc 0  — success; for recv, *out_len receives the frame length
 *   rc 1  — recv only: nothing to read yet (would block); poll maps it to
 *           POLL_RUNNING
 *   other — failure; the session reports an I/O error and the caller must
 *           stop the capture
 *
 * Return codes:
 *   C01_RECORDER_OK              the call did what it says
 *   C01_RECORDER_PROTOCOL_ERROR  the protocol rejected the call (bad tag,
 *                                wrong state, accounting that loses records)
 *   C01_RECORDER_IO_ERROR        a callback failed or a pointer was invalid
 *   C01_RECORDER_NOT_RUNNING     the session is already closed
 */

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

enum {
    C01_RECORDER_OK = 0,
    C01_RECORDER_PROTOCOL_ERROR = 1,
    C01_RECORDER_IO_ERROR = 2,
    C01_RECORDER_NOT_RUNNING = 3
};

enum {
    C01_RECORDER_POLL_RUNNING = 0,
    C01_RECORDER_POLL_SHUTDOWN = 1
};

/* Both callbacks return 0 on success; recv may return 1 for would-block. */
typedef int (*c01_recv_cb)(void *user, uint8_t *out, uint32_t cap, uint32_t *out_len);
typedef int (*c01_send_cb)(void *user, const uint8_t *bytes, uint32_t len);

typedef struct c01_recorder_identity {
    uint32_t pid;                       /* current process id */
    uint64_t process_creation_filetime; /* Windows FILETIME of process creation */
    const uint8_t *recorder_build_id;   /* 32 bytes: hash of this recorder build */
    const char *const *recorder_set;    /* sorted, known recorder identifiers */
    uint32_t recorder_set_len;
} c01_recorder_identity;

typedef struct c01_accounting {
    const char *recorder_id;
    uint64_t accepted;
    uint64_t enqueued;
    uint64_t persisted;
    uint64_t explicitly_rejected;
    uint64_t queue_dropped;
    uint64_t worker_dropped;
    uint64_t write_errors;
    uint64_t partial_records;
    uint64_t remaining_queued;
    uint64_t remaining_in_progress;
} c01_accounting;

typedef struct c01_artifact {
    const char *path;      /* relative to the granted capture root */
    uint64_t size_bytes;   /* measured, not estimated */
    const uint8_t *sha256; /* 32 bytes, measured over the persisted file */
} c01_artifact;

/* Opaque session handle from c01_recorder_session_begin. */
typedef struct c01_recorder_session_handle c01_recorder_session_handle;

/*
 * Runs the inbound half of the handshake: blocks on recv for the session grant
 * and START, verifies the START tag under the granted key, and sends READY.
 * Returns NULL on any protocol or callback failure; the reason is protocol
 *-visible to the launcher (the child fails the handshake rather than guessing).
 */
c01_recorder_session_handle *c01_recorder_session_begin(
    const c01_recorder_identity *identity,
    c01_recv_cb recv,
    c01_send_cb send,
    void *user,
    uint64_t *capture_start_filetime_out);

/*
 * Non-blocking poll. Writes C01_RECORDER_POLL_RUNNING or
 * C01_RECORDER_POLL_SHUTDOWN into *state.
 */
int c01_recorder_session_poll(c01_recorder_session_handle *handle, int32_t *state);

/* Blocking wait for the launcher's shutdown request. */
int c01_recorder_session_wait_for_shutdown(c01_recorder_session_handle *handle);

/*
 * Sends the authenticated CHILD_FINAL. The rows and artifacts must be the
 * recorder's measured facts; the verifier recomputes every hash and count, so
 * a wrong row fails verification after the capture instead of passing here.
 */
int c01_recorder_session_finish(
    c01_recorder_session_handle *handle,
    uint64_t capture_start_filetime,
    uint64_t capture_end_filetime,
    const c01_accounting *accounting,
    uint32_t accounting_len,
    const c01_artifact *artifacts,
    uint32_t artifacts_len);

void c01_recorder_session_free(c01_recorder_session_handle *handle);

#ifdef __cplusplus
}
#endif

#endif /* RETROCYCLES_C01_RECORDER_SESSION_H */
