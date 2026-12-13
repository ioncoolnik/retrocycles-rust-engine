//! Crash-safe output (Stage 6).
//!
//! Implements the approved safe-output workflow:
//!   - Write incomplete output to a `.partial` path
//!   - Flush and synchronize data where supported
//!   - Validate completed chunks before finalization
//!   - Write the final manifest only when all required outputs are valid
//!   - Atomically rename completed output into its final destination
//!   - Never present an incomplete dataset as complete
//!   - Detect interrupted construction
//!   - Recover or safely reject partial output
//!   - Prevent accidental overwriting of an existing valid dataset

use crate::dataset::chunk::ChunkHeader;
use crate::dataset::serialize::FrameHeader;
use sha2::Digest;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// A dataset row returned by the shared validation/inspection pipeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatasetSampleInspection {
    pub ordinal: u64,
    pub chunk_file: String,
    pub session_id: [u8; 16],
    pub episode_id: u64,
    pub round_number: u32,
    pub transition_capture_tick: u64,
    pub player_id: u32,
    pub source_transition_schema_version: u32,
    pub executed_turn: i32,
    pub terminal: u8,
    pub outcome_event_type: u8,
    pub outcome_event_source: u8,
    pub verification: crate::dataset::record::VerificationState,
    pub verification_issue: Option<String>,
}

/// Successful, complete dataset inspection. Legacy samples are reported as
/// UNVERIFIABLE and are never returned by the training validator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatasetInspection {
    pub frame_format_version: u32,
    pub sample_schema_version: u32,
    pub manifest_digest: String,
    pub total_chunks: u64,
    pub total_bytes: u64,
    pub rejected_source_records: u64,
    pub is_leaky: bool,
    pub samples: Vec<DatasetSampleInspection>,
}

fn validate_persisted_split_isolation(
    samples: &[DatasetSampleInspection],
    train: u64,
    validation: u64,
) -> io::Result<()> {
    let mut split_by_session = std::collections::HashMap::new();
    for (index, sample) in samples.iter().enumerate() {
        let index = index as u64;
        let split = if index < train {
            0u8
        } else if index < train + validation {
            1
        } else {
            2
        };
        if split_by_session
            .insert(sample.session_id, split)
            .is_some_and(|previous| previous != split)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "session appears in multiple persisted dataset splits",
            ));
        }
    }
    Ok(())
}

fn validate_chunk_payload(data: &[u8]) -> io::Result<ChunkHeader> {
    use crate::dataset::record::{TRAINING_SAMPLE_SIZE, TrainingSample};
    use crate::dataset::serialize::FRAME_HEADER_SIZE;
    if data.len() < ChunkHeader::CHUNK_HEADER_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "truncated dataset chunk header",
        ));
    }
    let header = ChunkHeader::decode(&data[..ChunkHeader::CHUNK_HEADER_SIZE])?;
    if data.len()
        > ChunkHeader::CHUNK_HEADER_SIZE + crate::dataset::record::MAX_PAYLOAD_LEN as usize
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "dataset chunk exceeds payload limit",
        ));
    }
    if header.record_count == 0 || header.gap_before > 1 || header.reserved != [0; 7] {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid or empty dataset chunk header",
        ));
    }
    let mut offset = ChunkHeader::CHUNK_HEADER_SIZE;
    let mut first = None;
    let mut last = None;
    let mut identities = std::collections::HashSet::new();
    for _ in 0..header.record_count {
        let frame_end = offset
            .checked_add(FRAME_HEADER_SIZE)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "frame offset overflow"))?;
        if frame_end > data.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "truncated dataset frame header",
            ));
        }
        let frame = FrameHeader::decode(&data[offset..frame_end])?;
        if frame.flags != 0 || frame.payload_len as usize != TRAINING_SAMPLE_SIZE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid dataset frame flags or length",
            ));
        }
        let end = frame_end
            .checked_add(frame.payload_len as usize)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "frame length overflow"))?;
        if end > data.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "truncated dataset frame payload",
            ));
        }
        let sample = TrainingSample::canonical_deserialize(&data[frame_end..end])?;
        if sample.has_outcome != 1 || sample.verified != 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "sample lacks verified outcome",
            ));
        }
        if sample.truncated != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "truncated sample is not eligible for dataset validation",
            ));
        }
        let key = (
            sample.session_id,
            sample.episode_id,
            sample.round_number,
            sample.capture_tick,
            sample.player_id,
        );
        if !identities.insert(key) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate dataset sample identity",
            ));
        }
        first = Some(first.map_or(sample.capture_tick, |tick: u64| {
            tick.min(sample.capture_tick)
        }));
        last = Some(last.map_or(sample.capture_tick, |tick: u64| {
            tick.max(sample.capture_tick)
        }));
        offset = end;
    }
    if offset != data.len() || first != Some(header.first_tick) || last != Some(header.last_tick) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "dataset chunk trailing bytes or tick range mismatch",
        ));
    }
    Ok(header)
}

/// Independently validates a finalized DATASETv2 directory and its manifest.
pub fn validate_dataset(directory: &Path) -> io::Result<()> {
    validate_dataset_internal(directory, false).map(|_| ())
}

/// Independently validates a dataset and returns per-sample verification status.
/// This is an inspection path, not training authorization: schema 1 rows remain
/// UNVERIFIABLE because their original outcome event tick is absent.
pub fn inspect_dataset(directory: &Path) -> io::Result<DatasetInspection> {
    validate_dataset_internal(directory, true)
}

