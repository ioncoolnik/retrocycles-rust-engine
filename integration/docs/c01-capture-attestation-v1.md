# Retrocycles C01 Capture Attestation Protocol v1

Status: Phase 1 and Phase 2A implemented. The portable protocol core, the offline verifier with built-in record decoders, and the launcher's portable receipt assembly exist in
`integration/bridge/src/capture_attestation/`; the frozen START, READY and CHILD_FINAL vectors are pinned; `c01-capture-verify` is built behind the `c01-capture-verify` feature and the
Windows launcher and deterministic test child behind `c01-capture-launcher`. Phase 2A adds `launcher-evidence-v2.json` with an authenticated receipt, the inherited-pipe handshake, job-object
containment, the DPAPI current-user provider and the Windows launcher itself. The Windows code type-checks for the `i686-pc-windows-gnu` target with the `c01-capture-launcher` feature, but it has
never been linked or executed on a Windows host; Windows runtime acceptance is listed under Phase boundary and has NOT been performed. The native recorder handshake is Phase 2B and is
not implemented.

## Trust boundary

The protocol is for local Windows development. It is intended to detect accidental metadata fabrication, stale sessions, PID reuse, recorder-generated identity claims, replayed messages, and artifact tampering. It trusts the Windows administrator, kernel, launcher binary, and host. It is not hardware-backed, remote, or universal attestation and does not protect against compromise of a trusted component. Existing recorder-generated provenance labeled `recorded_metadata_not_attestation` remains diagnostic only.

## Session creation and key ownership

For each run the native launcher creates a fresh empty capture directory without following reparse points. It generates a cryptographically random 16-byte session ID, 32-byte challenge, 32-byte launcher nonce, 32-byte session HMAC key and a separate 32-byte receipt key. It hashes the selected absolute executable before launch, creates that exact image with `CreateProcessW` using `CREATE_SUSPENDED`, `EXTENDED_STARTUPINFO_PRESENT` and an inheritance list naming exactly the two pipe ends, assigns the still-suspended process to a job object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, and only then calls `ResumeThread`. If job assignment fails the child is terminated while suspended, so it never runs a single instruction outside containment; breakaway is not enabled. The launcher retains the process handle and derives PID, creation `FILETIME` through `GetProcessTimes`, exit code and exit `FILETIME` from it, never from the child.

Two control frames travel over the inherited pipe and are never written to the message log: the session grant (session ID, capture root, raw session key) before START, and the shutdown request after READY. The raw session key therefore never appears in environment variables, argv or on disk; only its handle numbers travel in argv. The launcher closes its copies of the child ends after process creation, and a bounded read timeout on each expected message turns a hung child into INCOMPLETE rather than a hang. Frames are 32-bit little-endian length-prefixed, limited to 64 KiB, with exactly one START, READY and CHILD_FINAL in that order. Duplicate, out-of-order, malformed, truncated, oversized, trailing, or unexpected EOF invalidates the session.

Phase 2A ships a deterministic test child (`c01-capture-test-child`) that follows this handshake, writes one real native event through the same recorder the game uses, declares zero records for the other recorders, and exits with a fixed code. It exists to exercise the launcher, the pipes, the job object, the exit facts and the receipt on a Windows host before the recorder handshake exists; it is not the recorder.

## Canonical UTF-8 JSON

Messages are UTF-8 without BOM, one JSON object, no whitespace or trailing newline, fixed field order below, printable ASCII string values, RFC 8259 escaping, lowercase hex, decimal integers without leading zeroes, and JSON booleans. No nulls, floating-point values, duplicate keys, unknown keys, or omitted required keys are allowed. Paths are normalized absolute forward-slash UTF-8 paths. The verifier parses, validates exact keys/types/order, re-encodes, and requires byte-for-byte equality.

The `mac` field is final, lowercase 64-character hex, and excluded from the authenticated body.

## Exact v1 schemas

Fields appear in the following order.

START: `version` integer 1; `type` string `START`; `session_id` 32 hex chars; `challenge` 64 hex chars; `executable_sha256` 64 hex chars; `pid` u32; `process_creation_filetime` u64 FILETIME ticks since 1601 UTC; `image_path` string; `launcher_nonce` 64 hex chars. The launcher authors START and its evidence. The child cannot authoritatively claim these launcher-measured fields.

READY: `version` integer 1; `type` string `READY`; `session_id`; `challenge`; `pid`; `process_creation_filetime`; `recorder_set`, a sorted unique array exactly containing `native_events`, `observations`, `outcomes`, `transition_links`, and `transitions` in that order; `initialized` boolean true; `recorder_build_id` 64 hex chars. Accept only while the retained process handle is alive and PID, creation time, session, and challenge match START. The recorder sends READY only after every required recorder initializes.

