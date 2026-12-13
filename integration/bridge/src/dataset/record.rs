//! DATASETv2 training sample record.
//!
//! A `TrainingSample` is the atomic unit of an RL dataset built from
//! transition-link records (TRANSL01) and outcome events (OUTCOMV01).
//! It combines pre-action observation, executed action, post-action
//! observation, and verified outcome evidence into a single deterministic,
//! provenance-preserving record.
//!
//! Serialization is field-level, little-endian, with no padding:
//!   - All integers: little-endian
//!   - f32 fields: IEEE-754 binary32 bit pattern via `to_bits()`/`from_bits()`
//!   - f64 fields: IEEE-754 binary64 bit pattern via `to_bits()`/`from_bits()`
//!   - No padding bytes are included
//!   - Reserved fields are explicit zeros
//!
//! This matches the canonical serialization rules of TRANSL01 and OUTCOMV01.

use crate::outcome_record::{OutcomeEvent, OutcomeEventSource, OutcomeEventType, WallType};
use crate::transition_link_record::{TransitionLinkRecord, TransitionLinkTerminal};
use sha2::{Digest, Sha256};
use std::io;

pub(crate) fn valid_training_outcome(event: &OutcomeEvent) -> bool {
    event.is_verified()
        && event.schema_version == crate::outcome_record::SCHEMA_VERSION
        && event.record_size as usize == crate::outcome_record::RECORD_SIZE
        && event.session_id != [0; 16]
        && event.event_type <= OutcomeEventType::SessionInterrupted as u8
        && event.event_source <= OutcomeEventSource::DerivedRoundEnd as u8
        && event.wall_type <= WallType::Unknown as u8
        && event.validity_flags & !0x07 == 0
        && event.validity_flags != 0
        && event.death_position_x.is_finite()
        && event.death_position_y.is_finite()
        && event.reserved1 == 0
        && event.reserved2 == [0; 3]
        && event.reserved3 == 0
        && event.reserved4 == 0
}

/// DATASETv2 schema version.
pub const DATASET_SCHEMA_VERSION: u32 = 2;

/// Exact byte size of [`TrainingSample`].
pub const TRAINING_SAMPLE_SIZE: usize = 164;
pub const LEGACY_SAMPLE_SCHEMA_VERSION: u32 = 1;
pub const CURRENT_SAMPLE_SCHEMA_VERSION: u32 = 2;
pub const LEGACY_TRAINING_SAMPLE_SIZE: usize = 156;

/// Integrity state is separate from syntactic parsing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerificationState {
    Verified,
    Unverifiable,
    Invalid,
}

impl VerificationState {
    /// File-only verification never grants training authority.
    pub const fn is_training_eligible(self) -> bool {
        // File contents cannot establish native causality or data origin.
        false
    }

    /// Whether the record's own canonical bytes and digests are internally consistent.
    pub const fn has_valid_content_integrity(self) -> bool {
        matches!(self, Self::Verified)
    }
}

/// Read-only representation of an approved legacy sample. The original bytes are
/// retained exactly; the unavailable event tick is never synthesized.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LegacySampleInspection {
    pub source_transition_schema_version: u32,
    pub record_size: u32,
    pub session_id: [u8; 16],
    pub episode_id: u64,
    pub round_number: u32,
    pub transition_capture_tick: u64,
    pub player_id: u32,
    pub executed_turn: i32,
    pub pre_action_tick: u64,
    pub post_action_tick: u64,
    pub outcome_digest: u64,
    pub has_outcome: u8,
    pub truncated: u8,
    pub source_verified_flag: u8,
    pub raw: [u8; LEGACY_TRAINING_SAMPLE_SIZE],
    pub verification: VerificationState,
    pub outcome_event_tick: Option<u64>,
    pub verification_issue: Option<String>,
}

/// Read-only inspection of a fixed-layout current-schema sample. Semantic and
/// integrity failures are represented as INVALID; only a wrong byte length is
/// an undecodable-record error.
#[derive(Clone, Debug)]
pub struct CurrentSampleInspection {
    pub sample: TrainingSample,
    pub verification: VerificationState,
    pub verification_issue: Option<String>,
}

/// Parses a legacy sample for read-only inspection. It validates the designated
/// sample-link digest, but it is always UNVERIFIABLE because the 156-byte layout lacks
/// the outcome event tick needed to authenticate its canonical OUTCOMV01 digest.
pub fn inspect_legacy_sample(bytes: &[u8]) -> io::Result<LegacySampleInspection> {
    if bytes.len() != LEGACY_TRAINING_SAMPLE_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "legacy sample must be exactly 156 bytes",
        ));
    }
    let u32_at = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
    let u64_at = |o: usize| u64::from_le_bytes(bytes[o..o + 8].try_into().unwrap());
    let source_transition_schema_version = u32_at(0);
    let terminal = bytes[92];
    let truncated = bytes[93];
    let verified = bytes[94];
    let has_outcome = bytes[95];
    let event_type = bytes[96];
    let event_source = bytes[97];
    let opponent_id = u32_at(98);
    let opponent_team_id = u32_at(102);
    let killer_team_id = u32_at(106);
    let x = f32::from_bits(u32_at(110));
    let y = f32::from_bits(u32_at(114));
    let wall_type = bytes[118];
    let validity_flags = bytes[119];
    let session_id: [u8; 16] = bytes[8..24].try_into().unwrap();
    let player_id = u32_at(44);
    let executed_turn = i32::from_le_bytes(bytes[48..52].try_into().unwrap());
    let pre_action_tick = u64_at(52);
    let post_action_tick = u64_at(60);
    let mut issues = Vec::new();
    if source_transition_schema_version != 1 && source_transition_schema_version != 2 {
        issues.push("unsupported source transition schema");
    }
    if u32_at(4) != LEGACY_TRAINING_SAMPLE_SIZE as u32
        || terminal > TransitionLinkTerminal::Unknown as u8
        || truncated > 1
        || verified > 1
        || has_outcome > 1
        || bytes[152..156] != [0; 4]
        || session_id == [0; 16]
        || player_id == 0
        || executed_turn == i32::MIN
        || post_action_tick < pre_action_tick
        || u64_at(68) == 0
        || u64_at(76) == 0
    {
        issues.push("malformed legacy sample fields");
    }
    if truncated != 0 {
        issues.push("legacy sample is marked truncated");
    }
    if !x.is_finite() || !y.is_finite() {
        issues.push("legacy sample contains non-finite coordinates");
    }
    if has_outcome == 1 {
        if event_type > OutcomeEventType::SessionInterrupted as u8
            || event_source > OutcomeEventSource::Unknown as u8
            || wall_type > WallType::Unknown as u8
            || validity_flags & !0x07 != 0
        {
            issues.push("legacy outcome enum or flags invalid");
        }
    } else if event_type != 0
        || event_source != 0
        || opponent_id != 0
        || opponent_team_id != 0
        || killer_team_id != 0
        || x != 0.0
        || y != 0.0
        || wall_type != WallType::Unknown as u8
        || validity_flags != 0
    {
        issues.push("legacy outcome payload present without has_outcome");
    }
    if has_outcome != 1 || verified != 1 {
        issues.push("legacy record lacks a verified matched outcome");
    }
    // The designated 156-byte policy defines the sample link digest over the
    // canonical 156-byte record with this field zeroed. This does not verify the
    // missing OUTCOMV01 event tick or make the outcome authoritative.
    let mut canonical = bytes.to_vec();
    canonical[120..152].fill(0);
    let mut hasher = Sha256::new();
    hasher.update(LINK_DIGEST_DOMAIN_TAG);
    hasher.update(&canonical);
    let actual_link_digest = hasher.finalize();
    if actual_link_digest.as_slice() != &bytes[120..152] {
        issues.push("legacy sample link digest mismatch");
    }
    let raw: [u8; LEGACY_TRAINING_SAMPLE_SIZE] = bytes.try_into().unwrap();
    let verification = if issues.is_empty() {
        VerificationState::Unverifiable
    } else {
        VerificationState::Invalid
    };
    let verification_issue = if issues.is_empty() {
        Some("legacy layout does not preserve the outcome event tick".to_string())
    } else {
        Some(issues.join("; "))
    };
    Ok(LegacySampleInspection {
        source_transition_schema_version,
        record_size: u32_at(4),
        session_id,
        episode_id: u64_at(24),
        round_number: u32_at(32),
        transition_capture_tick: u64_at(36),
        player_id,
        executed_turn,
        pre_action_tick,
        post_action_tick,
        outcome_digest: u64_at(84),
        has_outcome,
        truncated,
        source_verified_flag: verified,
        raw,
        verification,
        outcome_event_tick: None,
        verification_issue,
    })
}