fn validate_dataset_internal(
    directory: &Path,
    allow_unverifiable_legacy: bool,
) -> io::Result<DatasetInspection> {
    use crate::dataset::chunk::ChunkHeader;
    use crate::dataset::manifest::compute_chunk_sha256;
    use crate::dataset::record::{TRAINING_SAMPLE_SIZE, TrainingSample};
    use crate::dataset::serialize::{FRAME_HEADER_SIZE, FrameHeader};
    let manifest_path = directory.join("dataset-manifest-v2.txt");
    let text = std::fs::read_to_string(&manifest_path)?;
    if !text.ends_with('\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "manifest is not canonically terminated",
        ));
    }
    let mut fields = std::collections::HashMap::new();
    for line in text.lines().filter(|line| !line.starts_with("chunk:")) {
        let (key, value) = line.split_once('=').ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "malformed manifest field")
        })?;
        if fields.insert(key, value).is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate manifest field",
            ));
        }
    }
    const REQUIRED_FIELDS: &[&str] = &[
        "frame_format_version",
        "sample_schema_version",
        "format_version",
        "generation_version",
        "schema_version",
        "source_directory",
        "output_directory",
        "timestamp",
        "is_leaky",
        "split_min_sessions",
        "split_train_ratio_bits",
        "split_validation_ratio_bits",
        "split_test_ratio_bits",
        "split_allow_leaky",
        "split_seed",
        "eligible_count",
        "rejected_count",
        "total_source_records",
        "total_samples",
        "train_count",
        "validation_count",
        "test_count",
        "total_chunks",
        "total_bytes",
        "manifest_digest",
        "source_sessions",
        "rejection_reasons",
        "chunk_integrity_count",
    ];
    if fields.len() != REQUIRED_FIELDS.len()
        || REQUIRED_FIELDS.iter().any(|key| !fields.contains_key(key))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "manifest field set is incomplete or unsupported",
        ));
    }
    let lines: Vec<_> = text.lines().collect();
    if lines.len() < REQUIRED_FIELDS.len()
        || REQUIRED_FIELDS
            .iter()
            .enumerate()
            .any(|(index, key)| !lines[index].starts_with(&format!("{key}=")))
        || lines[REQUIRED_FIELDS.len()..]
            .iter()
            .any(|line| !line.starts_with("chunk:"))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "manifest is not in canonical field order",
        ));
    }
    let expected_digest = fields
        .get("manifest_digest")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "manifest digest missing"))?;
    let mut canonical = text.clone();
    canonical = canonical
        .lines()
        .map(|line| {
            if line.starts_with("timestamp=") {
                "timestamp=".to_string()
            } else if line.starts_with("manifest_digest=") {
                "manifest_digest=".to_string() + &"0".repeat(64)
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let actual_digest = sha2::Sha256::digest(canonical.as_bytes());
    let actual_hex = actual_digest
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    if expected_digest.len() != 64 || actual_hex != *expected_digest {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "manifest digest mismatch",
        ));
    }
    for (key, expected) in [
        ("frame_format_version", "2"),
        ("format_version", "2"),
        ("generation_version", "2"),
        ("schema_version", "2"),
    ] {
        if fields.get(key).copied() != Some(expected) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unsupported or missing {key}"),
            ));
        }
    }
    let sample_schema = fields["sample_schema_version"]
        .parse::<u32>()
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "malformed sample_schema_version",
            )
        })?;
    match sample_schema {
        1 if allow_unverifiable_legacy => {}
        1 => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "legacy schema 1 is inspectable but UNVERIFIABLE and cannot enter verified training",
            ));
        }
        2 => {}
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unsupported sample_schema_version",
            ));
        }
    }
    let min_sessions = fields["split_min_sessions"]
        .parse::<u64>()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid split_min_sessions"))?;
    fields["split_seed"]
        .parse::<u64>()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid split_seed"))?;
    let mut ratio_total = 0.0f64;
    for key in [
        "split_train_ratio_bits",
        "split_validation_ratio_bits",
        "split_test_ratio_bits",
    ] {
        let bits = fields[key]
            .parse::<u64>()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, format!("invalid {key}")))?;
        let ratio = f64::from_bits(bits);
        if !ratio.is_finite() || !(0.0..=1.0).contains(&ratio) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid {key} value"),
            ));
        }
        ratio_total += ratio;
    }
    if min_sessions == 0
        || (ratio_total - 1.0).abs() > f64::EPSILON
        || !matches!(fields["split_allow_leaky"], "true" | "false")
        || fields["is_leaky"] != fields["split_allow_leaky"]
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid split configuration",
        ));
    }
    let total_chunks: u64 = fields
        .get("total_chunks")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "manifest chunk count missing"))?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid chunk count"))?;
    let total_bytes: u64 = fields
        .get("total_bytes")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "manifest byte count missing"))?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid byte count"))?;
    let rows: Vec<Vec<&str>> = text
        .lines()
        .filter(|l| l.starts_with("chunk:"))
        .map(|l| l.split(':').collect())
        .collect();
    let integrity_count: u64 = fields
        .get("chunk_integrity_count")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "chunk integrity count missing"))?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid chunk integrity count"))?;
    if rows.len() as u64 != integrity_count {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "chunk integrity count mismatch",
        ));
    }
    if rows.len() as u64 != total_chunks {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "manifest chunk count mismatch",
        ));
    }
    let mut seen = std::collections::HashSet::new();
    let mut seen_samples = std::collections::HashSet::new();
    let mut inspected_samples = Vec::new();
    let mut bytes = 0u64;
    let mut records = 0u64;
    for (chunk_index, row) in rows.into_iter().enumerate() {
        let expected_name = format!("chunk-{chunk_index:04}.ds4v");
        if row.len() != 6 || row[1] != expected_name || !seen.insert(row[1]) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "malformed or duplicate chunk entry",
            ));
        }
        let path = directory.join(row[1]);
        if path.parent() != Some(directory) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "chunk path escapes dataset directory",
            ));
        }
        let file_size = std::fs::metadata(&path)?.len();
        if file_size
            > (ChunkHeader::CHUNK_HEADER_SIZE + crate::dataset::record::MAX_PAYLOAD_LEN as usize)
                as u64
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "dataset chunk exceeds payload limit",
            ));
        }
        let data = std::fs::read(&path)?;
        bytes = bytes
            .checked_add(data.len() as u64)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "byte count overflow"))?;
        if data.len() < ChunkHeader::CHUNK_HEADER_SIZE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "truncated dataset chunk",
            ));
        }
        let h = ChunkHeader::decode(&data[..ChunkHeader::CHUNK_HEADER_SIZE])?;
        if h.record_count == 0 || h.gap_before > 1 || h.reserved != [0; 7] {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid or empty dataset chunk header",
            ));
        }
        let count = h.record_count as usize;
        let mut off = ChunkHeader::CHUNK_HEADER_SIZE;
        let mut actual_first: Option<u64> = None;
        let mut actual_last: Option<u64> = None;
        for _ in 0..count {
            if off + FRAME_HEADER_SIZE > data.len() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "truncated sample frame",
                ));
            }
            let fh = FrameHeader::decode(&data[off..off + FRAME_HEADER_SIZE])?;
            if fh.flags != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unsupported sample frame flags",
                ));
            }
            let end = off
                .checked_add(FRAME_HEADER_SIZE)
                .and_then(|x| x.checked_add(fh.payload_len as usize))
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "frame length overflow")
                })?;
            let expected_sample_size = match sample_schema {
                1 => crate::dataset::record::LEGACY_TRAINING_SAMPLE_SIZE,
                2 => TRAINING_SAMPLE_SIZE,
                _ => unreachable!("sample schema was checked before reading chunks"),
            };
            if fh.payload_len as usize != expected_sample_size || end > data.len() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid sample frame length",
                ));
            }
            let payload = &data[off + FRAME_HEADER_SIZE..end];
            let (
                session_id,
                episode_id,
                round_number,
                capture_tick,
                player_id,
                source_transition_schema_version,
                executed_turn,
                terminal,
                outcome_event_type,
                outcome_event_source,
                verification,
                verification_issue,
            ) = match sample_schema {
                1 => {
                    let legacy = crate::dataset::record::inspect_legacy_sample(payload)?;
                    if !allow_unverifiable_legacy {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "legacy schema 1 is inspectable but cannot enter verified training",
                        ));
                    }
                    (
                        legacy.session_id,
                        legacy.episode_id,
                        legacy.round_number,
                        legacy.transition_capture_tick,
                        legacy.player_id,
                        legacy.source_transition_schema_version,
                        legacy.executed_turn,
                        payload[92],
                        payload[96],
                        payload[97],
                        legacy.verification,
                        legacy.verification_issue,
                    )
                }
                2 => {
                    let current = TrainingSample::inspect_canonical(payload)?;
                    if !allow_unverifiable_legacy
                        && !current.verification.has_valid_content_integrity()
                    {
                        let message = current.verification_issue.clone().unwrap_or_else(|| {
                            "current sample content integrity is not VERIFIED".to_string()
                        });
                        return Err(io::Error::new(io::ErrorKind::InvalidData, message));
                    }
                    (
                        current.sample.session_id,
                        current.sample.episode_id,
                        current.sample.round_number,
                        current.sample.capture_tick,
                        current.sample.player_id,
                        current.sample.schema_version,
                        current.sample.executed_turn,
                        current.sample.terminal,
                        current.sample.outcome_event_type,
                        current.sample.outcome_event_source,
                        current.verification,
                        current.verification_issue,
                    )
                }
                _ => unreachable!("sample schema was checked before reading chunks"),
            };
            actual_first = Some(actual_first.map_or(capture_tick, |tick| tick.min(capture_tick)));
            actual_last = Some(actual_last.map_or(capture_tick, |tick| tick.max(capture_tick)));
            let identity = (
                session_id,
                episode_id,
                round_number,
                capture_tick,
                player_id,
            );
            if !seen_samples.insert(identity) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "duplicate sample identity",
                ));
            }
            inspected_samples.push(DatasetSampleInspection {
                ordinal: records,
                chunk_file: row[1].to_string(),
                session_id,
                episode_id,
                round_number,
                transition_capture_tick: capture_tick,
                player_id,
                source_transition_schema_version,
                executed_turn,
                terminal,
                outcome_event_type,
                outcome_event_source,
                verification,
                verification_issue,
            });
            records = records.checked_add(1).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "record count overflow")
            })?;
            off = end;
        }
        if off != data.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "chunk has trailing bytes",
            ));
        }
        let expected_count: u64 = row[2].parse().map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidData, "invalid manifest record count")
        })?;
        if expected_count == 0 || expected_count != count as u64 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "chunk record count mismatch",
            ));
        }
        let expected_first: u64 = row[3]
            .parse()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid first tick"))?;
        let expected_last: u64 = row[4]
            .parse()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid last tick"))?;
        if (expected_first, expected_last) != (h.first_tick, h.last_tick) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "chunk tick range mismatch",
            ));
        }
        if (actual_first, actual_last) != (Some(h.first_tick), Some(h.last_tick)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "chunk header tick range does not match samples",
            ));
        }
        let expected_hash = row[5];
        let actual_hash = compute_chunk_sha256(&data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        if actual_hash != expected_hash {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "chunk checksum mismatch",
            ));
        }
    }
    if bytes != total_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "manifest total_bytes mismatch",
        ));
    }
    let manifest_records: u64 = fields
        .get("total_samples")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "sample count missing"))?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid sample count"))?;
    if records != manifest_records {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "manifest sample count mismatch",
        ));
    }
    let train: u64 = fields
        .get("train_count")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "train count missing"))?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid train count"))?;
    let validation: u64 = fields
        .get("validation_count")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "validation count missing"))?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid validation count"))?;
    let test: u64 = fields
        .get("test_count")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "test count missing"))?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid test count"))?;
    let eligible: u64 = fields
        .get("eligible_count")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "eligible count missing"))?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid eligible count"))?;
    if train
        .checked_add(validation)
        .and_then(|n| n.checked_add(test))
        != Some(records)
        || eligible > records
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "manifest split/sample totals mismatch",
        ));
    }
    // The current writer emits train, validation, then test rows. The three
    // manifest counts therefore define persisted split boundaries. Check the
    // file contents independently, rather than trusting the writer's split.
    if fields["is_leaky"] == "false" {
        validate_persisted_split_isolation(&inspected_samples, train, validation)?;
    }
    let rejected: u64 = fields
        .get("rejected_count")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "rejected count missing"))?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid rejected count"))?;
    let (rejection_total, _rejection_names) = fields
        .get("rejection_reasons")
        .copied()
        .unwrap_or("")
        .split(',')
        .filter(|part| !part.is_empty())
        .try_fold(
            (0u64, std::collections::HashSet::new()),
            |(sum, mut names), part| {
                let (name, count) = part.rsplit_once(':').ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "invalid rejection histogram")
                })?;
                if name.is_empty() || name == "Eligible" || !names.insert(name) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "invalid or duplicate rejection reason",
                    ));
                }
                if ![
                    "NoVerifiedOutcome",
                    "Truncated",
                    "InvalidSchemaVersion",
                    "InvalidTickRange",
                    "InvalidSessionId",
                    "InvalidPlayerId",
                    "InvalidExecutedTurn",
                    "MissingObservationDigest",
                    "InvalidTerminal",
                    "MissingOutcomeEvent",
                    "AmbiguousOutcome",
                    "InvalidOutcomeEventType",
                    "UnverifiedTransition",
                    "InvalidSampleIntegrity",
                    "MissingIndependentCausalEvidence",
                ]
                .contains(&name)
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unknown rejection reason",
                    ));
                }
                let count = count.parse::<u64>().map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "invalid rejection count")
                })?;
                Ok::<_, io::Error>((
                    sum.checked_add(count).ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidData, "rejection count overflow")
                    })?,
                    names,
                ))
            },
        )?;
    if rejection_total != rejected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "rejection histogram mismatch",
        ));
    }
    let source_records: u64 = fields
        .get("total_source_records")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "source record count missing"))?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid source record count"))?;
    if eligible
        .checked_add(rejected)
        .filter(|total| *total <= source_records)
        .is_none()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "eligible/rejected source counts do not reconcile",
        ));
    }
    let manifest_sessions: std::collections::HashSet<&str> = fields["source_sessions"]
        .split(',')
        .filter(|session| !session.is_empty())
        .collect();
    if manifest_sessions.len()
        != fields["source_sessions"]
            .split(',')
            .filter(|s| !s.is_empty())
            .count()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "duplicate source session in manifest",
        ));
    }
    let actual_sessions: std::collections::HashSet<String> = seen_samples
        .iter()
        .map(|key| key.0.iter().map(|byte| format!("{byte:02x}")).collect())
        .collect();
    if manifest_sessions != actual_sessions.iter().map(String::as_str).collect() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "manifest source sessions do not match samples",
        ));
    }
    if std::fs::read_dir(directory)?.any(|entry| {
        entry
            .as_ref()
            .is_ok_and(|e| e.path().extension().is_some_and(|ext| ext == "partial"))
    }) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "partial dataset file present",
        ));
    }
    let actual_chunks: std::collections::HashSet<String> = std::fs::read_dir(directory)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?
        .into_iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "ds4v"))
        .filter_map(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .collect();
    if actual_chunks != seen.into_iter().map(str::to_owned).collect() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "missing or unreferenced dataset chunk",
        ));
    }
    Ok(DatasetInspection {
        frame_format_version: 2,
        sample_schema_version: sample_schema,
        manifest_digest: (*expected_digest).to_string(),
        total_chunks,
        total_bytes,
        rejected_source_records: rejected,
        is_leaky: fields["is_leaky"] == "true",
        samples: inspected_samples,
    })
}

