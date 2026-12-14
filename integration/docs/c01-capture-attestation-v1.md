# Retrocycles C01 Capture Attestation Protocol v1

Status: Phase 1 implemented, record decoding included. The portable protocol core and the offline verifier exist in
`integration/bridge/src/capture_attestation/` (with built-in record decoders in `decoders.rs`), the frozen START, READY and CHILD_FINAL vectors are
pinned, and `c01-capture-verify` is built behind the `c01-capture-verify` feature. There is still no
native launcher, no recorder handshake, and no Windows DPAPI provider;
those belong to the recorder/launcher stage and are listed under Phase boundary.

## Trust boundary

The protocol is for local Windows development. It is intended to detect accidental metadata fabrication, stale sessions, PID reuse, recorder-generated identity claims, replayed messages, and artifact tampering. It trusts the Windows administrator, kernel, launcher binary, and host. It is not hardware-backed, remote, or universal attestation and does not protect against compromise of a trusted component. Existing recorder-generated provenance labeled `recorded_metadata_not_attestation` remains diagnostic only.

## Session creation and key ownership

For each run the native launcher creates a fresh empty capture directory without following reparse points. It generates a cryptographically random 16-byte session ID, 32-byte challenge, 32-byte HMAC key, and 32-byte launcher nonce. It hashes the selected absolute executable before launch, starts that exact image using `CreateProcessW`, explicitly allowlists inherited handles through `STARTUPINFOEX` and `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`, retains the process handle, and obtains PID, process creation `FILETIME` through `GetProcessTimes`, and image path from the held process. The launcher closes its child-side pipe handle after process creation; the game closes its parent-side copy.

The raw HMAC key stays in launcher memory and is transmitted once through an inherited anonymous pipe. It is never passed in environment variables or the command line, and the raw key is never written to disk. What the launcher writes is a key envelope: the key protected with DPAPI in current-user scope. Restart requires a new directory, session, challenge, nonce, key, and envelope. Frames are 32-bit little-endian length-prefixed, limited to 64 KiB, with exactly one START, READY and CHILD_FINAL in that order. Duplicate, out-of-order, malformed, truncated, oversized, trailing, or unexpected EOF invalidates the session.

## Canonical UTF-8 JSON

Messages are UTF-8 without BOM, one JSON object, no whitespace or trailing newline, fixed field order below, printable ASCII string values, RFC 8259 escaping, lowercase hex, decimal integers without leading zeroes, and JSON booleans. No nulls, floating-point values, duplicate keys, unknown keys, or omitted required keys are allowed. Paths are normalized absolute forward-slash UTF-8 paths. The verifier parses, validates exact keys/types/order, re-encodes, and requires byte-for-byte equality.

The `mac` field is final, lowercase 64-character hex, and excluded from the authenticated body.

## Exact v1 schemas

Fields appear in the following order.

START: `version` integer 1; `type` string `START`; `session_id` 32 hex chars; `challenge` 64 hex chars; `executable_sha256` 64 hex chars; `pid` u32; `process_creation_filetime` u64 FILETIME ticks since 1601 UTC; `image_path` string; `launcher_nonce` 64 hex chars. The launcher authors START and its evidence. The child cannot authoritatively claim these launcher-measured fields.

READY: `version` integer 1; `type` string `READY`; `session_id`; `challenge`; `pid`; `process_creation_filetime`; `recorder_set`, a sorted unique array exactly containing `native_events`, `observations`, `outcomes`, `transition_links`, and `transitions` in that order; `initialized` boolean true; `recorder_build_id` 64 hex chars. Accept only while the retained process handle is alive and PID, creation time, session, and challenge match START. The recorder sends READY only after every required recorder initializes.

CHILD_FINAL: `version` integer 1; `type` string `CHILD_FINAL`; `session_id`; `challenge`; `pid`; `process_creation_filetime`; `capture_start_filetime` u64; `capture_end_filetime` u64, where start is not after end; `recorder_set`; `accounting`, sorted by recorder ID and covering exactly `recorder_set`; `shutdown_complete` boolean; and `artifacts`, sorted by normalized relative path, each path under a directory named for a recorder in `recorder_set`. Each accounting object has `recorder_id`, `accepted`, `enqueued`, `persisted`, `explicitly_rejected`, `queue_dropped`, `worker_dropped`, `write_errors`, `partial_records`, `remaining_queued`, and `remaining_in_progress`; all counts are u64. Each artifact object has `path`, `size_bytes` u64, and `sha256` 64 hex chars. Duplicate paths are forbidden.

CHILD_FINAL is authored by the child while it is still alive, so it carries no exit facts. Process exit time and exit code are launcher-owned receipt fields; a child that reports its own exit code is reporting a value it cannot observe.