/// SHA-256 digest size.
pub const SHA256_DIGEST_SIZE: usize = 32;

/// Maximum payload length per DATASETv2 frame (1 MiB).
pub const MAX_PAYLOAD_LEN: u32 = 1_048_576;

/// Dataset link digest domain-separation tag.
pub const LINK_DIGEST_DOMAIN_TAG: &[u8] = b"retrocycles-dataset-link-v1";

/// Eligibility rejection reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RejectionReason {
    /// Sample is eligible.
    Eligible = 0,
    /// No verified outcome (has_outcome == 0).
    NoVerifiedOutcome = 1,
    /// Transition data is truncated.
    Truncated = 2,
    /// Invalid schema version.
    InvalidSchemaVersion = 3,
    /// Invalid tick range (post_action_tick < pre_action_tick).
    InvalidTickRange = 4,
    /// Invalid session ID (all zeros).
    InvalidSessionId = 5,
    /// Invalid player ID.
    InvalidPlayerId = 6,
    /// Invalid executed turn (unknown / i32::MIN).
    InvalidExecutedTurn = 7,
    /// Missing observation digests (pre or post is zero).
    MissingObservationDigest = 8,
    /// Invalid terminal value.
    InvalidTerminal = 9,
    /// Outcome event missing for verified sample.
    MissingOutcomeEvent = 10,
    /// Ambiguous outcome match (multiple verified outcomes).
    AmbiguousOutcome = 11,
    /// Invalid outcome event type.
    InvalidOutcomeEventType = 12,
    /// Transition record was not independently verified.
    UnverifiedTransition = 13,
    /// Sample fields or integrity digest failed canonical validation.
    InvalidSampleIntegrity = 14,
    /// No independent session-bound causal proof and origin policy are present.
    MissingIndependentCausalEvidence = 15,
}

pub const REJECTION_REASON_COUNT: usize =
    RejectionReason::MissingIndependentCausalEvidence as usize + 1;

impl RejectionReason {
    pub fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Eligible,
            1 => Self::NoVerifiedOutcome,
            2 => Self::Truncated,
            3 => Self::InvalidSchemaVersion,
            4 => Self::InvalidTickRange,
            5 => Self::InvalidSessionId,
            6 => Self::InvalidPlayerId,
            7 => Self::InvalidExecutedTurn,
            8 => Self::MissingObservationDigest,
            9 => Self::InvalidTerminal,
            10 => Self::MissingOutcomeEvent,
            11 => Self::AmbiguousOutcome,
            12 => Self::InvalidOutcomeEventType,
            13 => Self::UnverifiedTransition,
            14 => Self::InvalidSampleIntegrity,
            15 => Self::MissingIndependentCausalEvidence,
            _ => Self::Eligible,
        }
    }
}

/// Result of eligibility evaluation.
#[derive(Clone, Debug)]
pub struct EligibilityResult {
    pub eligible: bool,
    pub rejection_reason: RejectionReason,
}

/// Dataset construction statistics.
#[derive(Clone, Debug, Default)]
pub struct DatasetStats {
    pub total_source_records: u64,
    pub eligible_samples: u64,
    pub rejected_samples: u64,
    pub rejection_counts: [u64; REJECTION_REASON_COUNT],
    pub sessions_count: u64,
    pub samples_per_session: Vec<(String, u64)>,
    pub train_count: u64,
    pub validation_count: u64,
    pub test_count: u64,
    pub total_bytes: u64,
    pub total_chunks: u64,
}

