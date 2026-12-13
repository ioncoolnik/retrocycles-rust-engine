//! Dataset module for Phase 7 Stage 3 Step 8B dataset construction.
//!
//! Provides the complete pipeline for transforming verified transition-link
//! records and outcome events into deterministic, provenance-preserving,
//! integrity-checked DATASETv2 training datasets.
//!
//! Module structure:
//!   - `record` — TrainingSample definition and canonical serialization
//!   - `eligibility` — E1–E6 eligibility rules
//!   - `matching` — Verified-first transition-to-outcome matching
//!   - `splitter` — Session-level train/validation/test splitting
//!   - `writer` — Streaming DATASETv2 frame/chunk writer
//!   - `crash_safe` — Crash-safe output with .partial + atomic rename
//!   - `manifest` — Dataset manifest generation and validation
//!   - `cli` — Command-line integration

pub mod chunk;
pub mod cli;
pub mod crash_safe;
pub mod eligibility;
pub mod manifest;
pub mod matching;
pub mod record;
pub mod serialize;
pub mod splitter;
pub mod validation;
pub mod writer;