Launcher receipt, carried in `launcher-evidence-v1.json`: `version`; `type` string `LAUNCHER_EVIDENCE`; `trust_boundary` string `local_windows_development`; `session_id`; `challenge`; `launcher_nonce`; `pid`; `process_creation_filetime`; `image_path`; `executable_sha256_pre`; `executable_sha256_post`; `process_exit_filetime` u64; `process_exit_code` i32; `lifecycle`, a non-empty in-order subsequence of the lifecycle below that must include `IMAGE_MEASURED`, `START_SENT`, `READY_AUTHENTICATED`, `PROCESS_EXITED`, `FINAL_AUTHENTICATED`, and `ARTIFACTS_REHASHED`; `artifacts`, the launcher's independently measured inventory, sorted by path; and `key_envelope`, an object `{scheme, blob_hex}` where `scheme` is `dpapi-current-user` for a real capture.

The launcher independently hashes every artifact after process exit and compares path, size, and SHA-256 with CHILD_FINAL. Require exactly:

```text
accepted = persisted + explicitly_rejected + queue_dropped + worker_dropped
            + write_errors + partial_records + remaining_queued + remaining_in_progress
enqueued = persisted + worker_dropped + write_errors + remaining_queued
```

A complete capture requires zero explicit rejects, drops, write errors, partial records, queued records, and in-progress records. Persisted counts must equal independently decoded record counts.

## Domain-separated HMAC-SHA256

Use a 32-byte launcher-held key and constant-time MAC comparison. Authenticated input is ASCII domain, one NUL byte, then canonical UTF-8 body without `mac`:

```text
RETROCYCLES-C01-START-v1\0 || canonical START body
RETROCYCLES-C01-READY-v1\0 || canonical READY body
RETROCYCLES-C01-CHILD_FINAL-v1\0 || canonical CHILD_FINAL body
```

The launcher writes `launcher-evidence-v1.json` containing its receipt (exit facts from the held handle), executable pre/post hashes, lifecycle narration, the independently measured artifact inventory, and the key envelope. The raw key is never persisted: only the DPAPI-protected envelope is written, and only the launcher writes it, never the child. The evidence file is not self-authenticating; its trust derives from the trusted launcher and host and must be described that way by the verifier.

The portable verifier never links a Windows API. It defines the envelope format and takes an injected unprotect function; the real `CryptUnprotectData` provider belongs to the Windows stage. A portable build therefore reports `E_KEY_UNPROTECT_UNAVAILABLE` for a `dpapi-current-user` envelope instead of pretending to hold a trust anchor. The scheme `test-only-plaintext` exists for the frozen vectors and CI, carries the raw key, and is refused by `c01-capture-verify` unless `--allow-test-key-source` is passed; reports name the key source they used.

## Lifecycle and failure behavior

```text
CREATED -> IMAGE_MEASURED -> PROCESS_CREATED -> START_SENT
 -> READY_AUTHENTICATED -> CAPTURING -> FLUSH_REQUESTED
 -> PROCESS_EXITED -> FINAL_AUTHENTICATED -> ARTIFACTS_REHASHED -> VERIFIED
```

Any invalid transition ends only in `INCOMPLETE` or `REJECTED`. A wrong executable aborts. Stale sessions and replayed challenges reject. PID reuse is checked using the retained process handle and creation time, not PID alone. Restart needs a fresh session. Premature termination, missing handshake or receipt, recorder crash, partial write, drops, write errors, accounting mismatch, artifact tampering, and session mismatch invalidate the capture; preserve all failure evidence and partial artifacts.

The launcher requests orderly shutdown and waits on the retained process handle. Accept CHILD_FINAL only while the process is alive, then read exit time and exit code from the held handle into the receipt. A receipt whose exit time precedes the capture window end is rejected.

## Session binding and independent verifier

After READY, every recorder receives the same authenticated 16-byte session ID. Chunk headers and per-stream provenance include session and schema version. Stream manifests bind sorted chunk paths, sizes, counts, and SHA-256 hashes. CHILD_FINAL inventories all chunks, manifests, and receipts. Existing formats do not uniformly bind every individual record; do not claim per-record cryptographic session binding until the record formats change.

The offline verifier checks canonical bytes and exact schemas, framing and message order, all HMACs, the identity chain across START, READY, CHILD_FINAL and the receipt, recorder initialization, a completed shutdown, the exact accounting equations and zero unexplained losses, timestamp ordering, executable pre/post hashes and an optional expected candidate hash, inventory agreement between CHILD_FINAL and the launcher, artifact path containment, size and SHA-256, and decoded record counts. It reports the first and all failures with stable reason codes, and it never repairs or discards evidence.