/// A single DATASETv2 training sample.
///
/// Combines a transition-link record with its matched outcome event
/// (if any) into a deterministic, self-describing record suitable
/// for RL training.
#[repr(C, packed)]
#[derive(Clone, Copy, Debug)]
pub struct TrainingSample {
    // Core identity (offsets match TRANSL01 layout for compatibility)
    pub schema_version: u32,  // 0
    pub record_size: u32,     // 4
    pub session_id: [u8; 16], // 8
    pub episode_id: u64,      // 24
    pub round_number: u32,    // 32
    pub capture_tick: u64,    // 36
    pub player_id: u32,       // 44
    // Action (from TransitionLinkRecord)
    pub executed_turn: i32, // 48
    // Tick provenance (from TransitionLinkRecord)
    pub pre_action_tick: u64,  // 52
    pub post_action_tick: u64, // 60
    // Observation digests (from TransitionLinkRecord)
    pub pre_obs_digest: u64,  // 68
    pub post_obs_digest: u64, // 76
    // Outcome linkage (from TransitionLinkRecord)
    pub outcome_digest: u64, // 84  (FNV-1a of canonical outcome serialization)
    pub terminal: u8,        // 92
    pub truncated: u8,       // 93
    pub verified: u8,        // 94
    pub has_outcome: u8,     // 95
    // Outcome event details (from OutcomeEvent, valid when has_outcome == 1)
    pub outcome_event_type: u8,   // 96
    pub outcome_event_source: u8, // 97
    pub opponent_id: u32,         // 98
    pub opponent_team_id: u32,    // 102
    pub killer_team_id: u32,      // 106
    pub death_position_x: f32,    // 110 (IEEE-754 binary32 bit pattern)
    pub death_position_y: f32,    // 114 (IEEE-754 binary32 bit pattern)
    pub wall_type: u8,            // 118
    pub validity_flags: u8,       // 119
    // Dataset integrity
    pub link_digest: [u8; 32], // 120 (SHA-256 of canonical sample serialization)
    pub reserved: [u8; 4],     // 152
    pub outcome_capture_tick: u64, // 156 (tick of the matched OUTCOMV01 event)
} // Total: 164 bytes

impl TrainingSample {
    /// Creates a new `TrainingSample` from a transition-link record and
    /// optional matched outcome event.
    ///
    /// Returns `None` if the transition-link record is missing required
    /// provenance fields.
    pub fn from_link_record(
        link: &TransitionLinkRecord,
        outcome: Option<&OutcomeEvent>,
    ) -> Option<Self> {
        if let Some(event) = outcome
            && (!valid_training_outcome(event)
                || link.has_outcome != 1
                || link.verified != 1
                || event.session_id != link.session_id
                || event.episode_id != link.episode_id
                || event.round_number != link.round_number
                || event.player_id != link.player_id
                || (event.capture_tick != link.capture_tick
                    && Some(event.capture_tick) != link.capture_tick.checked_add(1)
                    && !(2..=5).contains(&event.event_type))
                || crate::transition_link_record::digest(
                    &crate::outcome_record::canonical_serialize_outcome_event(event),
                ) != link.outcome_digest)
        {
            return None;
        }
        // Validate required fields
        if link.schema_version != 1 && link.schema_version != 2 {
            return None;
        }
        if link.session_id == [0u8; 16] {
            return None;
        }
        if link.player_id == 0 {
            return None;
        }
        if link.executed_turn == i32::MIN {
            return None;
        }
        if link.pre_obs_digest == 0 || link.post_obs_digest == 0 {
            return None;
        }
        if link.terminal > TransitionLinkTerminal::Unknown as u8 {
            return None;
        }

        let mut sample = Self {
            schema_version: link.schema_version,
            record_size: TRAINING_SAMPLE_SIZE as u32,
            session_id: link.session_id,
            episode_id: link.episode_id,
            round_number: link.round_number,
            capture_tick: link.capture_tick,
            player_id: link.player_id,
            executed_turn: link.executed_turn,
            pre_action_tick: link.pre_action_tick,
            post_action_tick: link.post_action_tick,
            pre_obs_digest: link.pre_obs_digest,
            post_obs_digest: link.post_obs_digest,
            outcome_digest: link.outcome_digest,
            terminal: link.terminal,
            truncated: link.truncated,
            verified: link.verified,
            has_outcome: if outcome.is_some() { 1 } else { 0 },
            outcome_event_type: 0,
            outcome_event_source: 0,
            opponent_id: 0,
            opponent_team_id: 0,
            killer_team_id: 0,
            death_position_x: 0.0,
            death_position_y: 0.0,
            wall_type: WallType::Unknown as u8,
            validity_flags: 0,
            link_digest: [0u8; 32],
            reserved: [0u8; 4],
            outcome_capture_tick: outcome.map_or(0, |event| event.capture_tick),
        };

        // Populate outcome event fields if available
        if let Some(event) = outcome {
            sample.outcome_event_type = event.event_type;
            sample.outcome_event_source = event.event_source;
            sample.opponent_id = event.opponent_id;
            sample.opponent_team_id = event.opponent_team_id;
            sample.killer_team_id = event.killer_team_id;
            sample.death_position_x = event.death_position_x;
            sample.death_position_y = event.death_position_y;
            sample.wall_type = event.wall_type;
            sample.validity_flags = event.validity_flags;
        }

        // Compute SHA-256 link digest
        sample.link_digest = Self::compute_link_digest(&sample);

        Some(sample)
    }

