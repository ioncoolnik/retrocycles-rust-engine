# Documentation index

This index is the starting point for the repository's technical documentation.
The project includes design notes, implementation reports, independent audits,
validation evidence, and historical experiment records. Those records are
preserved deliberately; their existence does not mean every proposed milestone
is complete.

## Start here

- [Project README](../README.md) — project scope, build, tests, benchmarks, and current limitations.
- [Development setup](development.md) — toolchain and local workflow.
- [Testing and verification](testing.md) — test targets and commands.
- [Architecture](architecture.md) — engine components and boundaries.
- [Compatibility status](compatibility.md) — implemented systems and remaining gaps.
- [Project goals](project-goals.md) — motivation and engineering principles.
- [Roadmap](../ROADMAP.md) — planned work, not a claim of completed functionality.

## Native integration

- [Integration overview](../integration/README.md) — Rust/C ABI boundary and integration scope.
- [Integration gap report](integration-gap-report.md) — comparison against the original engine and remaining migration work.
- [Windows build guide](../integration/BUILD-WINDOWS.md) — native client build requirements.
- [Release preparation](release-preparation.md) — scope, provenance, packaging, and outstanding release gates.
- [Headless build notes](../integration/headless/README.md) — native headless build evidence and simulator limitations.

## Machine-learning research

- [ML research guide](../integration/ml/README.md) — training code, observation and action contract, experiment artifacts, and evaluation.
- [Kaggle workflow](../integration/kaggle/README.md) — notebook preparation, preflight, dependencies, and known runtime gates.
- [RL experiment specification](phase7-rl-experiment-spec.md) — dated design specification and acceptance criteria.
- [RL training procedure](phase7-rl-training-procedure.md) — historical procedure and preconditions.
- [RL readiness journal](rl-readiness-execution-journal.md) — chronological evidence and investigation notes.

## Implementation reports and audits

- [Phase 7 Stage 3 Step 2 implementation report](reports/implementation/phase-7-stage-3-step-2-implementation-report.md) — historical executed-action capture implementation and its original verification record.

## Benchmarks and research records

- [Performance benchmark](performance-benchmark.md) — controlled engine comparison and interpretation limits.
- [Performance results](performance-results.csv) — per-condition summary data.
- [Phase 3B benchmark](phase3b-benchmark.md) — detailed benchmark record.
- Phase 4, 5, and 6 reports — arena intelligence, opponent tracking, recorder reliability, and route planning.
- Phase 7 reports — capture, transition identity, dataset design, evidence, implementation, and audit history.

Use the filename and date inside an individual report to establish when its
claims were measured. Do not treat an older report's status as the current
repository status without checking later code, commits, and artifacts.

## Historical status snapshots

Some Phase 7 documents intentionally preserve earlier decisions and blockers.
In particular, the readiness report dated 2026-12-12 and the design/training
documents dated 2026-12-13 predate later PPO training code and experiment
artifacts in `integration/ml/`. Their original evidence is retained as a
historical record, not silently rewritten. See the ML guide and each run's
metadata for later experiment details.

## Contribution and security

- [Contributing](../CONTRIBUTING.md)
- [Security policy](../SECURITY.md)
- [Third-party notices](../THIRD-PARTY-NOTICES.md)