It classifies `VERIFIED`, `INCOMPLETE`, or `REJECTED`. `REJECTED` means a check failed. `INCOMPLETE` means nothing failed but something could not be checked here: no key unprotector for the envelope scheme, or missing evidence. `INCOMPLETE` is not an acceptance. Record decoding is built in: every inventoried artifact is decoded with the strict reader for its recorder's format, so record counts are always checked and a capture whose artifacts verify is `VERIFIED`, not `INCOMPLETE`. A caller that registers no decoders still gets `E_PERSISTED_COUNT_UNVERIFIED` per artifact.

### Session binding of record data

The offline verifier binds decoded records to the authenticated `CHILD_FINAL` session as follows.

* `native_events`: the stream header's session id must equal the authenticated session (`E_SESSION_MISMATCH` on divergence).
* `outcomes`, `transitions`, `transition_links`: every record carries `session_id`; any record diverging from the authenticated session is rejected (`E_SESSION_MISMATCH`).
* `observations`: the `ARNROU01` stream carries no session id anywhere in the format. Binding is artifact-level only: the exact artifact path, size and SHA-256 recorded in the authenticated, MAC-protected CHILD_FINAL inventory. Unsigned sidecar files (provenance notes, manifests written outside CHILD_FINAL) are never trusted as binding evidence and are not inventoried.

Documented limitation: observation records are NOT bound to the session at record level. If a subtree swap replaced two observation artifacts of identical size, the CHILD_FINAL hashes would catch it only if both hashes were updated together with the message re-signed by the key holder; an attacker with the key (the launcher) can rebind observations freely. Record-level binding for observations requires a format change and is deferred to the recorder/launcher stage.

The inventory lists record-bearing stream files only. Recorder sidecars that no decoder consumes are unaudited in Phase 1. A stream declared with `persisted > 0` but no artifact on disk is rejected (`E_ARTIFACT_MISSING` before count comparison); a recorder that legitimately persisted 0 records may have no artifact.

Reason codes: `E_SCHEMA`, `E_FRAME`, `E_MESSAGE_ORDER`, `E_MAC`, `E_SESSION_MISMATCH`, `E_CHALLENGE_MISMATCH`, `E_PID_MISMATCH`, `E_PROCESS_CREATION_MISMATCH`, `E_RECORDER_SET`, `E_RECORDER_NOT_INITIALIZED`, `E_ACCOUNTING_EQUATION`, `E_ACCOUNTING_LOSSES`, `E_EVIDENCE_MISMATCH`, `E_ARTIFACT_PATH_ESCAPE`, `E_ARTIFACT_MISSING`, `E_ARTIFACT_SIZE`, `E_ARTIFACT_HASH_MISMATCH`, `E_EVIDENCE_MISSING`, `E_EVIDENCE_SCHEMA`, `E_RECEIPT_MISMATCH`, `E_TIMESTAMP_ORDER`, `E_EXECUTABLE_MISMATCH`, `E_KEY_UNPROTECT_UNAVAILABLE`, `E_KEY_UNPROTECT`, `E_PERSISTED_COUNT_UNVERIFIED`, `E_PERSISTED_COUNT_MISMATCH`, `E_SHUTDOWN_INCOMPLETE`, `E_IO`, `E_LIFECYCLE_NARRATION`.

## Frozen deterministic test vectors

RFC 4231 HMAC-SHA256 test case 1: key `0b` repeated 20 bytes, message ASCII `Hi There`, expected digest:

```text
b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7
```

Key hex for the protocol vectors: `000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f`
Generated independently with Python `hmac`/`hashlib`; tests use these literals and never compute an expected value with the code under test.

START canonical body, exactly 426 UTF-8 bytes:

```json
{"version":1,"type":"START","session_id":"000102030405060708090a0b0c0d0e0f","challenge":"0000000000000000000000000000000000000000000000000000000000000001","executable_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","pid":42,"process_creation_filetime":133485408000000000,"image_path":"C:/candidate/Retrocycles.exe","launcher_nonce":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}
```

Body SHA-256: `7f27b617cd95902024bf7e5dcf60cae7d472f3f0633addd4e138d53fb3366680`
Domain: ASCII `RETROCYCLES-C01-START-v1` followed by byte `00`
Expected HMAC-SHA256: `5e753ddebfa1942b96ee77ed9872ad0d2c1dc35096fca816ddaf1711db255afc`

READY canonical body, exactly 409 UTF-8 bytes:

```json
{"version":1,"type":"READY","session_id":"000102030405060708090a0b0c0d0e0f","challenge":"0000000000000000000000000000000000000000000000000000000000000001","pid":42,"process_creation_filetime":133485408000000000,"recorder_set":["native_events","observations","outcomes","transition_links","transitions"],"initialized":true,"recorder_build_id":"cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"}
```

