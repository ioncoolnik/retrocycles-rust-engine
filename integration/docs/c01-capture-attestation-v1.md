# Retrocycles C01 Capture Attestation Protocol v1

Status: Phase 1 specification only. This document does not implement a launcher or alter recorder behavior.

## Trust boundary

The protocol is for local Windows development. It is intended to detect accidental metadata fabrication, stale sessions, PID reuse, recorder-generated identity claims, replayed messages, and artifact tampering. It trusts the Windows administrator, kernel, launcher binary, and host. It is not hardware-backed, remote, or universal attestation and does not protect against compromise of a trusted component. Existing recorder-generated provenance labeled `recorded_metadata_not_attestation` remains diagnostic only.

## Session creation and key ownership

For each run the native launcher creates a fresh empty capture directory without following reparse points. It generates a cryptographically random 16-byte session ID, 32-byte challenge, 32-byte HMAC key, and 32-byte launcher nonce. It hashes the selected absolute executable before launch, starts that exact image using `CreateProcessW`, explicitly allowlists inherited handles through `STARTUPINFOEX` and `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`, retains the process handle, and obtains PID, process creation `FILETIME` through `GetProcessTimes`, and image path from the held process. The launcher closes its child-side pipe handle after process creation; the game closes its parent-side copy.

The HMAC key remains in launcher memory and is transmitted once through an inherited anonymous pipe. It is never passed in environment variables or the command line and is never written to disk. Restart requires a new directory, session, challenge, nonce, and key. Frames are 32-bit length-prefixed, limited to 64 KiB, with exactly one START, READY, FINAL in that order. Duplicate, out-of-order, malformed, truncated, oversized, trailing, or unexpected EOF invalidates the session.

## Canonical UTF-8 JSON

Messages are UTF-8 without BOM, one JSON object, no whitespace or trailing newline, fixed field order below, printable ASCII string values, RFC 8259 escaping, lowercase hex, decimal integers without leading zeroes, and JSON booleans. No nulls, floating-point values, duplicate keys, unknown keys, or omitted required keys are allowed. Paths are normalized absolute forward-slash UTF-8 paths. The verifier parses, validates exact keys/types/order, re-encodes, and requires byte-for-byte equality.

The `mac` field is final, lowercase 64-character hex, and excluded from the authenticated body.

## Exact v1 schemas

Fields appear in the following order.

START: `version` integer 1; `type` string `START`; `session_id` 32 hex chars; `challenge` 64 hex chars; `executable_sha256` 64 hex chars; `pid` u32; `process_creation_filetime` u64 FILETIME ticks since 1601 UTC; `image_path` string; `launcher_nonce` 64 hex chars. The launcher authors START and its evidence. The child cannot authoritatively claim these launcher-measured fields.

READY: `version` integer 1; `type` string `READY`; `session_id`; `challenge`; `pid`; `process_creation_filetime`; `recorder_set`, a sorted unique array exactly containing `native_events`, `observations`, `outcomes`, `transitions`, and `transition_links`; `initialized` boolean true; `recorder_build_id` 64 hex chars. Accept only while the retained process handle is alive and PID, creation time, session, and challenge match START. The recorder sends READY only after every required recorder initializes.

FINAL: `version` integer 1; `type` string `FINAL`; `session_id`; `challenge`; `pid`; `process_creation_filetime`; `process_exit_filetime` u64; `process_exit_code` i32; `capture_start_filetime` u64; `capture_end_filetime` u64; `recorder_set`; `accounting`, sorted by recorder ID; `shutdown_complete` boolean; and `artifacts`, sorted by normalized relative path. Each accounting object has `recorder_id`, `accepted`, `enqueued`, `persisted`, `explicitly_rejected`, `queue_dropped`, `worker_dropped`, `write_errors`, `partial_records`, `remaining_queued`, and `remaining_in_progress`; all counts are u64. Each artifact object has `path`, `size_bytes` u64, and `sha256` 64 hex chars. Duplicate paths are forbidden.

The launcher independently hashes every artifact after process exit and compares path, size, and SHA-256 with FINAL. Require exactly:

```text
accepted = persisted + explicitly_rejected + queue_dropped + worker_dropped
            + write_errors + remaining_queued + remaining_in_progress
enqueued = persisted + worker_dropped + write_errors + remaining_queued
           + remaining_in_progress
```