    /// Computes the SHA-256 dataset link digest for a training sample.
    ///
    /// The digest is computed over the canonical serialization of the
    /// sample with the link_digest field zeroed, prefixed by the
    /// domain-separation tag.
    pub fn compute_link_digest(sample: &Self) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(LINK_DIGEST_DOMAIN_TAG);
        let mut digest_input = *sample;
        digest_input.link_digest = [0; 32];
        let serialized = digest_input.canonical_serialize();
        hasher.update(serialized);
        let result = hasher.finalize();
        let mut digest = [0u8; 32];
        digest.copy_from_slice(&result);
        digest
    }

    /// Canonical field-level serialization.
    ///
    /// All integers are little-endian. f32 fields use `to_bits()`.
    /// No padding bytes are included. Returns exactly
    /// [`TRAINING_SAMPLE_SIZE`] bytes.
    pub fn canonical_serialize(&self) -> [u8; TRAINING_SAMPLE_SIZE] {
        let mut out = [0u8; TRAINING_SAMPLE_SIZE];
        let mut offset = 0;
        macro_rules! write_le {
            ($val:expr, $n:expr) => {{
                let bytes = $val.to_le_bytes();
                out[offset..offset + $n].copy_from_slice(&bytes);
                offset += $n;
            }};
        }
        write_le!(self.schema_version, 4);
        write_le!(self.record_size, 4);
        out[offset..offset + 16].copy_from_slice(&self.session_id);
        offset += 16;
        write_le!(self.episode_id, 8);
        write_le!(self.round_number, 4);
        write_le!(self.capture_tick, 8);
        write_le!(self.player_id, 4);
        write_le!(self.executed_turn, 4);
        write_le!(self.pre_action_tick, 8);
        write_le!(self.post_action_tick, 8);
        write_le!(self.pre_obs_digest, 8);
        write_le!(self.post_obs_digest, 8);
        write_le!(self.outcome_digest, 8);
        out[offset] = self.terminal;
        offset += 1;
        out[offset] = self.truncated;
        offset += 1;
        out[offset] = self.verified;
        offset += 1;
        out[offset] = self.has_outcome;
        offset += 1;
        out[offset] = self.outcome_event_type;
        offset += 1;
        out[offset] = self.outcome_event_source;
        offset += 1;
        write_le!(self.opponent_id, 4);
        write_le!(self.opponent_team_id, 4);
        write_le!(self.killer_team_id, 4);
        write_le!(self.death_position_x.to_bits(), 4);
        write_le!(self.death_position_y.to_bits(), 4);
        out[offset] = self.wall_type;
        offset += 1;
        out[offset] = self.validity_flags;
        offset += 1;
        out[offset..offset + 32].copy_from_slice(&self.link_digest);
        offset += 32;
        out[offset..offset + 4].copy_from_slice(&self.reserved);
        offset += 4;
        write_le!(self.outcome_capture_tick, 8);
        debug_assert_eq!(offset, TRAINING_SAMPLE_SIZE);
        out
    }

    /// Deserializes a `TrainingSample` from canonical bytes.
    pub fn canonical_deserialize(bytes: &[u8]) -> io::Result<Self> {
        let sample = Self::decode_canonical_fields(bytes)?;
        Self::validate_canonical_integrity(&sample)?;
        Ok(sample)
    }

    /// Decodes a fixed-layout record for inspection. A decoded record is not
    /// thereby trusted; callers must use the explicit verification state.
    pub fn inspect_canonical(bytes: &[u8]) -> io::Result<CurrentSampleInspection> {
        let sample = Self::decode_canonical_fields(bytes)?;
        let integrity = Self::validate_canonical_integrity(&sample);
        let status_issue =
            if sample.has_outcome != 1 || sample.verified != 1 || sample.truncated != 0 {
                Some("current sample lacks verified outcome evidence or is truncated".to_string())
            } else {
                None
            };
        let (verification, verification_issue) = match (integrity, status_issue) {
            (Ok(()), None) => (VerificationState::Verified, None),
            (Err(error), _) => (VerificationState::Invalid, Some(error.to_string())),
            (Ok(()), Some(issue)) => (VerificationState::Invalid, Some(issue)),
        };
        Ok(CurrentSampleInspection {
            sample,
            verification,
            verification_issue,
        })
    }

    fn decode_canonical_fields(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() != TRAINING_SAMPLE_SIZE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "current training sample must be exactly 164 bytes",
            ));
        }
        let mut offset = 0;
        macro_rules! read_bytes {
            ($n:expr) => {{
                let b: [u8; $n] = bytes[offset..offset + $n].try_into().unwrap();
                offset += $n;
                b
            }};
        }
        let schema_version = u32::from_le_bytes(read_bytes!(4));
        let record_size = u32::from_le_bytes(read_bytes!(4));
        let mut session_id = [0u8; 16];
        session_id.copy_from_slice(&bytes[offset..offset + 16]);
        offset += 16;
        let episode_id = u64::from_le_bytes(read_bytes!(8));
        let round_number = u32::from_le_bytes(read_bytes!(4));
        let capture_tick = u64::from_le_bytes(read_bytes!(8));
        let player_id = u32::from_le_bytes(read_bytes!(4));
        let executed_turn = i32::from_le_bytes(read_bytes!(4));
        let pre_action_tick = u64::from_le_bytes(read_bytes!(8));
        let post_action_tick = u64::from_le_bytes(read_bytes!(8));
        let pre_obs_digest = u64::from_le_bytes(read_bytes!(8));
        let post_obs_digest = u64::from_le_bytes(read_bytes!(8));
        let outcome_digest = u64::from_le_bytes(read_bytes!(8));
        let terminal = bytes[offset];
        offset += 1;
        let truncated = bytes[offset];
        offset += 1;
        let verified = bytes[offset];
        offset += 1;
        let has_outcome = bytes[offset];
        offset += 1;

        let outcome_event_type = bytes[offset];
        offset += 1;
        let outcome_event_source = bytes[offset];
        offset += 1;
        let opponent_id = u32::from_le_bytes(read_bytes!(4));
        let opponent_team_id = u32::from_le_bytes(read_bytes!(4));
        let killer_team_id = u32::from_le_bytes(read_bytes!(4));
        let death_position_x = f32::from_bits(u32::from_le_bytes(read_bytes!(4)));
        let death_position_y = f32::from_bits(u32::from_le_bytes(read_bytes!(4)));
        let wall_type = bytes[offset];
        offset += 1;
        let validity_flags = bytes[offset];
        offset += 1;
        let mut link_digest = [0u8; 32];
        link_digest.copy_from_slice(&bytes[offset..offset + 32]);
        offset += 32;
        let mut reserved = [0u8; 4];
        reserved.copy_from_slice(&bytes[offset..offset + 4]);
        offset += 4;
        let outcome_capture_tick =
            u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap());
        let sample = Self {
            schema_version,
            record_size,
            session_id,
            episode_id,
            round_number,
            capture_tick,
            player_id,
            executed_turn,
            pre_action_tick,
            post_action_tick,
            pre_obs_digest,
            post_obs_digest,
            outcome_digest,
            terminal,
            truncated,
            verified,
            has_outcome,
            outcome_event_type,
            outcome_event_source,
            opponent_id,
            opponent_team_id,
            killer_team_id,
            death_position_x,
            death_position_y,
            wall_type,
            validity_flags,
            link_digest,
            reserved,
            outcome_capture_tick,
        };
        debug_assert_eq!(offset + 8, TRAINING_SAMPLE_SIZE);
        Ok(sample)
    }

    fn validate_canonical_integrity(sample: &Self) -> io::Result<()> {
        if sample.schema_version != 1 && sample.schema_version != 2 {
            let schema_version = sample.schema_version;
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unsupported schema_version: {}", schema_version),
            ));
        }
        if sample.terminal > TransitionLinkTerminal::Unknown as u8 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid terminal value: {}", sample.terminal),
            ));
        }
        if sample.has_outcome > 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid has_outcome value: {}", sample.has_outcome),
            ));
        }
        if sample.record_size as usize != TRAINING_SAMPLE_SIZE
            || sample.truncated > 1
            || sample.verified > 1
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid sample size or boolean field",
            ));
        }
        if sample.has_outcome == 1
            && (sample.outcome_event_type > OutcomeEventType::SessionInterrupted as u8
                || sample.outcome_event_source > OutcomeEventSource::DerivedRoundEnd as u8
                || sample.wall_type > WallType::Unknown as u8
                || sample.validity_flags & !0x07 != 0
                || sample.validity_flags == 0)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "outcome payload contains invalid enum or flags",
            ));
        }
        if sample.has_outcome == 0
            && (sample.outcome_event_type != 0
                || sample.outcome_event_source != 0
                || sample.opponent_id != 0
                || sample.opponent_team_id != 0
                || sample.killer_team_id != 0
                || sample.death_position_x != 0.0
                || sample.death_position_y != 0.0
                || sample.wall_type != WallType::Unknown as u8
                || sample.validity_flags != 0
                || sample.outcome_capture_tick != 0)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "outcome payload present without has_outcome",
            ));
        }
        if sample.session_id == [0; 16]
            || sample.player_id == 0
            || sample.executed_turn == i32::MIN
            || sample.post_action_tick < sample.pre_action_tick
            || sample.pre_obs_digest == 0
            || sample.post_obs_digest == 0
            || sample.reserved != [0; 4]
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "sample provenance or reserved fields invalid",
            ));
        }
        if !sample.death_position_x.is_finite()
            || !sample.death_position_y.is_finite()
            || TrainingSample::compute_link_digest(sample) != sample.link_digest
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "sample digest or numeric validation failed",
            ));
        }
        if sample.has_outcome == 1
            && (!sample.canonical_outcome_is_valid()
                || sample.canonical_outcome_digest() != sample.outcome_digest)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "matched outcome does not match transition outcome digest",
            ));
        }
        Ok(())
    }

    /// Returns VERIFIED only when the canonical current-schema record passes
    /// every integrity check and contains a verified, non-truncated outcome.
    pub fn verification_state(&self) -> VerificationState {
        if self.has_outcome != 1 || self.verified != 1 || self.truncated != 0 {
            return VerificationState::Invalid;
        }
        match Self::validate_canonical_integrity(self) {
            Ok(()) => VerificationState::Verified,
            Err(_) => VerificationState::Invalid,
        }
    }

    /// Reconstructs the matched event's canonical OUTCOMV01 bytes from the
    /// fields retained in this sample and returns its FNV-1a digest.
    pub fn canonical_outcome_digest(&self) -> u64 {
        let event = self.canonical_outcome_event();
        crate::transition_link_record::digest(
            &crate::outcome_record::canonical_serialize_outcome_event(&event),
        )
    }

    fn canonical_outcome_is_valid(&self) -> bool {
        valid_training_outcome(&self.canonical_outcome_event())
    }

    fn canonical_outcome_event(&self) -> OutcomeEvent {
        OutcomeEvent {
            session_id: self.session_id,
            episode_id: self.episode_id,
            round_number: self.round_number,
            capture_tick: self.outcome_capture_tick,
            player_id: self.player_id,
            event_type: self.outcome_event_type,
            event_source: self.outcome_event_source,
            opponent_id: self.opponent_id,
            opponent_team_id: self.opponent_team_id,
            killer_team_id: self.killer_team_id,
            death_position_x: self.death_position_x,
            death_position_y: self.death_position_y,
            wall_type: self.wall_type,
            validity_flags: self.validity_flags,
            ..OutcomeEvent::default()
        }
    }

    /// Returns the SHA-256 link digest as a hex string.
    pub fn link_digest_hex(&self) -> String {
        self.link_digest
            .iter()
            .map(|b| format!("{:02x}", b))
            .collect()
    }
}