CHILD_FINAL: `version` integer 1; `type` string `CHILD_FINAL`; `session_id`; `challenge`; `pid`; `process_creation_filetime`; `capture_start_filetime` u64; `capture_end_filetime` u64, where start is not after end; `recorder_set`; `accounting`, sorted by recorder ID and covering exactly `recorder_set`; `shutdown_complete` boolean; and `artifacts`, sorted by normalized relative path, each path under a directory named for a recorder in `recorder_set`. Each accounting object has `recorder_id`, `accepted`, `enqueued`, `persisted`, `explicitly_rejected`, `queue_dropped`, `worker_dropped`, `write_errors`, `partial_records`, `remaining_queued`, and `remaining_in_progress`; all counts are u64. Each artifact object has `path`, `size_bytes` u64, and `sha256` 64 hex chars. Duplicate paths are forbidden.

CHILD_FINAL is authored by the child while it is still alive, so it carries no exit facts. Process exit time and exit code are launcher-owned receipt fields; a child that reports its own exit code is reporting a value it cannot observe.

Launcher receipt, carried in `launcher-evidence-v1.json`: `version`; `type` string `LAUNCHER_EVIDENCE`; `trust_boundary` string `local_windows_development`; `session_id`; `challenge`; `launcher_nonce`; `pid`; `process_creation_filetime`; `image_path`; `executable_sha256_pre`; `executable_sha256_post`; `process_exit_filetime` u64; `process_exit_code` i32; `lifecycle`, a non-empty in-order subsequence of the lifecycle below that must include `IMAGE_MEASURED`, `START_SENT`, `READY_AUTHENTICATED`, `PROCESS_EXITED`, `FINAL_AUTHENTICATED`, and `ARTIFACTS_REHASHED`; `artifacts`, the launcher's independently measured inventory, sorted by path; and `key_envelope`, an object `{scheme, blob_hex}` where `scheme` is `dpapi-current-user-session-v1` for a real capture written by this launcher.

### Authenticated launcher evidence (schema v2)

The launcher writes `launcher-evidence-v2.json`: the v1 fields in the same order with three differences. `version` is integer 2, a second envelope `receipt_key_envelope` `{scheme, blob_hex}` follows `key_envelope`, and a final `receipt_mac` field carries 64 lowercase hex characters. Canonical order places `receipt_mac` between `receipt_key_envelope` and `session_id`.

`receipt_mac` is HMAC-SHA256 under domain `RETROCYCLES-C01-LAUNCHER-RECEIPT-v1` over the canonical v2 body with only `receipt_mac` omitted. The receipt-key envelope is inside that authenticated body, so changing a fact, the envelope, or its protection breaks the tag. The receipt key is generated by the launcher, never transmitted to the child, protected with `CryptProtectData` in current-user scope under entropy bound to the authenticated session and to the receipt purpose, and separate from the session key; the verifier rejects a receipt whose key equals the session key (`E_EVIDENCE_MISMATCH`).

Schema v1 documents still decode and verify exactly as before, as evidence without a receipt. A v2 document is never verified as v1: `launcher-evidence-v2.json` is read in preference to the v1 file, and a schema or receipt failure in it is reported rather than retried against the older file. A v2 body missing `receipt_mac` or `receipt_key_envelope` is a schema error, an unknown `version` is rejected, and an unsigned v2 receipt is never encoded.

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
RETROCYCLES-C01-LAUNCHER-RECEIPT-v1\0 || canonical v2 evidence body without receipt_mac
```

The launcher writes `launcher-evidence-v2.json` with its authenticated receipt (exit facts from the held handle, executable pre/post hashes, lifecycle narration, the independently measured artifact inventory, both key envelopes and the receipt MAC); the v1 file name remains readable. The raw session key is never persisted: only the DPAPI-protected envelope is written, and only the launcher writes it, never the child. The same holds for the receipt key, which the child never receives at all.

The portable verifier never links a Windows API: it defines the envelope format and takes an injected unprotect function together with the binding the envelope must open under. On Windows the default provider is `launcher::windows::DpapiUnprotector`, wrapping `CryptUnprotectData` with `CRYPTPROTECT_UI_FORBIDDEN` and optional entropy `RETROCYCLES-C01-LAUNCHER-KEY-v1 0x00 session_id 0x00 purpose`, and the launcher protects both keys with `CryptProtectData` under that same entropy. The session key and the receipt key therefore do not open for each other, and neither opens under a different session: the verifier passes the session ID it authenticated and the purpose the envelope is used for, so a wrong session or purpose fails inside `CryptUnprotectData` and no key is returned. A portable build links no DPAPI provider and reports `E_KEY_UNPROTECT_UNAVAILABLE` for a `dpapi-current-user-session-v1` envelope instead of pretending to hold a trust anchor. The scheme `test-only-plaintext` exists for the frozen vectors and CI, carries the raw key, and is admitted only by the provider `select_unprotector` returns with `--allow-test-key-source`; on Windows that provider still opens bound DPAPI envelopes, so the flag adds a key source instead of replacing the real one.

The unbound `dpapi-current-user` scheme is the form written before session binding existed. It still decodes, but the default provider denies it, because a same-user process can mint one under a key of its own choosing; `--allow-legacy-key-envelope` selects the legacy provider deliberately, and it opens nothing but that scheme. Compatibility is carried by the scheme string: a binding change that alters the entropy layout takes a new suffix rather than reinterpreting `dpapi-current-user-session-v1`, so an envelope written by an older launcher keeps its meaning and is never re-read under newer entropy.

DPAPI current-user protects the keys at rest; it is not process isolation. Any process running as the same user can call `CryptUnprotectData` on these bytes. The receipt is authoritative only because the receipt key is generated by the launcher, kept in launcher memory, never given to the child, and used under a domain the child's key cannot produce, inside the same trusted-launcher-and-host boundary as the rest of the evidence.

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
                   [--allow-test-key-source] [--allow-legacy-key-envelope] [--json]
```