/// Status of a dataset output directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DatasetStatus {
    /// Output is complete and valid.
    Complete,
    /// Output is incomplete (interrupted write).
    Incomplete,
    /// Output is corrupt (checksum mismatch, truncated chunks).
    Corrupt,
    /// Output does not exist.
    Missing,
}

/// Crash-safe dataset output manager.
///
/// Coordinates writing chunks to `.partial` files and atomically
/// renaming them to their final names. Validates all chunks before
/// finalization.
pub struct CrashSafeOutput {
    directory: PathBuf,
    chunk_paths: Vec<PathBuf>,
    total_records: u64,
    total_bytes: u64,
}

impl CrashSafeOutput {
    /// Creates a new crash-safe output manager for the given directory.
    pub fn new(directory: PathBuf) -> io::Result<Self> {
        std::fs::create_dir_all(&directory)?;
        Ok(Self {
            directory,
            chunk_paths: Vec::new(),
            total_records: 0,
            total_bytes: 0,
        })
    }

    /// Checks the status of an existing dataset output directory.
    pub fn check_status(directory: &Path) -> io::Result<DatasetStatus> {
        if !directory.exists() || !directory.is_dir() {
            return Ok(DatasetStatus::Missing);
        }

        let entries: Vec<_> = fs::read_dir(directory)?.collect::<io::Result<Vec<_>>>()?;

        // Check for .partial files (incomplete write)
        let has_partial = entries
            .iter()
            .any(|e| e.path().extension().is_some_and(|ext| ext == "partial"));
        if has_partial {
            return Ok(DatasetStatus::Incomplete);
        }

        let manifest = directory.join("dataset-manifest-v2.txt");
        if manifest.is_file() {
            return Ok(if validate_dataset(directory).is_ok() {
                DatasetStatus::Complete
            } else {
                DatasetStatus::Corrupt
            });
        }
        let chunk_files: Vec<_> = entries
            .iter()
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "ds4v"))
            .collect();
        if chunk_files.is_empty() {
            return Ok(DatasetStatus::Missing);
        }
        for entry in chunk_files {
            let data = fs::read(entry.path())?;
            if validate_chunk_payload(&data).is_err() {
                return Ok(DatasetStatus::Corrupt);
            }
        }
        Ok(DatasetStatus::Incomplete)
    }

    /// Writes a chunk atomically using .partial + rename.
    pub fn write_chunk_atomic(&mut self, chunk_index: u64, data: &[u8]) -> io::Result<()> {
        let chunk_name = format!("chunk-{:04}.ds4v", chunk_index);
        let chunk_path = self.directory.join(&chunk_name);
        let partial_path = self.directory.join(format!("{}.partial", chunk_name));

        let header = validate_chunk_payload(data)?;

        if chunk_path.exists() || partial_path.exists() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "chunk destination already exists",
            ));
        }

        // Write to .partial first
        {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(&partial_path)?;
            file.write_all(data)?;
            file.sync_all()?;
        }

        // Atomic rename
        std::fs::rename(&partial_path, &chunk_path)?;

        self.chunk_paths.push(chunk_path);
        self.total_records += u64::from(header.record_count);
        self.total_bytes += data.len() as u64;

        Ok(())
    }

    /// Validates all written chunks before finalization.
    pub fn validate_all_chunks(&self) -> io::Result<()> {
        if self.chunk_paths.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "no finalized chunks to validate",
            ));
        }
        for path in &self.chunk_paths {
            let data = fs::read(path)?;
            validate_chunk_payload(&data)?;
        }
        Ok(())
    }

    /// Recovers from an interrupted write by removing .partial files.
    pub fn recover_interrupted(directory: &Path) -> io::Result<Vec<PathBuf>> {
        let mut removed = Vec::new();
        if !directory.exists() {
            return Ok(removed);
        }

        let entries: Vec<_> = fs::read_dir(directory)
            .map_err(|e| io::Error::other(e.to_string()))?
            .filter_map(|e| e.ok())
            .collect();

        for entry in entries {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "partial") {
                fs::remove_file(&path).map_err(|e| io::Error::other(e.to_string()))?;
                removed.push(path);
            }
        }

        Ok(removed)
    }

    /// Returns the list of written chunk paths.
    pub fn chunk_paths(&self) -> &[PathBuf] {
        &self.chunk_paths
    }

    /// Returns total bytes written.
    pub fn total_bytes(&self) -> u64 {
        self.total_bytes
    }
}