impl Default for TrainingSample {
    fn default() -> Self {
        Self {
            schema_version: DATASET_SCHEMA_VERSION,
            record_size: TRAINING_SAMPLE_SIZE as u32,
            session_id: [0u8; 16],
            episode_id: 0,
            round_number: 0,
            capture_tick: 0,
            player_id: 0,
            executed_turn: i32::MIN,
            pre_action_tick: 0,
            post_action_tick: 0,
            pre_obs_digest: 0,
            post_obs_digest: 0,
            outcome_digest: 0,
            terminal: TransitionLinkTerminal::Unknown as u8,
            truncated: 0,
            verified: 0,
            has_outcome: 0,
            outcome_event_type: 0,
            outcome_event_source: 0,
            opponent_id: 0,
            opponent_team_id: 0,
            killer_team_id: 0,
            death_position_x: 0.0,
            death_position_y: 0.0,
            wall_type: WallType::Unknown as u8,
            validity_flags: 0,
            link_digest: [0u8; 32],
            reserved: [0u8; 4],
            outcome_capture_tick: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outcome_record::OutcomeEventType;

    fn valid_legacy_sample() -> [u8; LEGACY_TRAINING_SAMPLE_SIZE] {
        let mut bytes = [0u8; LEGACY_TRAINING_SAMPLE_SIZE];
        bytes[0..4].copy_from_slice(&2u32.to_le_bytes()); // source transition schema
        bytes[4..8].copy_from_slice(&(LEGACY_TRAINING_SAMPLE_SIZE as u32).to_le_bytes());
        bytes[8..24].copy_from_slice(&[1; 16]);
        bytes[24..32].copy_from_slice(&3u64.to_le_bytes());
        bytes[32..36].copy_from_slice(&1u32.to_le_bytes());
        bytes[36..44].copy_from_slice(&20u64.to_le_bytes());
        bytes[44..48].copy_from_slice(&2u32.to_le_bytes());
        bytes[48..52].copy_from_slice(&1i32.to_le_bytes());
        bytes[52..60].copy_from_slice(&19u64.to_le_bytes());
        bytes[60..68].copy_from_slice(&21u64.to_le_bytes());
        bytes[68..76].copy_from_slice(&1u64.to_le_bytes());
        bytes[76..84].copy_from_slice(&2u64.to_le_bytes());
        bytes[92] = TransitionLinkTerminal::NotTerminal as u8;
        bytes[94] = 1;
        bytes[95] = 1;
        bytes[96] = OutcomeEventType::Elimination as u8;
        bytes[97] = OutcomeEventSource::ObservedDeathCall as u8;
        bytes[119] = 1;
        let mut canonical = bytes;
        canonical[120..152].fill(0);
        let mut hasher = Sha256::new();
        hasher.update(LINK_DIGEST_DOMAIN_TAG);
        hasher.update(canonical);
        bytes[120..152].copy_from_slice(&hasher.finalize());
        bytes
    }

    fn valid_current_sample() -> TrainingSample {
        let mut link = TransitionLinkRecord {
            schema_version: 2,
            session_id: [7; 16],
            episode_id: 9,
            round_number: 3,
            capture_tick: 100,
            player_id: 4,
            executed_turn: 1,
            pre_action_tick: 99,
            post_action_tick: 101,
            pre_obs_digest: 11,
            post_obs_digest: 12,
            terminal: TransitionLinkTerminal::Terminal as u8,
            verified: 1,
            has_outcome: 1,
            ..TransitionLinkRecord::default()
        };
        let event = OutcomeEvent {
            session_id: link.session_id,
            episode_id: link.episode_id,
            round_number: link.round_number,
            capture_tick: link.capture_tick,
            player_id: link.player_id,
            event_type: OutcomeEventType::Elimination as u8,
            event_source: OutcomeEventSource::ObservedDeathCall as u8,
            death_position_x: 5.0,
            death_position_y: 6.0,
            wall_type: WallType::Unknown as u8,
            validity_flags: 1,
            ..OutcomeEvent::default()
        };
        link.outcome_digest = crate::transition_link_record::digest(
            &crate::outcome_record::canonical_serialize_outcome_event(&event),
        );
        TrainingSample::from_link_record(&link, Some(&event)).unwrap()
    }

    #[test]
    fn training_sample_size_is_164_bytes() {
        assert_eq!(std::mem::size_of::<TrainingSample>(), TRAINING_SAMPLE_SIZE);
        assert_eq!(TRAINING_SAMPLE_SIZE, 164);
    }

    #[test]
    fn legacy_sample_is_readable_but_unverifiable_and_keeps_source_schema() {
        let bytes = valid_legacy_sample();
        let sample = inspect_legacy_sample(&bytes).unwrap();
        assert_eq!(sample.source_transition_schema_version, 2);
        assert_eq!(sample.transition_capture_tick, 20);
        assert_eq!(sample.outcome_event_tick, None);
        assert_eq!(sample.verification, VerificationState::Unverifiable);
        assert_eq!(sample.raw, bytes);
    }

    #[test]
    fn legacy_wrong_size_is_undecodable_but_malformed_flags_are_invalid() {
        assert!(inspect_legacy_sample(&[0; LEGACY_TRAINING_SAMPLE_SIZE - 1]).is_err());
        let mut bytes = valid_legacy_sample();
        bytes[95] = 2;
        let inspection = inspect_legacy_sample(&bytes).unwrap();
        assert_eq!(inspection.verification, VerificationState::Invalid);
        assert!(!inspection.verification.is_training_eligible());
    }

    #[test]
    fn legacy_sample_rejects_truncation_and_contradictory_payload() {
        let mut bytes = valid_legacy_sample();
        bytes[93] = 1;
        assert_eq!(
            inspect_legacy_sample(&bytes).unwrap().verification,
            VerificationState::Invalid
        );
        bytes[93] = 0;
        bytes[95] = 0;
        bytes[96] = 1;
        assert_eq!(
            inspect_legacy_sample(&bytes).unwrap().verification,
            VerificationState::Invalid
        );
    }

    #[test]
    fn legacy_sample_link_digest_mismatch_is_rejected_without_promoting_outcome() {
        let mut bytes = valid_legacy_sample();
        bytes[110] ^= 0x01;
        let inspection = inspect_legacy_sample(&bytes).unwrap();
        assert_eq!(inspection.verification, VerificationState::Invalid);
        assert!(
            inspection
                .verification_issue
                .as_deref()
                .unwrap()
                .contains("link digest mismatch")
        );
        assert!(!inspection.verification.is_training_eligible());
    }

    #[test]
    fn legacy_without_event_tick_is_unverifiable_but_integrity_failure_is_invalid() {
        let inspection = inspect_legacy_sample(&valid_legacy_sample()).unwrap();
        assert_eq!(inspection.verification, VerificationState::Unverifiable);
        assert!(!inspection.verification.is_training_eligible());
        assert!(
            inspection
                .verification_issue
                .as_deref()
                .unwrap()
                .contains("event tick")
        );

        let mut bytes = valid_legacy_sample();
        bytes[120] ^= 1;
        let invalid = inspect_legacy_sample(&bytes).unwrap();
        assert_eq!(invalid.verification, VerificationState::Invalid);
        assert!(!invalid.verification.is_training_eligible());
    }

    #[test]
    fn current_inspection_separates_content_integrity_from_training_authority() {
        let sample = valid_current_sample();
        let inspection = TrainingSample::inspect_canonical(&sample.canonical_serialize()).unwrap();
        assert_eq!(inspection.verification, VerificationState::Verified);
        assert!(!inspection.verification.is_training_eligible());
        assert!(inspection.verification.has_valid_content_integrity());
        assert_eq!(sample.verification_state(), VerificationState::Verified);

        let mut invalid = sample;
        invalid.outcome_capture_tick += 1;
        invalid.link_digest = TrainingSample::compute_link_digest(&invalid);
        let bytes = invalid.canonical_serialize();
        let inspection = TrainingSample::inspect_canonical(&bytes).unwrap();
        assert_eq!(inspection.verification, VerificationState::Invalid);
        assert!(
            inspection
                .verification_issue
                .as_deref()
                .unwrap()
                .contains("outcome")
        );
        assert!(!inspection.verification.is_training_eligible());
        assert_eq!(invalid.verification_state(), VerificationState::Invalid);
        let eligibility = crate::dataset::eligibility::evaluate_eligibility(&invalid);
        assert!(!eligibility.eligible);
        assert_eq!(
            eligibility.rejection_reason,
            RejectionReason::InvalidSampleIntegrity
        );
    }

    #[test]
    fn current_record_without_verified_outcome_is_invalid_not_unverifiable() {
        let link = TransitionLinkRecord {
            schema_version: 2,
            session_id: [1; 16],
            player_id: 1,
            executed_turn: 0,
            pre_action_tick: 1,
            post_action_tick: 2,
            pre_obs_digest: 1,
            post_obs_digest: 2,
            ..TransitionLinkRecord::default()
        };
        let sample = TrainingSample::from_link_record(&link, None).unwrap();
        let inspection = TrainingSample::inspect_canonical(&sample.canonical_serialize()).unwrap();
        assert_eq!(inspection.verification, VerificationState::Invalid);
        assert!(!inspection.verification.is_training_eligible());
    }

    #[test]
    fn training_sample_default() {
        let sample = TrainingSample::default();
        let serialized = sample.canonical_serialize();
        assert_eq!(serialized.len(), TRAINING_SAMPLE_SIZE);
        // schema_version at offset 0
        assert_eq!(
            u32::from_le_bytes([serialized[0], serialized[1], serialized[2], serialized[3]]),
            DATASET_SCHEMA_VERSION
        );
        // has_outcome at offset 95
        assert_eq!(serialized[95], 0);
        // truncated at offset 93
        assert_eq!(serialized[93], 0);
        // link_digest at offset 120
        assert_eq!(&serialized[120..152], &[0u8; 32]);
    }

    #[test]
    fn training_sample_from_link_record_with_outcome() {
        let mut link = TransitionLinkRecord {
            schema_version: 2,
            session_id: [1u8; 16],
            episode_id: 42,
            round_number: 7,
            capture_tick: 1000,
            player_id: 3,
            executed_turn: 1,
            pre_action_tick: 999,
            post_action_tick: 1001,
            pre_obs_digest: 0xdeadbeefcafebabe,
            post_obs_digest: 0xfeedface12345678,
            outcome_digest: 0xcafebabecafe1234,
            terminal: TransitionLinkTerminal::Terminal as u8,
            truncated: 0,
            verified: 1,
            has_outcome: 1,
            ..TransitionLinkRecord::default()
        };

        let event = OutcomeEvent {
            session_id: [1u8; 16],
            episode_id: 42,
            round_number: 7,
            capture_tick: 1000,
            player_id: 3,
            event_type: OutcomeEventType::Elimination as u8,
            event_source: crate::outcome_record::OutcomeEventSource::ObservedDeathCall as u8,
            opponent_id: 5,
            opponent_team_id: 2,
            killer_team_id: 2,
            death_position_x: 10.0,
            death_position_y: 20.0,
            wall_type: crate::outcome_record::WallType::Enemy as u8,
            validity_flags: 0x07,
            ..OutcomeEvent::default()
        };
        link.outcome_digest = crate::transition_link_record::digest(
            &crate::outcome_record::canonical_serialize_outcome_event(&event),
        );

        let sample = TrainingSample::from_link_record(&link, Some(&event)).unwrap();
        let serialized = sample.canonical_serialize();
        // has_outcome at offset 95
        assert_eq!(serialized[95], 1);
        // outcome_event_type at offset 96
        assert_eq!(serialized[96], OutcomeEventType::Elimination as u8);
        // opponent_id at offset 98 (u32 LE)
        assert_eq!(
            u32::from_le_bytes([
                serialized[98],
                serialized[99],
                serialized[100],
                serialized[101]
            ]),
            5
        );
        let outcome_capture_tick = sample.outcome_capture_tick;
        assert_eq!(outcome_capture_tick, 1000);
        // death_position_x at offset 110 (f32 LE)
        assert_eq!(
            f32::from_bits(u32::from_le_bytes([
                serialized[110],
                serialized[111],
                serialized[112],
                serialized[113]
            ])),
            10.0
        );
        assert!(!sample.link_digest.iter().all(|&b| b == 0));
    }

    #[test]
    fn training_sample_from_link_record_without_outcome() {
        let link = TransitionLinkRecord {
            schema_version: 2,
            session_id: [1u8; 16],
            episode_id: 42,
            round_number: 7,
            capture_tick: 1000,
            player_id: 3,
            executed_turn: 1,
            pre_action_tick: 999,
            post_action_tick: 1001,
            pre_obs_digest: 0xdeadbeefcafebabe,
            post_obs_digest: 0xfeedface12345678,
            outcome_digest: 0,
            terminal: TransitionLinkTerminal::Unknown as u8,
            truncated: 0,
            verified: 0,
            has_outcome: 0,
            ..TransitionLinkRecord::default()
        };

        let sample = TrainingSample::from_link_record(&link, None).unwrap();
        let serialized = sample.canonical_serialize();
        assert_eq!(serialized[95], 0); // has_outcome
        assert_eq!(serialized[96], 0); // outcome_event_type
        assert_eq!(
            u32::from_le_bytes([
                serialized[98],
                serialized[99],
                serialized[100],
                serialized[101]
            ]),
            0
        ); // opponent_id
    }

    #[test]
    fn has_outcome_without_payload_is_rejected_after_digest_recomputed() {
        let link = TransitionLinkRecord {
            schema_version: 2,
            session_id: [1; 16],
            episode_id: 42,
            round_number: 7,
            capture_tick: 1000,
            player_id: 3,
            executed_turn: 1,
            pre_action_tick: 999,
            post_action_tick: 1001,
            pre_obs_digest: 11,
            post_obs_digest: 12,
            ..TransitionLinkRecord::default()
        };
        let mut sample = TrainingSample::from_link_record(&link, None).unwrap();
        sample.has_outcome = 1;
        sample.link_digest = TrainingSample::compute_link_digest(&sample);
        assert!(TrainingSample::canonical_deserialize(&sample.canonical_serialize()).is_err());
    }

    #[test]
    fn serialized_outcome_digest_mismatch_is_rejected_even_with_sample_digest() {
        let mut link = TransitionLinkRecord {
            schema_version: 2,
            session_id: [2; 16],
            episode_id: 4,
            round_number: 3,
            capture_tick: 100,
            player_id: 7,
            executed_turn: 1,
            pre_action_tick: 99,
            post_action_tick: 101,
            pre_obs_digest: 1,
            post_obs_digest: 2,
            verified: 1,
            has_outcome: 1,
            ..TransitionLinkRecord::default()
        };
        let event = OutcomeEvent {
            session_id: link.session_id,
            episode_id: link.episode_id,
            round_number: link.round_number,
            capture_tick: 101,
            player_id: link.player_id,
            event_type: OutcomeEventType::Elimination as u8,
            event_source: crate::outcome_record::OutcomeEventSource::ObservedDeathCall as u8,
            validity_flags: 1,
            ..OutcomeEvent::default()
        };
        link.outcome_digest = crate::transition_link_record::digest(
            &crate::outcome_record::canonical_serialize_outcome_event(&event),
        );
        let mut sample = TrainingSample::from_link_record(&link, Some(&event)).unwrap();
        sample.outcome_digest ^= 1;
        sample.link_digest = TrainingSample::compute_link_digest(&sample);
        assert!(TrainingSample::canonical_deserialize(&sample.canonical_serialize()).is_err());
    }

    #[test]
    fn training_sample_canonical_roundtrip() {
        let mut link = TransitionLinkRecord {
            schema_version: 2,
            session_id: [42u8; 16],
            episode_id: 99,
            round_number: 3,
            capture_tick: 5000,
            player_id: 7,
            executed_turn: -1,
            pre_action_tick: 4999,
            post_action_tick: 5001,
            pre_obs_digest: 0x1111111111111111,
            post_obs_digest: 0x2222222222222222,
            outcome_digest: 0x3333333333333333,
            terminal: TransitionLinkTerminal::Terminal as u8,
            truncated: 0,
            verified: 1,
            has_outcome: 1,
            ..TransitionLinkRecord::default()
        };
        let event = OutcomeEvent {
            session_id: link.session_id,
            episode_id: link.episode_id,
            round_number: link.round_number,
            capture_tick: 5003,
            player_id: link.player_id,
            event_type: OutcomeEventType::RoundWon as u8,
            event_source: crate::outcome_record::OutcomeEventSource::ObservedDeathCall as u8,
            validity_flags: 1,
            ..OutcomeEvent::default()
        };
        link.outcome_digest = crate::transition_link_record::digest(
            &crate::outcome_record::canonical_serialize_outcome_event(&event),
        );

        let sample = TrainingSample::from_link_record(&link, Some(&event)).unwrap();
        let serialized = sample.canonical_serialize();
        assert_eq!(serialized.len(), TRAINING_SAMPLE_SIZE);

        let deserialized = TrainingSample::canonical_deserialize(&serialized).unwrap();
        let deserialized_serialized = deserialized.canonical_serialize();
        assert_eq!(deserialized_serialized, serialized);
        let outcome_capture_tick = deserialized.outcome_capture_tick;
        assert_eq!(outcome_capture_tick, 5003);
    }

    #[test]
    fn training_sample_rejects_invalid_schema_version() {
        let link = TransitionLinkRecord {
            schema_version: 99,
            session_id: [1u8; 16],
            episode_id: 42,
            round_number: 7,
            capture_tick: 1000,
            player_id: 3,
            executed_turn: 1,
            pre_action_tick: 999,
            post_action_tick: 1001,
            pre_obs_digest: 0xdeadbeefcafebabe,
            post_obs_digest: 0xfeedface12345678,
            outcome_digest: 0,
            terminal: TransitionLinkTerminal::Unknown as u8,
            truncated: 0,
            verified: 0,
            has_outcome: 0,
            ..TransitionLinkRecord::default()
        };

        assert!(TrainingSample::from_link_record(&link, None).is_none());
    }

    #[test]
    fn training_sample_rejects_zero_session_id() {
        let link = TransitionLinkRecord {
            schema_version: 2,
            session_id: [0u8; 16],
            episode_id: 42,
            round_number: 7,
            capture_tick: 1000,
            player_id: 3,
            executed_turn: 1,
            pre_action_tick: 999,
            post_action_tick: 1001,
            pre_obs_digest: 0xdeadbeefcafebabe,
            post_obs_digest: 0xfeedface12345678,
            outcome_digest: 0,
            terminal: TransitionLinkTerminal::Unknown as u8,
            truncated: 0,
            verified: 0,
            has_outcome: 0,
            ..TransitionLinkRecord::default()
        };

        assert!(TrainingSample::from_link_record(&link, None).is_none());
    }

    #[test]
    fn training_sample_rejects_unknown_executed_turn() {
        let link = TransitionLinkRecord {
            schema_version: 2,
            session_id: [1u8; 16],
            episode_id: 42,
            round_number: 7,
            capture_tick: 1000,
            player_id: 3,
            executed_turn: i32::MIN,
            pre_action_tick: 999,
            post_action_tick: 1001,
            pre_obs_digest: 0xdeadbeefcafebabe,
            post_obs_digest: 0xfeedface12345678,
            outcome_digest: 0,
            terminal: TransitionLinkTerminal::Unknown as u8,
            truncated: 0,
            verified: 0,
            has_outcome: 0,
            ..TransitionLinkRecord::default()
        };

        assert!(TrainingSample::from_link_record(&link, None).is_none());
    }

    #[test]
    fn training_sample_rejects_missing_observation_digest() {
        let link = TransitionLinkRecord {
            schema_version: 2,
            session_id: [1u8; 16],
            episode_id: 42,
            round_number: 7,
            capture_tick: 1000,
            player_id: 3,
            executed_turn: 1,
            pre_action_tick: 999,
            post_action_tick: 1001,
            pre_obs_digest: 0,
            post_obs_digest: 0xfeedface12345678,
            outcome_digest: 0,
            terminal: TransitionLinkTerminal::Unknown as u8,
            truncated: 0,
            verified: 0,
            has_outcome: 0,
            ..TransitionLinkRecord::default()
        };

        assert!(TrainingSample::from_link_record(&link, None).is_none());
    }

    #[test]
    fn link_digest_is_deterministic() {
        let link = TransitionLinkRecord {
            schema_version: 2,
            session_id: [7u8; 16],
            episode_id: 42,
            round_number: 7,
            capture_tick: 1000,
            player_id: 3,
            executed_turn: 1,
            pre_action_tick: 999,
            post_action_tick: 1001,
            pre_obs_digest: 0xdeadbeefcafebabe,
            post_obs_digest: 0xfeedface12345678,
            outcome_digest: 0xcafebabecafe1234,
            terminal: TransitionLinkTerminal::NotTerminal as u8,
            truncated: 0,
            verified: 0,
            has_outcome: 0,
            ..TransitionLinkRecord::default()
        };

        let sample1 = TrainingSample::from_link_record(&link, None).unwrap();
        let sample2 = TrainingSample::from_link_record(&link, None).unwrap();
        assert_eq!(sample1.link_digest, sample2.link_digest);
    }

    #[test]
    fn link_digest_changes_with_content() {
        let link1 = TransitionLinkRecord {
            schema_version: 2,
            session_id: [1u8; 16],
            episode_id: 42,
            round_number: 7,
            capture_tick: 1000,
            player_id: 3,
            executed_turn: 1,
            pre_action_tick: 999,
            post_action_tick: 1001,
            pre_obs_digest: 0xdeadbeefcafebabe,
            post_obs_digest: 0xfeedface12345678,
            outcome_digest: 0xcafebabecafe1234,
            terminal: TransitionLinkTerminal::NotTerminal as u8,
            truncated: 0,
            verified: 0,
            has_outcome: 0,
            ..TransitionLinkRecord::default()
        };

        let mut link2 = link1;
        link2.executed_turn = -1;

        let sample1 = TrainingSample::from_link_record(&link1, None).unwrap();
        let sample2 = TrainingSample::from_link_record(&link2, None).unwrap();
        assert_ne!(sample1.link_digest, sample2.link_digest);
    }
}