Body SHA-256: `3062151ab335e4262e2db3a37abcd9b48ede73f32e5e7b0256775529d303d81a`
Domain: ASCII `RETROCYCLES-C01-READY-v1` followed by byte `00`
Expected HMAC-SHA256: `cd4d41ec4c9fe862500b6ccd963fdc69f343b3deaf30de12627efeb84e74ff5b`

CHILD_FINAL canonical body, exactly 1823 UTF-8 bytes, with two artifacts whose contents are the ASCII lines `vector-artifact-native-events` and `vector-artifact-observations` each followed by one `\n` (30 and 29 bytes):

```json
{"version":1,"type":"CHILD_FINAL","session_id":"000102030405060708090a0b0c0d0e0f","challenge":"0000000000000000000000000000000000000000000000000000000000000001","pid":42,"process_creation_filetime":133485408000000000,"capture_start_filetime":133485408100000000,"capture_end_filetime":133485413100000000,"recorder_set":["native_events","observations","outcomes","transition_links","transitions"],"accounting":[{"recorder_id":"native_events","accepted":10,"enqueued":10,"persisted":10,"explicitly_rejected":0,"queue_dropped":0,"worker_dropped":0,"write_errors":0,"partial_records":0,"remaining_queued":0,"remaining_in_progress":0},{"recorder_id":"observations","accepted":240,"enqueued":240,"persisted":240,"explicitly_rejected":0,"queue_dropped":0,"worker_dropped":0,"write_errors":0,"partial_records":0,"remaining_queued":0,"remaining_in_progress":0},{"recorder_id":"outcomes","accepted":0,"enqueued":0,"persisted":0,"explicitly_rejected":0,"queue_dropped":0,"worker_dropped":0,"write_errors":0,"partial_records":0,"remaining_queued":0,"remaining_in_progress":0},{"recorder_id":"transition_links","accepted":0,"enqueued":0,"persisted":0,"explicitly_rejected":0,"queue_dropped":0,"worker_dropped":0,"write_errors":0,"partial_records":0,"remaining_queued":0,"remaining_in_progress":0},{"recorder_id":"transitions","accepted":0,"enqueued":0,"persisted":0,"explicitly_rejected":0,"queue_dropped":0,"worker_dropped":0,"write_errors":0,"partial_records":0,"remaining_queued":0,"remaining_in_progress":0}],"shutdown_complete":true,"artifacts":[{"path":"native_events/vector-events-0001.arc","size_bytes":30,"sha256":"c25eff00e8bb249634b7aed00a39a7e604b161c21b45b5242ba8dd5381344598"},{"path":"observations/vector-observations-0001.ard","size_bytes":29,"sha256":"c97e5170d710f0ea48ea5a66c81beda48b583bfb8a01afac35e1af57f72cd6eb"}]}
```

Body SHA-256: `751384896fc925eb35b90073db26ccc643e44977ebe3cabedb9d4fd0739530e2`
Domain: ASCII `RETROCYCLES-C01-CHILD_FINAL-v1` followed by byte `00`
Expected HMAC-SHA256: `956a55f866c8d9fa000b55c013e9ff00e904ad929473e0a2bfa6fcce8eb4d8d5`

The CHILD_FINAL vector is consistent with its own inventory: the two artifact digests are the SHA-256 of the listed contents, and the two accounted recorders with records have exactly one artifact each. Tests assert these literals byte for byte and then run the verifier end to end on a capture built from them.

## Verification command

```text
c01-capture-verify --capture <DIR> [--expect-executable-sha256 <HEX>] [--expect-session-id <HEX>]
                   [--allow-test-key-source] [--json]
```

Exit codes: 0 `VERIFIED`, 3 `INCOMPLETE`, 1 `REJECTED`, 2 usage error. Results go to stdout, diagnostics to stderr, and the verifier never writes into the capture directory.

## Current conflicts and phase boundary

Current `route_provenance.rs` creates identity inside the recorder, measures `current_exe`, records unknown process start, and labels itself `recorded_metadata_not_attestation`. Current launch scripts use `Start-Process` without a retained native process handle or inherited IPC. Recorders can independently create `CaptureStart` values, and record formats do not uniformly bind records to one session. Existing captures cannot satisfy this protocol.

Phase 1 (this document's implementation) covers the portable protocol core, the offline verifier with its built-in record decoders, the feature-gated CLI, the integration tests, and these vectors. Still out of scope, and therefore still unproven: the native Windows launcher and its receipt authoring, the recorder handshake, the `CryptProtectData`/`CryptUnprotectData` provider, and record-level session binding for observations (a format change). Until the launcher and provider land, no real capture can reach `VERIFIED`, and this document must not be read as evidence that a Windows run has been validated.