use std::fs;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::chunk::ChunkHeader;
    use crate::dataset::record::TrainingSample;
    use crate::dataset::serialize::FrameHeader;
    use crate::outcome_record::{OutcomeEvent, OutcomeEventSource, OutcomeEventType};
    use crate::transition_link_record::TransitionLinkRecord;
    use crate::transition_link_record::TransitionLinkTerminal;
    use std::fs;
    use tempfile::TempDir;

    fn make_sample(tick: u64) -> TrainingSample {
        let mut link = TransitionLinkRecord {
            schema_version: 2,
            session_id: [1u8; 16],
            episode_id: 42,
            round_number: 7,
            capture_tick: tick,
            player_id: 3,
            executed_turn: 1,
            pre_action_tick: tick - 1,
            post_action_tick: tick + 1,
            pre_obs_digest: 0xdeadbeefcafebabe,
            post_obs_digest: 0xfeedface12345678,
            outcome_digest: 0xcafebabecafe1234,
            terminal: TransitionLinkTerminal::NotTerminal as u8,
            truncated: 0,
            verified: 1,
            has_outcome: 1,
            ..TransitionLinkRecord::default()
        };

        let event = OutcomeEvent {
            session_id: link.session_id,
            episode_id: link.episode_id,
            round_number: link.round_number,
            capture_tick: tick,
            player_id: link.player_id,
            event_type: OutcomeEventType::Elimination as u8,
            event_source: OutcomeEventSource::ObservedDeathCall as u8,
            validity_flags: 1,
            ..OutcomeEvent::default()
        };
        link.outcome_digest = crate::transition_link_record::digest(
            &crate::outcome_record::canonical_serialize_outcome_event(&event),
        );
        TrainingSample::from_link_record(&link, Some(&event)).unwrap()
    }

    #[test]
    fn persisted_split_boundaries_reject_cross_split_session() {
        let row = |ordinal, session_id| DatasetSampleInspection {
            ordinal,
            chunk_file: "chunk-0000.ds4v".into(),
            session_id,
            episode_id: 1,
            round_number: 1,
            transition_capture_tick: ordinal,
            player_id: 1,
            source_transition_schema_version: 2,
            executed_turn: 0,
            terminal: 0,
            outcome_event_type: 0,
            outcome_event_source: 0,
            verification: crate::dataset::record::VerificationState::Verified,
            verification_issue: None,
        };
        let valid = [row(0, [1; 16]), row(1, [2; 16]), row(2, [3; 16])];
        validate_persisted_split_isolation(&valid, 1, 1).unwrap();
        let leaked = [row(0, [1; 16]), row(1, [2; 16]), row(2, [1; 16])];
        let error = validate_persisted_split_isolation(&leaked, 1, 1).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(
            error
                .to_string()
                .contains("multiple persisted dataset splits")
        );
    }

    #[test]
    fn independent_file_inspection_rejects_cross_split_session() {
        use crate::dataset::manifest::{
            ChunkIntegrity, compute_chunk_sha256, compute_manifest_digest, generate_manifest,
            serialize_manifest,
        };
        use crate::dataset::splitter::{
            SessionMembership, SplitAssignment, SplitConfig, SplitResult,
        };
        use crate::dataset::writer::DatasetWriter;

        let directory = TempDir::new().unwrap();
        let first = make_sample(100);
        let second = make_sample(101);
        let mut writer = DatasetWriter::new(directory.path().to_path_buf()).unwrap();
        writer.write_sample(&first).unwrap();
        writer.write_sample(&second).unwrap();
        let stats = writer.finalize().unwrap();
        let data = fs::read(directory.path().join("chunk-0000.ds4v")).unwrap();
        let split = SplitResult {
            train_samples: vec![first],
            validation_samples: vec![second],
            test_samples: Vec::new(),
            session_memberships: vec![SessionMembership {
                session_id: "01".repeat(16),
                session_hex: [1; 16],
                sample_count: 2,
                split: SplitAssignment::Train,
            }],
            config: SplitConfig::default(),
            is_leaky: false,
        };
        let mut manifest = generate_manifest(
            &split,
            "source",
            "output",
            vec![ChunkIntegrity {
                file_name: "chunk-0000.ds4v".into(),
                record_count: 2,
                first_tick: 100,
                last_tick: 101,
                sha256: compute_chunk_sha256(&data),
            }],
            Some(&stats),
        );
        manifest.total_bytes = data.len() as u64;
        manifest.manifest_digest = compute_manifest_digest(&manifest);
        fs::write(
            directory.path().join("dataset-manifest-v2.txt"),
            serialize_manifest(&manifest),
        )
        .unwrap();
        let error = inspect_dataset(directory.path()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(
            error
                .to_string()
                .contains("multiple persisted dataset splits")
        );
    }

    fn valid_chunk(tick: u64) -> Vec<u8> {
        let sample = make_sample(tick);
        let mut bytes = ChunkHeader::new(1, tick, tick, false).encode().to_vec();
        bytes.extend_from_slice(
            &FrameHeader::new(0, crate::dataset::record::TRAINING_SAMPLE_SIZE as u32).encode(),
        );
        bytes.extend_from_slice(&sample.canonical_serialize());
        bytes
    }

    fn write_versioned_dataset(directory: &Path, sample_schema_version: u32) {
        use crate::dataset::manifest::{
            ChunkIntegrity, compute_chunk_sha256, compute_manifest_digest, generate_manifest,
            serialize_manifest,
        };
        use crate::dataset::splitter::{
            SessionMembership, SplitAssignment, SplitConfig, SplitResult,
        };
        let sample = make_sample(100);
        let payload = match sample_schema_version {
            1 => {
                let mut legacy = sample.canonical_serialize()
                    [..crate::dataset::record::LEGACY_TRAINING_SAMPLE_SIZE]
                    .to_vec();
                legacy[4..8].copy_from_slice(
                    &(crate::dataset::record::LEGACY_TRAINING_SAMPLE_SIZE as u32).to_le_bytes(),
                );
                legacy[120..152].fill(0);
                let mut hasher = sha2::Sha256::new();
                hasher.update(crate::dataset::record::LINK_DIGEST_DOMAIN_TAG);
                hasher.update(&legacy);
                legacy[120..152].copy_from_slice(&hasher.finalize());
                legacy
            }
            2 => sample.canonical_serialize().to_vec(),
            _ => panic!("unsupported fixture schema"),
        };
        let mut chunk = ChunkHeader::new(1, 100, 100, false).encode().to_vec();
        chunk.extend_from_slice(&FrameHeader::new(0, payload.len() as u32).encode());
        chunk.extend_from_slice(&payload);
        let chunk_name = "chunk-0000.ds4v";
        fs::write(directory.join(chunk_name), &chunk).unwrap();
        let session_id = [1u8; 16];
        let session_hex = session_id
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let split = SplitResult {
            train_samples: vec![sample],
            validation_samples: Vec::new(),
            test_samples: Vec::new(),
            session_memberships: vec![SessionMembership {
                session_id: session_hex,
                session_hex: session_id,
                sample_count: 1,
                split: SplitAssignment::Train,
            }],
            config: SplitConfig::default(),
            is_leaky: false,
        };
        let mut manifest = generate_manifest(
            &split,
            "source",
            "output",
            vec![ChunkIntegrity {
                file_name: chunk_name.to_string(),
                record_count: 1,
                first_tick: 100,
                last_tick: 100,
                sha256: compute_chunk_sha256(&chunk),
            }],
            Some(&crate::dataset::writer::DatasetWriterStats {
                total_records: 1,
                total_chunks: 1,
                total_bytes: chunk.len() as u64,
            }),
        );
        manifest.frame_format_version = 2;
        manifest.sample_schema_version = sample_schema_version;
        manifest.eligible_count = 1;
        manifest.total_source_records = 1;
        manifest.manifest_digest = compute_manifest_digest(&manifest);
        fs::write(
            directory.join("dataset-manifest-v2.txt"),
            serialize_manifest(&manifest),
        )
        .unwrap();
    }

    #[test]
    #[ignore = "synthetic offline Step 8D validation timing"]
    fn synthetic_validation_report_benchmark() {
        use crate::dataset::manifest::{
            ChunkIntegrity, compute_chunk_sha256, compute_manifest_digest, generate_manifest,
            serialize_manifest,
        };
        use crate::dataset::splitter::{
            SessionMembership, SplitAssignment, SplitConfig, SplitResult,
        };
        use crate::dataset::writer::DatasetWriter;

        const COUNT: u64 = 10_000;
        let dir = TempDir::new().unwrap();
        let samples: Vec<_> = (100..100 + COUNT).map(make_sample).collect();
        let mut writer = DatasetWriter::new(dir.path().to_path_buf()).unwrap();
        for sample in &samples {
            writer.write_sample(sample).unwrap();
        }
        let stats = writer.finalize().unwrap();
        let chunks: Vec<_> = (0..stats.total_chunks)
            .map(|index| {
                let file_name = format!("chunk-{index:04}.ds4v");
                let data = fs::read(dir.path().join(&file_name)).unwrap();
                let header = ChunkHeader::decode(&data[..ChunkHeader::CHUNK_HEADER_SIZE]).unwrap();
                ChunkIntegrity {
                    file_name,
                    record_count: header.record_count as u64,
                    first_tick: header.first_tick,
                    last_tick: header.last_tick,
                    sha256: compute_chunk_sha256(&data),
                }
            })
            .collect();
        let split = SplitResult {
            train_samples: samples,
            validation_samples: Vec::new(),
            test_samples: Vec::new(),
            session_memberships: vec![SessionMembership {
                session_id: "01".repeat(16),
                session_hex: [1; 16],
                sample_count: COUNT,
                split: SplitAssignment::Train,
            }],
            config: SplitConfig {
                min_sessions: 1,
                ..SplitConfig::default()
            },
            is_leaky: false,
        };
        let mut manifest =
            generate_manifest(&split, "synthetic", "synthetic", chunks, Some(&stats));
        manifest.manifest_digest = compute_manifest_digest(&manifest);
        fs::write(
            dir.path().join("dataset-manifest-v2.txt"),
            serialize_manifest(&manifest),
        )
        .unwrap();

        for trial in 1..=5 {
            let start = std::time::Instant::now();
            let report = crate::dataset::validation::ValidationReport::inspect(dir.path(), 101);
            let elapsed_us = start.elapsed().as_micros();
            assert!(report.passes_file_validation(), "{:?}", report.issues);
            assert_eq!(report.samples, COUNT);
            assert_eq!(report.chunks, stats.total_chunks);
            assert_eq!(report.bytes, stats.total_bytes);
            println!(
                "STEP8D_SYNTHETIC trial={trial} samples={COUNT} chunks={} bytes={} validate_report_us={elapsed_us}",
                stats.total_chunks, stats.total_bytes
            );
        }
    }

    fn rewrite_manifest_field(directory: &Path, key: &str, value: &str) {
        let manifest_path = directory.join("dataset-manifest-v2.txt");
        let original = fs::read_to_string(&manifest_path).unwrap();
        let mut lines = original
            .lines()
            .map(|line| {
                if line.starts_with(&format!("{key}=")) {
                    format!("{key}={value}")
                } else {
                    line.to_string()
                }
            })
            .collect::<Vec<_>>();
        let canonical = lines
            .iter()
            .map(|line| {
                if line.starts_with("timestamp=") {
                    "timestamp=".to_string()
                } else if line.starts_with("manifest_digest=") {
                    format!("manifest_digest={}", "0".repeat(64))
                } else {
                    line.clone()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let digest = sha2::Sha256::digest(canonical.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        for line in &mut lines {
            if line.starts_with("manifest_digest=") {
                *line = format!("manifest_digest={digest}");
            }
        }
        fs::write(manifest_path, lines.join("\n") + "\n").unwrap();
    }

    fn refresh_chunk_and_manifest_digests(directory: &Path) {
        use crate::dataset::manifest::compute_chunk_sha256;
        let chunk_path = directory.join("chunk-0000.ds4v");
        let digest = compute_chunk_sha256(&fs::read(&chunk_path).unwrap())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let manifest_path = directory.join("dataset-manifest-v2.txt");
        let manifest = fs::read_to_string(&manifest_path).unwrap();
        let mut lines = manifest.lines().map(str::to_owned).collect::<Vec<_>>();
        for line in &mut lines {
            if line.starts_with("chunk:chunk-0000.ds4v:") {
                let mut fields = line.split(':').map(str::to_owned).collect::<Vec<_>>();
                fields[5] = digest.clone();
                *line = fields.join(":");
            }
        }
        let canonical = lines
            .iter()
            .map(|line| {
                if line.starts_with("timestamp=") {
                    "timestamp=".to_string()
                } else if line.starts_with("manifest_digest=") {
                    format!("manifest_digest={}", "0".repeat(64))
                } else {
                    line.clone()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let manifest_digest = sha2::Sha256::digest(canonical.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        for line in &mut lines {
            if line.starts_with("manifest_digest=") {
                *line = format!("manifest_digest={manifest_digest}");
            }
        }
        fs::write(manifest_path, lines.join("\n") + "\n").unwrap();
    }

    #[test]
    fn check_status_missing_directory() {
        let dir = TempDir::new().unwrap();
        let nonexistent = dir.path().join("nonexistent");
        let status = CrashSafeOutput::check_status(&nonexistent).unwrap();
        assert_eq!(status, DatasetStatus::Missing);
    }

    #[test]
    fn check_status_empty_directory() {
        let dir = TempDir::new().unwrap();
        let status = CrashSafeOutput::check_status(dir.path()).unwrap();
        assert_eq!(status, DatasetStatus::Missing);
    }

    #[test]
    fn check_status_partial_file() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("chunk-0000.partial"), b"partial data").unwrap();
        let status = CrashSafeOutput::check_status(dir.path()).unwrap();
        assert_eq!(status, DatasetStatus::Incomplete);
    }

    #[test]
    fn check_status_requires_manifest_even_for_valid_chunk() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("chunk-0000.ds4v"), valid_chunk(100)).unwrap();
        let status = CrashSafeOutput::check_status(dir.path()).unwrap();
        assert_eq!(status, DatasetStatus::Incomplete);
    }

    #[test]
    fn check_status_corrupt_chunk() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("chunk-0000.ds4v"), b"corrupt").unwrap();
        let status = CrashSafeOutput::check_status(dir.path()).unwrap();
        assert_eq!(status, DatasetStatus::Corrupt);
    }

    #[test]
    fn recover_interrupted_removes_partials() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("chunk-0000.partial"), b"partial").unwrap();
        fs::write(dir.path().join("chunk-0001.partial"), b"partial").unwrap();

        let removed = CrashSafeOutput::recover_interrupted(dir.path()).unwrap();
        assert_eq!(removed.len(), 2);

        // Verify they're gone
        assert!(!dir.path().join("chunk-0000.partial").exists());
        assert!(!dir.path().join("chunk-0001.partial").exists());
    }

    #[test]
    fn write_chunk_atomic_prevents_overwrite() {
        let dir = TempDir::new().unwrap();
        let mut output = CrashSafeOutput::new(dir.path().to_path_buf()).unwrap();

        // Write a complete chunk first; the second write must not overwrite it.
        let full_chunk = valid_chunk(100);
        output.write_chunk_atomic(0, &full_chunk).unwrap();

        // Try to write again - should fail because dataset is complete
        let result = output.write_chunk_atomic(0, &full_chunk);
        assert!(result.is_err());
    }

    #[test]
    fn validate_all_chunks() {
        let dir = TempDir::new().unwrap();
        let mut output = CrashSafeOutput::new(dir.path().to_path_buf()).unwrap();
        output.write_chunk_atomic(0, &valid_chunk(100)).unwrap();
        assert!(output.validate_all_chunks().is_ok());
    }

    #[test]
    fn schema_one_inspection_is_unverifiable_and_not_training_eligible() {
        let dir = TempDir::new().unwrap();
        write_versioned_dataset(dir.path(), 1);
        let inspection = inspect_dataset(dir.path()).unwrap();
        assert_eq!(inspection.frame_format_version, 2);
        assert_eq!(inspection.sample_schema_version, 1);
        assert_eq!(inspection.samples.len(), 1);
        assert_eq!(inspection.samples[0].source_transition_schema_version, 2);
        assert_eq!(
            inspection.samples[0].verification,
            crate::dataset::record::VerificationState::Unverifiable
        );
        let error = validate_dataset(dir.path()).unwrap_err();
        assert!(error.to_string().contains("UNVERIFIABLE"));
    }

    #[test]
    fn schema_two_inspection_reports_verified_after_integrity_validation() {
        let dir = TempDir::new().unwrap();
        write_versioned_dataset(dir.path(), 2);
        let inspection = inspect_dataset(dir.path()).unwrap();
        assert_eq!(inspection.sample_schema_version, 2);
        assert_eq!(inspection.samples.len(), 1);
        assert_eq!(
            inspection.samples[0].verification,
            crate::dataset::record::VerificationState::Verified
        );
        validate_dataset(dir.path()).unwrap();
    }

    #[test]
    fn independent_validation_rejects_missing_record_and_manifest_count() {
        let dir = TempDir::new().unwrap();
        write_versioned_dataset(dir.path(), 2);
        rewrite_manifest_field(dir.path(), "total_samples", "2");
        assert!(
            inspect_dataset(dir.path())
                .unwrap_err()
                .to_string()
                .contains("sample count mismatch")
        );
        write_versioned_dataset(dir.path(), 2);
        let chunk_path = dir.path().join("chunk-0000.ds4v");
        let mut bytes = fs::read(&chunk_path).unwrap();
        bytes.pop();
        fs::write(chunk_path, bytes).unwrap();
        assert!(
            inspect_dataset(dir.path())
                .unwrap_err()
                .to_string()
                .contains("invalid sample frame length")
        );
    }

    #[test]
    fn independent_validation_rejects_duplicate_sample_identity() {
        let dir = TempDir::new().unwrap();
        write_versioned_dataset(dir.path(), 2);
        let chunk_path = dir.path().join("chunk-0000.ds4v");
        let original = fs::read(&chunk_path).unwrap();
        let mut duplicate = ChunkHeader::new(2, 100, 100, false).encode().to_vec();
        duplicate.extend_from_slice(&original[ChunkHeader::CHUNK_HEADER_SIZE..]);
        duplicate.extend_from_slice(&original[ChunkHeader::CHUNK_HEADER_SIZE..]);
        fs::write(chunk_path, duplicate).unwrap();
        assert!(
            inspect_dataset(dir.path())
                .unwrap_err()
                .to_string()
                .contains("duplicate sample identity")
        );
    }

    #[test]
    fn independent_validation_rejects_missing_chunk_and_partial_output() {
        let dir = TempDir::new().unwrap();
        write_versioned_dataset(dir.path(), 2);
        let chunk_path = dir.path().join("chunk-0000.ds4v");
        let original = fs::read(&chunk_path).unwrap();
        fs::remove_file(&chunk_path).unwrap();
        assert!(inspect_dataset(dir.path()).is_err());
        fs::write(chunk_path, original).unwrap();
        fs::write(dir.path().join("extra.partial"), []).unwrap();
        assert!(
            inspect_dataset(dir.path())
                .unwrap_err()
                .to_string()
                .contains("partial dataset file")
        );
    }

    #[test]
    fn inspection_reports_decodable_integrity_failure_as_invalid() {
        let dir = TempDir::new().unwrap();
        write_versioned_dataset(dir.path(), 2);
        let chunk_path = dir.path().join("chunk-0000.ds4v");
        let mut bytes = fs::read(&chunk_path).unwrap();
        let payload_start =
            ChunkHeader::CHUNK_HEADER_SIZE + crate::dataset::serialize::FRAME_HEADER_SIZE;
        let mut sample = crate::dataset::record::TrainingSample::canonical_deserialize(
            &bytes[payload_start..payload_start + crate::dataset::record::TRAINING_SAMPLE_SIZE],
        )
        .unwrap();
        sample.outcome_capture_tick = sample.outcome_capture_tick.wrapping_add(1);
        sample.link_digest = crate::dataset::record::TrainingSample::compute_link_digest(&sample);
        bytes[payload_start..payload_start + crate::dataset::record::TRAINING_SAMPLE_SIZE]
            .copy_from_slice(&sample.canonical_serialize());
        fs::write(&chunk_path, bytes).unwrap();
        refresh_chunk_and_manifest_digests(dir.path());

        let inspection = inspect_dataset(dir.path()).unwrap();
        assert_eq!(inspection.samples.len(), 1);
        assert_eq!(
            inspection.samples[0].verification,
            crate::dataset::record::VerificationState::Invalid
        );
        assert!(
            inspection.samples[0]
                .verification_issue
                .as_deref()
                .unwrap()
                .contains("outcome")
        );
        assert!(validate_dataset(dir.path()).is_err());
    }

    #[test]
    fn nonzero_frame_reserved_byte_is_rejected_before_sample_acceptance() {
        let dir = TempDir::new().unwrap();
        write_versioned_dataset(dir.path(), 2);
        let chunk_path = dir.path().join("chunk-0000.ds4v");
        let mut bytes = fs::read(&chunk_path).unwrap();
        let reserved_offset = ChunkHeader::CHUNK_HEADER_SIZE + 12;
        bytes[reserved_offset] = 1;
        fs::write(chunk_path, bytes).unwrap();
        let error = inspect_dataset(dir.path()).unwrap_err();
        assert!(error.to_string().contains("reserved"));
        assert!(!error.to_string().contains("checksum"));
    }

    #[test]
    fn manifest_dispatch_does_not_infer_schema_from_length() {
        let dir = TempDir::new().unwrap();
        write_versioned_dataset(dir.path(), 1);
        // Change the schema identity while retaining the 156-byte frame payload.
        rewrite_manifest_field(dir.path(), "sample_schema_version", "2");
        let error = inspect_dataset(dir.path()).unwrap_err();
        assert!(
            error.to_string().contains("invalid sample frame length"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn schema_one_identity_rejects_164_byte_payload() {
        let dir = TempDir::new().unwrap();
        write_versioned_dataset(dir.path(), 2);
        rewrite_manifest_field(dir.path(), "sample_schema_version", "1");
        let error = inspect_dataset(dir.path()).unwrap_err();
        assert!(error.to_string().contains("invalid sample frame length"));
    }

    #[test]
    fn missing_and_unsupported_schema_versions_are_rejected_explicitly() {
        let dir = TempDir::new().unwrap();
        write_versioned_dataset(dir.path(), 2);
        let manifest_path = dir.path().join("dataset-manifest-v2.txt");
        let text = fs::read_to_string(&manifest_path).unwrap();
        fs::write(
            &manifest_path,
            text.lines()
                .filter(|line| !line.starts_with("sample_schema_version="))
                .collect::<Vec<_>>()
                .join("\n")
                + "\n",
        )
        .unwrap();
        let error = inspect_dataset(dir.path()).unwrap_err();
        assert!(error.to_string().contains("field set is incomplete"));

        write_versioned_dataset(dir.path(), 2);
        rewrite_manifest_field(dir.path(), "sample_schema_version", "99");
        let error = inspect_dataset(dir.path()).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("unsupported sample_schema_version")
        );

        write_versioned_dataset(dir.path(), 2);
        rewrite_manifest_field(dir.path(), "sample_schema_version", "not-a-version");
        let error = inspect_dataset(dir.path()).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("malformed sample_schema_version")
        );

        write_versioned_dataset(dir.path(), 2);
        let manifest_path = dir.path().join("dataset-manifest-v2.txt");
        let mut manifest = fs::read_to_string(&manifest_path).unwrap();
        manifest = manifest.replace(
            "sample_schema_version=2\n",
            "sample_schema_version=2\nsample_schema_version=2\n",
        );
        fs::write(&manifest_path, manifest).unwrap();
        let error = inspect_dataset(dir.path()).unwrap_err();
        assert!(error.to_string().contains("duplicate manifest field"));

        write_versioned_dataset(dir.path(), 2);
        rewrite_manifest_field(dir.path(), "frame_format_version", "3");
        let error = inspect_dataset(dir.path()).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("unsupported or missing frame_format_version")
        );
    }

    #[test]
    fn legacy_inspection_rejects_truncated_samples() {
        let dir = TempDir::new().unwrap();
        write_versioned_dataset(dir.path(), 1);
        let path = dir.path().join("chunk-0000.ds4v");
        let mut data = fs::read(&path).unwrap();
        let truncated_offset =
            ChunkHeader::CHUNK_HEADER_SIZE + crate::dataset::serialize::FRAME_HEADER_SIZE + 93;
        data[truncated_offset] = 1;
        fs::write(&path, data).unwrap();
        // Both chunk and manifest hashes are now stale; reject before record status can be shown.
        assert!(inspect_dataset(dir.path()).is_err());
    }
}