A complete capture requires zero explicit rejects, drops, write errors, partial records, queued records, and in-progress records. Persisted counts must equal independently decoded record counts.

## Domain-separated HMAC-SHA256

Use a 32-byte launcher-held key and constant-time MAC comparison. Authenticated input is ASCII domain, one NUL byte, then canonical UTF-8 body without `mac`:

```text
RETROCYCLES-C01-START-v1\0 || canonical START body
RETROCYCLES-C01-READY-v1\0 || canonical READY body
RETROCYCLES-C01-FINAL-v1\0 || canonical FINAL body
```

The launcher writes `launcher-evidence-v1.json` containing canonical messages and MACs, executable pre/post hashes, held-handle process identity/lifecycle, IPC transitions, and independently measured artifact inventory. Never include the key. The evidence file is not self-authenticating; its trust derives from the trusted launcher and host and must be described that way by the verifier.

## Lifecycle and failure behavior

```text
CREATED -> IMAGE_MEASURED -> PROCESS_CREATED -> START_SENT
 -> READY_AUTHENTICATED -> CAPTURING -> FLUSH_REQUESTED
 -> PROCESS_EXITED -> FINAL_AUTHENTICATED -> ARTIFACTS_REHASHED -> VERIFIED
```

Any invalid transition ends only in `INCOMPLETE` or `REJECTED`. A wrong executable aborts. Stale sessions and replayed challenges reject. PID reuse is checked using the retained process handle and creation time, not PID alone. Restart needs a fresh session. Premature termination, missing handshake or receipt, recorder crash, partial write, drops, write errors, accounting mismatch, artifact tampering, and session mismatch invalidate the capture; preserve all failure evidence and partial artifacts.

The launcher requests orderly shutdown and waits on the retained process handle. Accept FINAL only after process exit and successful flush/readback.

## Session binding and independent verifier

After READY, every recorder receives the same authenticated 16-byte session ID. Chunk headers and per-stream provenance include session and schema version. Stream manifests bind sorted chunk paths, sizes, counts, and SHA-256 hashes. FINAL inventories all chunks, manifests, and receipts. Existing formats do not uniformly bind every individual record; do not claim per-record cryptographic session binding until the record formats change.

The offline verifier checks canonical bytes and exact schemas, all HMACs, unique session/challenge/nonce and fresh output directory, executable pre/post hashes and expected candidate hash, process identity/times/lifecycle, required recorder initialization, clean FINAL/flush, exact accounting, zero unexplained losses, artifact path containment/size/hash, stream sessions, manifests, chunks, and decoded record counts. It reports the first and all failures and classifies `VERIFIED`, `INCOMPLETE`, or `REJECTED`. It never repairs or discards evidence. It states the local trust boundary in its output.

## Frozen deterministic test vectors

RFC 4231 HMAC-SHA256 test case 1: key `0b` repeated 20 bytes, message ASCII `Hi There`, expected digest:

```text
b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7
```

START canonical body, exactly 426 UTF-8 bytes:

```json
{"version":1,"type":"START","session_id":"000102030405060708090a0b0c0d0e0f","challenge":"0000000000000000000000000000000000000000000000000000000000000001","executable_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","pid":42,"process_creation_filetime":133485408000000000,"image_path":"C:/candidate/Retrocycles.exe","launcher_nonce":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}
```

Key hex: `000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f`  
Body SHA-256: `7f27b617cd95902024bf7e5dcf60cae7d472f3f0633addd4e138d53fb3366680`  
Domain: ASCII `RETROCYCLES-C01-START-v1` followed by byte `00`  
Expected HMAC-SHA256: `5e753ddebfa1942b96ee77ed9872ad0d2c1dc35096fca816ddaf1711db255afc`

Tests use these frozen literals, never compute expected values with code under test. Freeze independently generated READY and FINAL vectors before implementing those message types.

## Current conflicts and phase boundary

Current `route_provenance.rs` creates identity inside the recorder, measures `current_exe`, records unknown process start, and labels itself `recorded_metadata_not_attestation`. Current launch scripts use `Start-Process` without a retained native process handle or inherited IPC. Recorders can independently create `CaptureStart` values, and record formats do not uniformly bind records to one session. Existing captures cannot satisfy this protocol. Phase 1 is specification only: no launcher, recorder behavior, capture, or package changes.