Exit codes: 0 `VERIFIED`, 3 `INCOMPLETE`, 1 `REJECTED`, 2 usage error. Results go to stdout, diagnostics to stderr, and the verifier never writes into the capture directory.

The report states which evidence schema it verified: `evidence_schema` is `2` for a document with a receipt, `1` for a legacy document, and `receipt` is `verified` only when the schema v2 receipt tag checked out under its own receipt key. A v1 document reports `receipt: absent`, so a consumer that needs the launcher-anchored binding must require schema `2` and `receipt: verified`; accepting a v1 result instead is a downgrade. Because a v1 document's session key is wrapped by whoever holds the capture directory, a v1 capture can be forged locally by that user, and the absent receipt is the only visible sign of it.

## Current conflicts and phase boundary

Current `route_provenance.rs` creates identity inside the recorder, measures `current_exe`, records unknown process start, and labels itself `recorded_metadata_not_attestation`. Current launch scripts use `Start-Process` without a retained native process handle or inherited IPC. Recorders can independently create `CaptureStart` values, and record formats do not uniformly bind records to one session. Existing captures cannot satisfy this protocol.

Phase 1 covers the portable protocol core, the offline verifier with its built-in record decoders, the feature-gated CLI, the integration tests, and these vectors. Phase 2A covers the Windows launcher, the restricted inherited pipe, job-object containment, the DPAPI current-user provider, schema v2 with the receipt MAC, the deterministic test child, and the portable tests that build a v2 capture and hand it to the Phase 1 verifier unchanged.

Still out of scope, and therefore still unproven: the native recorder handshake (Phase 2B), and record-level session binding for observations (a format change).

**Windows runtime acceptance of Phase 2A has NOT been performed.** What exists is a `cargo check` for `i686-pc-windows-gnu` with the `c01-capture-launcher` feature, which type-checks the Windows code against the vendored `windows-sys 0.61.2` declarations; that build is never linked (no mingw linker is installed here) and nothing in it has been executed. Not yet observed on any host: DPAPI protect/unprotect, handle-list inheritance, `AssignProcessToJobObject` and kill-on-job-close, `CREATE_SUSPENDED`/`ResumeThread` ordering, the launcher's actual receipt over a real child, and the deterministic test-child scenarios. Phase 2A must not be called complete, and this document must not be read as evidence that a Windows capture was validated, until those runtime tests pass on a Windows host. No real capture should be treated as `VERIFIED` on the basis of this document alone.

Security review of the Phase 2A diff (pre-delivery) recorded these controls and residual risks:

* The receipt MAC is verified with the protocol's constant-time comparison, not a byte-wise `!=`.
* The verifier reports `evidence_schema` and `receipt`, so a schema v2 capture that is rewritten as v1 is visible as `receipt: absent` rather than silently verifying.
* The child command line is quoted by the CRT rules, so a value containing a space or a quote cannot inject extra arguments into the child.
* Residual: the control frames (session grant, `READY`/`FINAL` ordering, shutdown) carry no MAC and rely on the pipe having exactly two ends and no third inheritor; they must be trusted only as far as that containment holds, and Phase 2B must not extend the pipe to any other process.
* Residual: the session key, the receipt key and the DPAPI plaintext are held in ordinary buffers and are not zeroized after use.
* Residual: the deterministic test child accepts the `capture_root` from the grant without re-checking that it is absolute. That is acceptable while the launcher alone writes grants; Phase 2B's recorder handshake must validate it.
* Residual: the launcher writes `launcher-evidence-v2.json` and the message log into a directory the user controls, so an attacker who can write there can delete or replace the evidence. The receipt binds the record to the launcher key, not to the directory.
