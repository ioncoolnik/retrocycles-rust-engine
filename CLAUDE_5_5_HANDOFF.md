# Retrocycles engineering handoff for Claude 5.5

This branch preserves local main commit `269a3fe4764d27bfa1140d4ca1bf8423a3171364` and the reviewed working-tree source changes. The parent checkout is canonical. The nested `c01-validation-run-4/source` directory has a separate empty Git repository; do not transfer its `.git` directory or create a submodule.

## Project and architecture

The Rust arena engine provides deterministic geometry, spatial indexing, route planning, and the bridge library. The pinned Armagetron Advanced/Retrocycles native client owns simulation, game data, UI, and invokes the Rust static library through a C ABI. Windows integration targets i686 GNU through `integration/build_windows.py`, pinned winlibs/runtime inputs, and native overlays in `integration/original-source.patch`. Preserve deterministic Rust planning. RL training is out of scope.

## Completed Windows packaging work

Accepted package: `build/c01-native-package-20261214-branding-c`.

- EXE SHA-256: `d88d94f3fe68cfda29544a75c7546b1f0f86fe84856bbf8e6bb7bdff3e3cdabb`
- ZIP SHA-256: `9d28cd2657047b70d6dea1f2b8e137e5ff8f0c62956149d2860dfbf0a326b210`
- Static PE/import/dependency validation passed.
- Windowed and fullscreen startup showed `Retrocycles`, remained responsive, loaded the nine package DLLs from the package, and closed cleanly with exit code 0.
- The caption fix uses the existing `PROGTITLE` compile definition. No dataset acceptance follows from these packaging checks.

## Capture status and provenance blocker

No canonical genuine capture has independent provenance. The latest inspected C01 candidate is `artifacts/c01-session1-profile-20261213-103901`. Its metadata is recorder-generated and labeled `recorded_metadata_not_attestation`; process start is unknown and lifecycle is incomplete. It reports 2,701 persisted observations, 59 transition links, 16 queue drops, and zero write errors. Do not treat a manifest as independent attestation, infer identity from record counts, or claim verified action-observation links. The full C01/Phase 7 candidate audit and supporting records are retained in the engineering docs.

## Attestation protocol and Phase 1 status

`integration/docs/c01-capture-attestation-v1.md` is the complete Phase 1 specification: local Windows trust boundary, START/READY/FINAL schemas, canonical UTF-8 JSON, domain-separated HMAC-SHA256, one-time inherited pipe/key lifecycle, process-handle identity, accounting, verifier rules, failure states, and deterministic vectors.

Frozen START vector:

- Key: `000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f`
- Body SHA-256: `7f27b617cd95902024bf7e5dcf60cae7d472f3f0633addd4e138d53fb3366680`
- HMAC-SHA256: `5e753ddebfa1942b96ee77ed9872ad0d2c1dc35096fca816ddaf1711db255afc`

Phase 1 specification is present; protocol implementation and its tests remain incomplete. The accepted trust model assumes the Windows administrator, kernel, launcher binary, and host are not compromised. Never describe this as hardware-backed or universal attestation.

## Next task

Review the source-delta patch and C01 documentation. Implement in small stages: native Windows launcher using `CreateProcessW`, retained process handle and `GetProcessTimes`; one-time inherited IPC and launcher-held HMAC; recorder READY handshake and shared session binding; flush-before-FINAL accounting; offline verifier; adversarial tests. Build a separate candidate and run a genuine capture only after protocol and verifier tests pass. Preserve all historical captures and packages. Do not start RL or claim dataset readiness.

## Handoff exclusions

Generated `build`, `target`, `.codex-target-bootstrap`, historical capture `artifacts`, downloaded `upstream` trees/archives, nested validation repositories and `.git` directories, temporary transfer/scratch files, binary distributions, executed notebooks, and generated metrics are intentionally excluded. Their omission avoids committing machine-specific outputs and unreviewed capture data; pinned source revisions and build instructions remain in project docs.
