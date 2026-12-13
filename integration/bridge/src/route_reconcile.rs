//! Bounded manifest/chunk reconciliation for Phase 6 recorder output.
//!
//! This validates recorded data only. It never repairs, renames, truncates, or
//! deletes capture files. The ARNROU01 sequence bytes are unchanged.

use crate::{
    observation::{ARENA_OBSERVATION_ABI_VERSION, ArenaObservation},
    route_input::{RouteEvidenceKey, RouteFrame, RouteInputError},
    route_sequence::{read_sequence, validate_next},
};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::BufReader,
    path::Path,
};

pub const MANIFEST_NAME: &str = "manifest-v1.csv";
pub const SHUTDOWN_REPORT_NAME: &str = "recorder-shutdown-v1.csv";
pub const SEGMENT_RECEIPTS_NAME: &str = "segments-v1.csv";
const MAX_SHUTDOWN_REPORT_BYTES: u64 = 4096;
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
pub(crate) const CHUNKS_PER_SEGMENT: usize = 64;
pub(crate) const MAX_SEGMENTS: usize = 4;
// Existing v1 records/manifests remain readable; new manifests add chained
// receipt rows for each fixed 64-chunk segment.
pub(crate) const MAX_CHUNKS: usize = CHUNKS_PER_SEGMENT * MAX_SEGMENTS;
const MAX_SCANNED_FILES: usize = MAX_CHUNKS * 4;
const COLUMNS: &str = "file,records,checksum,gap_before,first_generation,first_round,first_tick,first_simulation_bits,last_generation,last_round,last_tick,last_simulation_bits";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ReconcileIssue {
    ManifestMissing,
    ManifestPartial,
    ManifestMalformed(String),
    ManifestStatusMissing,
    DeclaredIncomplete,
    ContradictoryCompleteStatus,
    TooManyFiles,
    UnrecognizedChunkFile(String),
    MissingChunk(String),
    UnreferencedChunk(String),
    DuplicateManifestReference(String),
    ManifestRowsOutOfOrder,
    PartialChunk {
        file: String,
        bytes: u64,
    },
    EmptyPartialChunk(String),
    PartialWriteErrorReport,
    WriteErrorReportPresent,
    ShutdownReportMissing,
    ShutdownReportPartial,
    ShutdownReportMalformed(String),
    ShutdownReportedIncomplete,
    SegmentReceiptMissing,
    SegmentReceiptPartial,
    SegmentReceiptMalformed,
    SegmentReceiptMismatch,
    LegacyProvenanceUnverified,
    ProvenanceMissing,
    ProvenancePartial,
    ProvenanceMalformed(String),
    ProvenanceMismatch(String),
    ProvenanceUnavailable(String),
    EmptyChunk(String),
    CorruptChunk(String),
    CountMismatch {
        file: String,
        manifest: usize,
        actual: usize,
    },
    ChecksumMismatch(String),
    FirstKeyMismatch(String),
    LastKeyMismatch(String),
    HeaderChunkCountMismatch {
        header: usize,
        rows: usize,
    },
    HeaderRecordCountMismatch {
        header: u64,
        rows: u64,
    },
    HeaderRecoveredCountMismatch {
        header: u64,
        recovered: u64,
    },
    DuplicateObservationKey {
        file: String,
        tick: u64,
    },
    OutOfOrderObservation {
        previous: String,
        current: String,
    },
    LossGap(String),
    IncompleteEvidence {
        file: String,
        tick: u64,
    },
    InvalidObservation {
        file: String,
        tick: u64,
    },
    DirectoryReadFailure(String),
}

impl ReconcileIssue {
    /// Issues that mean the file/manifest relation itself is not trustworthy.
    /// Loss markers, incomplete geometry, and an explicitly incomplete
    /// manifest are valid diagnostic findings but never a complete capture.
    fn is_structural(&self) -> bool {
        !matches!(
            self,
            Self::ManifestStatusMissing
                | Self::DeclaredIncomplete
                | Self::LegacyProvenanceUnverified
                | Self::PartialChunk { .. }
                | Self::EmptyPartialChunk(_)
                | Self::LossGap(_)
                | Self::IncompleteEvidence { .. }
        )
    }
}

#[derive(Clone, Debug, Default)]
pub struct ReconciliationReport {
    pub complete: bool,
    /// True only when complete sequence evidence is also bound to valid provenance.
    pub fully_verified: bool,
    /// Native recording integrity, independent of route-geometric completeness.
    /// An observation with unknown space or no local cycle cannot support route
    /// safety, but can still have trustworthy persisted bytes for action linkage.
    pub recording_integrity_verified: bool,
    pub manifest_rows: usize,
    pub complete_files: usize,
    pub recovered_records: u64,
    pub issues: Vec<ReconcileIssue>,
}

impl ReconciliationReport {
    pub fn structurally_consistent(&self) -> bool {
        !self.issues.iter().any(ReconcileIssue::is_structural)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Header {
    pub(crate) status: Option<String>,
    pub(crate) shutdown_report_required: bool,
    pub(crate) segment_receipts_required: bool,
    pub(crate) accepted: u64,
    pub(crate) rejected: u64,
    pub(crate) queue_full: u64,
    pub(crate) written: u64,
    pub(crate) dropped: u64,
    pub(crate) capacity_drops: u64,
    pub(crate) chunks: usize,
    pub(crate) write_errors: u64,
    pub(crate) worker_failed: u64,
    pub(crate) provenance_required: bool,
    pub(crate) provenance_session_id: Option<String>,
    pub(crate) provenance_sha256: Option<String>,
    pub(crate) provenance_rows_sha256: Option<String>,
    pub(crate) provenance_record_count: Option<u64>,
}

#[derive(Clone, Debug)]
pub(crate) struct ManifestHeader {
    pub capture_complete: bool,
    pub shutdown_report_required: bool,
    pub segment_receipts_required: bool,
    pub accepted: u64,
    pub rejected: u64,
    pub queue_full: u64,
    pub written: u64,
    pub dropped: u64,
    pub capacity_drops: u64,
    pub write_errors: u64,
    pub worker_failed: u64,
    pub provenance: Option<crate::route_provenance::Binding>,
}

#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub(crate) file: String,
    pub(crate) index: usize,
    pub(crate) records: usize,
    pub(crate) checksum: u64,
    pub(crate) gap_before: bool,
    pub(crate) first: RouteEvidenceKey,
    pub(crate) last: RouteEvidenceKey,
}

fn parse_number<T: std::str::FromStr>(value: Option<&str>, name: &str) -> Result<T, String> {
    value
        .ok_or_else(|| format!("missing {name}"))?
        .parse()
        .map_err(|_| format!("invalid {name}"))
}

pub(crate) fn parse_file_index(file: &str) -> Option<usize> {
    let stem = file.strip_prefix("chunk-")?.strip_suffix(".arnrou01")?;
    (stem.len() == 4 && stem.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| stem.parse().ok())
        .flatten()
}

fn parse_header(line: &str) -> Result<Header, String> {
    let mut fields = BTreeMap::<&str, &str>::new();
    for token in line
        .trim()
        .strip_prefix('#')
        .ok_or("missing header marker")?
        .split_whitespace()
    {
        if let Some((name, value)) = token.split_once('=')
            && fields.insert(name, value).is_some()
        {
            return Err(format!("duplicate header field {name}"));
        }
    }
    if fields.get("schema") != Some(&"1") {
        return Err("unsupported manifest schema".into());
    }
    Ok(Header {
        status: fields
            .get("capture_status")
            .map(|value| (*value).to_owned()),
        shutdown_report_required: match fields.get("shutdown_report") {
            None | Some(&"0") => false,
            Some(&"1") => true,
            Some(_) => return Err("invalid shutdown_report marker".into()),
        },
        segment_receipts_required: match fields.get("segment_receipts") {
            None | Some(&"0") => false,
            Some(&"1") => true,
            Some(_) => return Err("invalid segment_receipts marker".into()),
        },
        accepted: parse_number(fields.get("accepted").copied(), "accepted")?,
        rejected: parse_number(fields.get("rejected").copied(), "rejected")?,
        queue_full: parse_number(fields.get("queue_full").copied(), "queue_full")?,
        written: parse_number(fields.get("written").copied(), "written")?,
        dropped: parse_number(fields.get("dropped").copied(), "dropped")?,
        capacity_drops: parse_number(fields.get("capacity_drops").copied(), "capacity_drops")?,
        chunks: parse_number(fields.get("chunks").copied(), "chunks")?,
        write_errors: parse_number(fields.get("write_errors").copied(), "write_errors")?,
        worker_failed: parse_number(fields.get("worker_failed").copied(), "worker_failed")?,
        provenance_required: match fields.get("provenance_required") {
            None | Some(&"0") => false,
            Some(&"1") => true,
            Some(_) => return Err("invalid provenance_required marker".into()),
        },
        provenance_session_id: fields.get("provenance_session_id").map(|v| (*v).into()),
        provenance_sha256: fields.get("provenance_sha256").map(|v| (*v).into()),
        provenance_rows_sha256: fields.get("provenance_rows_sha256").map(|v| (*v).into()),
        provenance_record_count: fields
            .get("provenance_records")
            .and_then(|v| v.parse().ok()),
    })
}

fn parse_key(fields: &[&str], start: usize) -> Result<RouteEvidenceKey, String> {
    Ok(RouteEvidenceKey {
        abi_version: ARENA_OBSERVATION_ABI_VERSION,
        generation: parse_number(fields.get(start).copied(), "generation")?,
        round_number: parse_number(fields.get(start + 1).copied(), "round")?,
        capture_tick: parse_number(fields.get(start + 2).copied(), "tick")?,
        simulation_time_bits: u64::from_str_radix(
            fields
                .get(start + 3)
                .ok_or("missing simulation_time_bits")?,
            16,
        )
        .map_err(|_| "invalid simulation_time_bits")?,
    })
}

pub(crate) fn parse_manifest(text: &str) -> Result<(Header, Vec<Row>), String> {
    let mut lines = text.lines();
    let header = parse_header(lines.next().ok_or("empty manifest")?)?;
    if lines.next() != Some(COLUMNS) {
        return Err("unexpected manifest columns".into());
    }
    let mut rows = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let fields: Vec<_> = line.split(',').collect();
        if fields.len() != 12 {
            return Err("invalid manifest row width".into());
        }
        let file = fields[0].to_owned();
        let index = parse_file_index(&file).ok_or("invalid chunk filename")?;
        if index >= MAX_CHUNKS {
            return Err("chunk index exceeds recorder capacity".into());
        }
        let gap = match fields[3] {
            "0" => false,
            "1" => true,
            _ => return Err("invalid gap_before value".into()),
        };
        rows.push(Row {
            file,
            index,
            records: parse_number(Some(fields[1]), "records")?,
            checksum: u64::from_str_radix(fields[2], 16).map_err(|_| "invalid chunk checksum")?,
            gap_before: gap,
            first: parse_key(&fields, 4)?,
            last: parse_key(&fields, 8)?,
        });
        if rows.len() > MAX_CHUNKS {
            return Err("manifest exceeds recorder chunk capacity".into());
        }
    }
    Ok((header, rows))
}

fn key_tuple(key: RouteEvidenceKey) -> (u32, u64, u32, u64, u64) {
    (
        key.abi_version,
        key.generation,
        key.round_number,
        key.capture_tick,
        key.simulation_time_bits,
    )
}

fn observe(
    report: &mut ReconciliationReport,
    issues: &mut HashSet<ReconcileIssue>,
    issue: ReconcileIssue,
) {
    if issues.insert(issue.clone()) {
        report.issues.push(issue);
    }
}

fn reconcile_text(
    directory: &Path,
    text: Option<&str>,
    allow_manifest_partial: bool,
) -> ReconciliationReport {
    let mut report = ReconciliationReport::default();
    let mut issue_set = HashSet::new();
    let (header, rows) = match text {
        None => {
            observe(&mut report, &mut issue_set, ReconcileIssue::ManifestMissing);
            (None, Vec::new())
        }
        Some(text) => match parse_manifest(text) {
            Ok(parsed) => (Some(parsed.0), parsed.1),
            Err(error) => {
                observe(
                    &mut report,
                    &mut issue_set,
                    ReconcileIssue::ManifestMalformed(error),
                );
                (None, Vec::new())
            }
        },
    };
    report.manifest_rows = rows.len();
    if rows.windows(2).any(|pair| pair[1].index <= pair[0].index) {
        observe(
            &mut report,
            &mut issue_set,
            ReconcileIssue::ManifestRowsOutOfOrder,
        );
    }

    let mut references = BTreeMap::<usize, &Row>::new();
    let mut names = HashSet::new();
    for row in &rows {
        if !names.insert(row.file.clone()) || references.insert(row.index, row).is_some() {
            observe(
                &mut report,
                &mut issue_set,
                ReconcileIssue::DuplicateManifestReference(row.file.clone()),
            );
        }
        if row.gap_before {
            observe(
                &mut report,
                &mut issue_set,
                ReconcileIssue::LossGap(row.file.clone()),
            );
        }
    }

    if let Some(header) = &header {
        if header.status.as_deref() != Some("complete")
            && header.status.as_deref() != Some("incomplete")
        {
            observe(
                &mut report,
                &mut issue_set,
                ReconcileIssue::ManifestStatusMissing,
            );
        } else if header.status.as_deref() == Some("incomplete") {
            observe(
                &mut report,
                &mut issue_set,
                ReconcileIssue::DeclaredIncomplete,
            );
        }
        if header.chunks != rows.len() {
            observe(
                &mut report,
                &mut issue_set,
                ReconcileIssue::HeaderChunkCountMismatch {
                    header: header.chunks,
                    rows: rows.len(),
                },
            );
        }
        let row_total = rows.iter().map(|row| row.records as u64).sum::<u64>();
        if header.written != row_total {
            observe(
                &mut report,
                &mut issue_set,
                ReconcileIssue::HeaderRecordCountMismatch {
                    header: header.written,
                    rows: row_total,
                },
            );
        }
        if header.status.as_deref() == Some("complete")
            && (header.accepted != header.written
                || header.rejected != 0
                || header.queue_full != 0
                || header.dropped != 0
                || header.capacity_drops != 0
                || header.write_errors != 0
                || header.worker_failed != 0
                || rows.iter().any(|row| row.gap_before))
        {
            observe(
                &mut report,
                &mut issue_set,
                ReconcileIssue::ContradictoryCompleteStatus,
            );
        }
    }

    let mut provenance_valid = false;
    if let Some(header) = &header {
        if !header.provenance_required {
            observe(
                &mut report,
                &mut issue_set,
                ReconcileIssue::LegacyProvenanceUnverified,
            );
        } else {
            if let (Some(session_id), Some(sidecar_sha256), Some(rows_sha256), Some(record_count)) = (
                header.provenance_session_id.as_deref(),
                header.provenance_sha256.as_deref(),
                header.provenance_rows_sha256.as_deref(),
                header.provenance_record_count,
            ) {
                let actual_rows_sha256 = manifest_rows_sha256(&rows);
                if rows_sha256 != actual_rows_sha256 {
                    observe(
                        &mut report,
                        &mut issue_set,
                        ReconcileIssue::ProvenanceMismatch("manifest row digest mismatch".into()),
                    );
                } else {
                    if rows.iter().map(|row| row.records as u64).sum::<u64>() != record_count {
                        observe(
                            &mut report,
                            &mut issue_set,
                            ReconcileIssue::ProvenanceMismatch(
                                "manifest record total mismatch".into(),
                            ),
                        );
                    }
                    let binding = crate::route_provenance::Binding {
                        session_id: session_id.into(),
                        sidecar_sha256: Some(sidecar_sha256.into()),
                        rows_sha256: rows_sha256.into(),
                        record_count,
                        first_key: rows.first().map(|row| row.first),
                        last_key: rows.last().map(|row| row.last),
                    };
                    match crate::route_provenance::validate_file(directory, &binding) {
                        crate::route_provenance::Validation::Valid => provenance_valid = true,
                        crate::route_provenance::Validation::Missing => observe(
                            &mut report,
                            &mut issue_set,
                            ReconcileIssue::ProvenanceMissing,
                        ),
                        crate::route_provenance::Validation::Unverified(reason) => observe(
                            &mut report,
                            &mut issue_set,
                            ReconcileIssue::ProvenanceUnavailable(reason),
                        ),
                        crate::route_provenance::Validation::Invalid(reason) => observe(
                            &mut report,
                            &mut issue_set,
                            ReconcileIssue::ProvenanceMalformed(reason),
                        ),
                    }
                }
            } else {
                observe(
                    &mut report,
                    &mut issue_set,
                    ReconcileIssue::ProvenanceMalformed(
                        "required manifest binding fields are missing".into(),
                    ),
                );
            }
        }
    }

    let mut complete_files = BTreeMap::<usize, (String, u64)>::new();
    let mut partial_files = Vec::new();
    let mut manifest_partial = false;
    let mut scan_count = 0;
    match fs::read_dir(directory) {
        Ok(entries) => {
            for entry in entries {
                scan_count += 1;
                if scan_count > MAX_SCANNED_FILES {
                    observe(&mut report, &mut issue_set, ReconcileIssue::TooManyFiles);
                    break;
                }
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(error) => {
                        observe(
                            &mut report,
                            &mut issue_set,
                            ReconcileIssue::DirectoryReadFailure(error.to_string()),
                        );
                        continue;
                    }
                };
                let name = entry.file_name().to_string_lossy().into_owned();
                if name == format!("{MANIFEST_NAME}.partial") {
                    manifest_partial |= !allow_manifest_partial;
                    continue;
                }
                if name == format!("{}.partial", crate::route_provenance::FILE_NAME) {
                    observe(
                        &mut report,
                        &mut issue_set,
                        ReconcileIssue::ProvenancePartial,
                    );
                    continue;
                }
                if name == "write-errors-v1.csv.partial" {
                    observe(
                        &mut report,
                        &mut issue_set,
                        ReconcileIssue::PartialWriteErrorReport,
                    );
                    continue;
                }
                if name == "write-errors-v1.csv" {
                    observe(
                        &mut report,
                        &mut issue_set,
                        ReconcileIssue::WriteErrorReportPresent,
                    );
                    continue;
                }
                if !name.starts_with("chunk-") {
                    continue;
                }
                // Other versioned native recorders share this capture directory.
                // Their chunks are validated by their own readers; they are not
                // ARNROU01 route chunks or route-manifest references.
                if [".trnsv01", ".outcomv01", ".transl01"]
                    .iter()
                    .any(|suffix| {
                        name.ends_with(suffix) || name.ends_with(&format!("{suffix}.partial"))
                    })
                {
                    continue;
                }
                let (base, is_partial) = name
                    .strip_suffix(".partial")
                    .map_or((name.as_str(), false), |base| (base, true));
                let Some(index) = parse_file_index(base) else {
                    observe(
                        &mut report,
                        &mut issue_set,
                        ReconcileIssue::UnrecognizedChunkFile(name),
                    );
                    continue;
                };
                if index >= MAX_CHUNKS {
                    observe(
                        &mut report,
                        &mut issue_set,
                        ReconcileIssue::UnrecognizedChunkFile(name),
                    );
                    continue;
                }
                match entry.metadata() {
                    Ok(metadata) if metadata.is_file() => {
                        if is_partial {
                            if metadata.len() == 0 {
                                observe(
                                    &mut report,
                                    &mut issue_set,
                                    ReconcileIssue::EmptyPartialChunk(name.clone()),
                                );
                            }
                            partial_files.push((name, metadata.len(), index));
                        } else {
                            complete_files.insert(index, (name, metadata.len()));
                        }
                    }
                    Ok(_) => observe(
                        &mut report,
                        &mut issue_set,
                        ReconcileIssue::UnrecognizedChunkFile(name),
                    ),
                    Err(error) => observe(
                        &mut report,
                        &mut issue_set,
                        ReconcileIssue::DirectoryReadFailure(error.to_string()),
                    ),
                }
            }
        }
        Err(error) => observe(
            &mut report,
            &mut issue_set,
            ReconcileIssue::DirectoryReadFailure(error.to_string()),
        ),
    }
    if manifest_partial {
        observe(&mut report, &mut issue_set, ReconcileIssue::ManifestPartial);
    }
    report.complete_files = complete_files.len();
    for (name, bytes, _) in &partial_files {
        observe(
            &mut report,
            &mut issue_set,
            ReconcileIssue::PartialChunk {
                file: name.clone(),
                bytes: *bytes,
            },
        );
    }

    let max_index = complete_files
        .keys()
        .chain(references.keys())
        .copied()
        .chain(partial_files.iter().map(|(_, _, index)| *index))
        .max();
    if let Some(max_index) = max_index {
        for index in 0..=max_index {
            let file = format!("chunk-{index:04}.arnrou01");
            if !complete_files.contains_key(&index) {
                observe(
                    &mut report,
                    &mut issue_set,
                    ReconcileIssue::MissingChunk(file),
                );
            }
        }
    }

    let mut decoded_files =
        BTreeMap::<usize, (String, Vec<crate::route_sequence::OwnedRecord>)>::new();
    for (index, (file, bytes)) in &complete_files {
        let row = references.get(index).copied();
        if row.is_none() {
            observe(
                &mut report,
                &mut issue_set,
                ReconcileIssue::UnreferencedChunk(file.clone()),
            );
        };
        if bytes == &0 {
            observe(
                &mut report,
                &mut issue_set,
                ReconcileIssue::EmptyChunk(file.clone()),
            );
            continue;
        }
        let decoded = match File::open(directory.join(file))
            .and_then(|input| read_sequence(&mut BufReader::new(input)))
        {
            Ok(decoded) => decoded,
            Err(_) => {
                observe(
                    &mut report,
                    &mut issue_set,
                    ReconcileIssue::CorruptChunk(file.clone()),
                );
                continue;
            }
        };
        let (records, checksum) = decoded;
        let Some(first_record) = records.first() else {
            observe(
                &mut report,
                &mut issue_set,
                ReconcileIssue::EmptyChunk(file.clone()),
            );
            continue;
        };
        let last_record = records.last().expect("nonempty record list checked");
        if let Some(row) = row {
            if records.len() != row.records {
                observe(
                    &mut report,
                    &mut issue_set,
                    ReconcileIssue::CountMismatch {
                        file: file.clone(),
                        manifest: row.records,
                        actual: records.len(),
                    },
                );
            }
            if checksum != row.checksum {
                observe(
                    &mut report,
                    &mut issue_set,
                    ReconcileIssue::ChecksumMismatch(file.clone()),
                );
            }
            if first_record.key() != row.first {
                observe(
                    &mut report,
                    &mut issue_set,
                    ReconcileIssue::FirstKeyMismatch(file.clone()),
                );
            }
            if last_record.key() != row.last {
                observe(
                    &mut report,
                    &mut issue_set,
                    ReconcileIssue::LastKeyMismatch(file.clone()),
                );
            }
        }
        report.recovered_records = report
            .recovered_records
            .saturating_add(records.len() as u64);
        decoded_files.insert(*index, (file.clone(), records));
    }

    if let Some(header) = &header
        && header.written != report.recovered_records
    {
        let recovered_records = report.recovered_records;
        observe(
            &mut report,
            &mut issue_set,
            ReconcileIssue::HeaderRecoveredCountMismatch {
                header: header.written,
                recovered: recovered_records,
            },
        );
    }

    let mut previous: Option<RouteEvidenceKey> = None;
    let mut keys = HashSet::new();
    for (file, records) in decoded_files.values() {
        for record in records {
            let key = record.key();
            if !keys.insert(key_tuple(key)) {
                observe(
                    &mut report,
                    &mut issue_set,
                    ReconcileIssue::DuplicateObservationKey {
                        file: file.clone(),
                        tick: key.capture_tick,
                    },
                );
            }
            if let Some(last) = previous
                && validate_next(Some(last), key).is_err()
            {
                let duplicate = key_tuple(last) == key_tuple(key);
                let issue = if duplicate {
                    ReconcileIssue::DuplicateObservationKey {
                        file: file.clone(),
                        tick: key.capture_tick,
                    }
                } else {
                    ReconcileIssue::OutOfOrderObservation {
                        previous: format!("{}:{}", last.generation, last.capture_tick),
                        current: file.clone(),
                    }
                };
                observe(&mut report, &mut issue_set, issue);
            }
            let obs: ArenaObservation = record.observation();
            match unsafe { RouteFrame::from_live(&obs, key.generation, key.capture_tick, previous) }
            {
                Ok(_) => {}
                Err(RouteInputError::IncompleteGeometry | RouteInputError::MissingLocal) => {
                    observe(
                        &mut report,
                        &mut issue_set,
                        ReconcileIssue::IncompleteEvidence {
                            file: file.clone(),
                            tick: key.capture_tick,
                        },
                    )
                }
                Err(_) => observe(
                    &mut report,
                    &mut issue_set,
                    ReconcileIssue::InvalidObservation {
                        file: file.clone(),
                        tick: key.capture_tick,
                    },
                ),
            }
            previous = Some(key);
        }
    }

    report.complete = issue_set
        .iter()
        .all(|issue| matches!(issue, ReconcileIssue::LegacyProvenanceUnverified))
        && header.as_ref().and_then(|header| header.status.as_deref()) == Some("complete");
    report.fully_verified = report.complete && provenance_valid;
    report.recording_integrity_verified = provenance_valid
        && header.as_ref().and_then(|header| header.status.as_deref()) == Some("complete")
        && issue_set
            .iter()
            .all(|issue| matches!(issue, ReconcileIssue::IncompleteEvidence { .. }));
    report.issues = issue_set.into_iter().collect();
    report.issues.sort_by_key(|issue| format!("{issue:?}"));
    report
}

/// Reconcile an existing recording directory without changing it.
pub fn reconcile_capture_dir(directory: &Path) -> ReconciliationReport {
    let manifest_path = directory.join(MANIFEST_NAME);
    let manifest_too_large =
        fs::metadata(&manifest_path).is_ok_and(|metadata| metadata.len() > MAX_MANIFEST_BYTES);
    let text = if manifest_too_large {
        None
    } else {
        fs::read_to_string(&manifest_path).ok()
    };
    let partial_exists = directory.join(format!("{MANIFEST_NAME}.partial")).exists();
    let mut report = reconcile_text(directory, text.as_deref(), false);
    if let Some(manifest) = text.as_deref()
        && let Ok((header, rows)) = parse_manifest(manifest)
        && header.segment_receipts_required
    {
        let final_path = directory.join(SEGMENT_RECEIPTS_NAME);
        let partial_path = directory.join(format!("{SEGMENT_RECEIPTS_NAME}.partial"));
        if partial_path.exists() {
            report.issues.push(ReconcileIssue::SegmentReceiptPartial);
            report.complete = false;
            report.fully_verified = false;
        } else {
            match fs::read_to_string(final_path) {
                Err(_) => {
                    report.issues.push(ReconcileIssue::SegmentReceiptMissing);
                    report.complete = false;
                    report.fully_verified = false;
                }
                Ok(receipt) if receipt.len() > 16 * 1024 => {
                    report.issues.push(ReconcileIssue::SegmentReceiptMalformed);
                    report.complete = false;
                    report.fully_verified = false;
                }
                Ok(receipt) if receipt != render_segment_receipts(&rows) => {
                    report.issues.push(ReconcileIssue::SegmentReceiptMismatch);
                    report.complete = false;
                    report.fully_verified = false;
                }
                Ok(_) => {}
            }
        }
    }
    if manifest_too_large {
        report.issues.push(ReconcileIssue::ManifestMalformed(
            "manifest exceeds the 64 KiB read bound".into(),
        ));
        report.complete = false;
        report.fully_verified = false;
    }
    if partial_exists && !report.issues.contains(&ReconcileIssue::ManifestPartial) {
        report.issues.push(ReconcileIssue::ManifestPartial);
        report.complete = false;
    }
    if text.as_deref().is_some_and(|text| {
        parse_manifest(text).is_ok_and(|(header, _)| header.shutdown_report_required)
    }) {
        let binding = parse_manifest(text.as_deref().unwrap_or_default())
            .ok()
            .and_then(|(header, _)| {
                Some(crate::route_provenance::Binding {
                    session_id: header.provenance_session_id?,
                    sidecar_sha256: header.provenance_sha256,
                    rows_sha256: header.provenance_rows_sha256?,
                    record_count: header.provenance_record_count?,
                    first_key: parse_manifest(text.as_deref().unwrap_or_default())
                        .ok()?
                        .1
                        .first()
                        .map(|row| row.first),
                    last_key: parse_manifest(text.as_deref().unwrap_or_default())
                        .ok()?
                        .1
                        .last()
                        .map(|row| row.last),
                })
            });
        match shutdown_evidence_for(directory, binding.as_ref()) {
            ShutdownEvidence::Complete => {}
            ShutdownEvidence::Missing => {
                report.issues.push(ReconcileIssue::ShutdownReportMissing);
                report.complete = false;
            }
            ShutdownEvidence::Partial => {
                report.issues.push(ReconcileIssue::ShutdownReportPartial);
                report.complete = false;
            }
            ShutdownEvidence::Malformed(reason) => {
                report
                    .issues
                    .push(ReconcileIssue::ShutdownReportMalformed(reason));
                report.complete = false;
            }
            ShutdownEvidence::Incomplete(_) => {
                report
                    .issues
                    .push(ReconcileIssue::ShutdownReportedIncomplete);
                report.complete = false;
            }
            ShutdownEvidence::Legacy => {
                report.issues.push(ReconcileIssue::ShutdownReportMissing);
                report.complete = false;
            }
        }
    }
    report.fully_verified = report.complete && report.fully_verified;
    report.recording_integrity_verified &= report
        .issues
        .iter()
        .all(|issue| matches!(issue, ReconcileIssue::IncompleteEvidence { .. }));
    report
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ShutdownEvidence {
    Complete,
    Incomplete(String),
    Missing,
    Partial,
    Malformed(String),
    Legacy,
}

pub(crate) fn shutdown_evidence(directory: &Path) -> ShutdownEvidence {
    shutdown_evidence_for(directory, None)
}

pub(crate) fn shutdown_evidence_for(
    directory: &Path,
    expected: Option<&crate::route_provenance::Binding>,
) -> ShutdownEvidence {
    let final_path = directory.join(SHUTDOWN_REPORT_NAME);
    let partial_path = directory.join(format!("{SHUTDOWN_REPORT_NAME}.partial"));
    if partial_path.is_file() {
        return ShutdownEvidence::Partial;
    }
    if !final_path.is_file() {
        return ShutdownEvidence::Missing;
    }
    let Ok(metadata) = fs::metadata(&final_path) else {
        return ShutdownEvidence::Malformed("cannot stat shutdown report".into());
    };
    if metadata.len() > MAX_SHUTDOWN_REPORT_BYTES {
        return ShutdownEvidence::Malformed("shutdown report exceeds 4096-byte limit".into());
    }
    let Ok(text) = fs::read_to_string(&final_path) else {
        return ShutdownEvidence::Malformed("cannot read shutdown report".into());
    };
    if text.lines().next() != Some("# schema=1") {
        return ShutdownEvidence::Legacy;
    }
    let mut fields = BTreeMap::new();
    for line in text.lines().skip(1) {
        let Some((key, value)) = line.split_once('=') else {
            return ShutdownEvidence::Malformed("invalid key/value line".into());
        };
        if fields.insert(key, value).is_some() {
            return ShutdownEvidence::Malformed(format!("duplicate field {key}"));
        }
    }
    let required = [
        "shutdown_started",
        "queue_drained",
        "worker_terminated",
        "worker_join_status",
        "worker_failed",
        "final_chunk_status",
        "manifest_status",
        "persistence_status",
        "lifecycle_status",
        "accepted",
        "enqueued",
        "queue_dropped",
        "enqueue_failed",
        "worker_dropped",
        "persisted",
        "persistence_failed",
        "outstanding",
        "queued_at_end",
        "in_progress_at_end",
    ];
    if let Some(missing) = required.iter().find(|key| !fields.contains_key(**key)) {
        return ShutdownEvidence::Malformed(format!("missing field {missing}"));
    }
    let counter = |key: &str| fields.get(key).and_then(|value| value.parse::<u64>().ok());
    let (
        Some(accepted),
        Some(enqueued),
        Some(queue_dropped),
        Some(enqueue_failed),
        Some(worker_dropped),
        Some(persisted),
        Some(persistence_failed),
        Some(outstanding),
    ) = (
        counter("accepted"),
        counter("enqueued"),
        counter("queue_dropped"),
        counter("enqueue_failed"),
        counter("worker_dropped"),
        counter("persisted"),
        counter("persistence_failed"),
        counter("outstanding"),
    )
    else {
        return ShutdownEvidence::Malformed("invalid accounting counter".into());
    };
    let producer_total = enqueued
        .checked_add(queue_dropped)
        .and_then(|value| value.checked_add(enqueue_failed));
    let admitted_total = persisted
        .checked_add(worker_dropped)
        .and_then(|value| value.checked_add(persistence_failed))
        .and_then(|value| value.checked_add(outstanding));
    if producer_total != Some(accepted) || admitted_total != Some(enqueued) {
        return ShutdownEvidence::Malformed("accounting conservation mismatch".into());
    }
    if let Some(expected) = expected {
        if [
            "provenance_session_id",
            "provenance_sha256",
            "provenance_rows_sha256",
            "provenance_records",
        ]
        .iter()
        .any(|key| !fields.contains_key(key))
        {
            return ShutdownEvidence::Malformed("shutdown provenance binding is missing".into());
        }
        if fields.get("provenance_session_id").copied() != Some(expected.session_id.as_str())
            || fields.get("provenance_sha256").copied() != expected.sidecar_sha256.as_deref()
            || fields.get("provenance_rows_sha256").copied() != Some(expected.rows_sha256.as_str())
            || fields
                .get("provenance_records")
                .and_then(|value| value.parse::<u64>().ok())
                != Some(expected.record_count)
        {
            return ShutdownEvidence::Malformed("shutdown provenance binding mismatch".into());
        }
    }
    let clean = fields.get("queue_drained") == Some(&"true")
        && fields.get("shutdown_started") == Some(&"true")
        && fields.get("worker_terminated") == Some(&"true")
        && fields.get("worker_join_status") == Some(&"joined")
        && fields.get("worker_failed") == Some(&"false")
        && !matches!(
            fields.get("final_chunk_status"),
            Some(&"failed") | Some(&"interrupted")
        )
        && fields.get("manifest_status") == Some(&"complete")
        && fields.get("persistence_status") == Some(&"complete")
        && fields.get("lifecycle_status") == Some(&"complete")
        && fields.get("outstanding") == Some(&"0")
        && fields.get("queued_at_end") == Some(&"0")
        && fields.get("in_progress_at_end") == Some(&"0");
    if clean {
        ShutdownEvidence::Complete
    } else {
        ShutdownEvidence::Incomplete("shutdown report contains a non-clean lifecycle state".into())
    }
}

/// Validate manifest bytes before the recorder promotes its staged manifest.
pub(crate) fn reconcile_manifest_text(directory: &Path, text: &str) -> ReconciliationReport {
    reconcile_text(directory, Some(text), true)
}

/// Build a deterministic manifest string from already readback-verified chunks.
pub(crate) fn render_manifest(
    header: &ManifestHeader,
    chunks: &[(String, usize, u64, bool, RouteEvidenceKey, RouteEvidenceKey)],
) -> String {
    let mut text = format!(
        "# schema=1 capture_status={} shutdown_report={} segment_receipts={} accepted={} rejected={} queue_full={} written={} dropped={} capacity_drops={} chunks={} write_errors={} worker_failed={} provenance_required={} provenance_session_id={} provenance_sha256={} provenance_rows_sha256={} provenance_records={}\n{COLUMNS}\n",
        if header.capture_complete {
            "complete"
        } else {
            "incomplete"
        },
        u8::from(header.shutdown_report_required),
        u8::from(header.segment_receipts_required),
        header.accepted,
        header.rejected,
        header.queue_full,
        header.written,
        header.dropped,
        header.capacity_drops,
        chunks.len(),
        header.write_errors,
        header.worker_failed,
        u8::from(header.provenance.is_some()),
        header
            .provenance
            .as_ref()
            .map_or("unknown", |binding| binding.session_id.as_str()),
        header
            .provenance
            .as_ref()
            .and_then(|binding| binding.sidecar_sha256.as_deref())
            .unwrap_or("unknown"),
        header
            .provenance
            .as_ref()
            .map_or("unknown", |binding| binding.rows_sha256.as_str()),
        header.provenance.as_ref().map_or_else(
            || "unknown".to_owned(),
            |binding| binding.record_count.to_string()
        ),
    );
    for (file, count, checksum, gap, first, last) in chunks {
        text.push_str(&canonical_row_text(
            file, *count, *checksum, *gap, *first, *last,
        ));
    }
    text
}

/// The single canonical byte serialization of one manifest row. Both the
/// manifest text and the provenance row digest are derived from this function,
/// so an independent reader can reproduce the digest from the manifest file.
fn canonical_row_text(
    file: &str,
    records: usize,
    checksum: u64,
    gap_before: bool,
    first: RouteEvidenceKey,
    last: RouteEvidenceKey,
) -> String {
    format!(
        "{file},{records},{checksum:016x},{},{},{},{},{:016x},{},{},{},{:016x}\n",
        u8::from(gap_before),
        first.generation,
        first.round_number,
        first.capture_tick,
        first.simulation_time_bits,
        last.generation,
        last.round_number,
        last.capture_tick,
        last.simulation_time_bits
    )
}

pub(crate) fn manifest_rows_sha256(rows: &[Row]) -> String {
    let text = rows
        .iter()
        .map(|row| {
            canonical_row_text(
                &row.file,
                row.records,
                row.checksum,
                row.gap_before,
                row.first,
                row.last,
            )
        })
        .collect::<String>();
    crate::route_provenance::sha256(text.as_bytes())
}

fn key_receipt_text(key: RouteEvidenceKey) -> String {
    format!(
        "{}:{}:{}:{}:{:016x}",
        key.abi_version,
        key.generation,
        key.round_number,
        key.capture_tick,
        key.simulation_time_bits
    )
}

/// Render bounded per-segment receipts chained in session order. Each receipt
/// binds contiguous manifest rows and their endpoint keys.
pub(crate) fn render_segment_receipts(rows: &[Row]) -> String {
    let mut text = String::from(
        "# schema=1 segment_chunks=64\nsegment,first_chunk,last_chunk,records,first_key,last_key,previous_receipt_sha256,rows_sha256,receipt_sha256\n",
    );
    let mut previous = "0".repeat(64);
    for (segment, segment_rows) in rows.chunks(CHUNKS_PER_SEGMENT).enumerate() {
        let Some(first_row) = segment_rows.first() else {
            continue;
        };
        let last_row = segment_rows.last().unwrap();
        let records = segment_rows
            .iter()
            .map(|row| row.records as u64)
            .sum::<u64>();
        let rows_sha256 = manifest_rows_sha256(segment_rows);
        let unsigned = format!(
            "{segment},{},{},{records},{},{},{previous},{rows_sha256}\n",
            first_row.index,
            last_row.index,
            key_receipt_text(first_row.first),
            key_receipt_text(last_row.last),
        );
        let receipt = crate::route_provenance::sha256(unsigned.as_bytes());
        text.push_str(unsigned.trim_end_matches('\n'));
        text.push(',');
        text.push_str(&receipt);
        text.push('\n');
        previous = receipt;
    }
    text
}

pub(crate) fn rows_digest_for_chunks(
    chunks: &[(String, usize, u64, bool, RouteEvidenceKey, RouteEvidenceKey)],
) -> String {
    let text = chunks
        .iter()
        .map(|(file, records, checksum, gap, first, last)| {
            canonical_row_text(file, *records, *checksum, *gap, *first, *last)
        })
        .collect::<String>();
    crate::route_provenance::sha256(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        observation::{
            ARENA_OBSERVATION_ABI_VERSION, ArenaBounds, ArenaCoord, ArenaGameState,
            ArenaPlayerState, ArenaWallSegment,
        },
        route_sequence::{OwnedRecord, write_sequence},
    };
    use std::{
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    struct Fixture {
        walls: Vec<ArenaWallSegment>,
        players: Vec<ArenaPlayerState>,
    }

    impl Fixture {
        fn observation(tick: u64, sim_time: f64) -> (Self, ArenaObservation) {
            let points = [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)];
            let walls = (0..4)
                .map(|index| ArenaWallSegment {
                    start: ArenaCoord {
                        x: points[index].0,
                        y: points[index].1,
                    },
                    end: ArenaCoord {
                        x: points[(index + 1) % 4].0,
                        y: points[(index + 1) % 4].1,
                    },
                    height: 1.0,
                    obstacle: 1,
                    owner_id: 0,
                    team_id: 0,
                    creation_tick: 0,
                    segment_id: index as u64 + 1,
                })
                .collect::<Vec<_>>();
            let players = vec![ArenaPlayerState {
                player_id: 1,
                team_id: 1,
                position: ArenaCoord { x: 32.0, y: 32.0 },
                direction: ArenaCoord { x: 1.0, y: 0.0 },
                speed: 10.0,
                face_index: 0,
                flags: 0xb,
                round_number: 2,
                last_turn_tick: 0,
                reserved: [sim_time.to_bits(), 0, 0],
            }];
            let fixture = Self { walls, players };
            let obs = ArenaObservation {
                abi_version: ARENA_OBSERVATION_ABI_VERSION,
                generation: 2,
                capture_tick: tick,
                bounds: ArenaBounds {
                    min: ArenaCoord { x: 0.0, y: 0.0 },
                    max: ArenaCoord { x: 100.0, y: 100.0 },
                },
                game_state: ArenaGameState {
                    round_number: 2,
                    round_tick: tick,
                    game_mode: 0,
                    alive_players: 1,
                    total_players: 1,
                    arena_area: 10_000.0,
                    reserved: [0; 4],
                },
                walls: fixture.walls.as_ptr(),
                wall_count: fixture.walls.len(),
                players: fixture.players.as_ptr(),
                player_count: fixture.players.len(),
                reserved: [sim_time.to_bits(), 0, 0, 0],
            };
            (fixture, obs)
        }
    }

    fn temp_dir(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "route-reconcile-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn records(ticks: &[u64]) -> Vec<OwnedRecord> {
        ticks
            .iter()
            .map(|tick| {
                // Copy fixture arrays while their owner remains in this scope.
                let (fixture, obs) = Fixture::observation(*tick, *tick as f64 / 10.0);
                let record = unsafe { OwnedRecord::from_observation(&obs) }.unwrap();
                drop(fixture);
                record
            })
            .collect()
    }

    fn write_chunk(directory: &Path, index: usize, records: &[OwnedRecord]) -> Row {
        let file = format!("chunk-{index:04}.arnrou01");
        let mut bytes = Vec::new();
        let checksum = write_sequence(&mut bytes, records).unwrap();
        fs::write(directory.join(&file), bytes).unwrap();
        Row {
            file,
            index,
            records: records.len(),
            checksum,
            gap_before: false,
            first: records[0].key(),
            last: records[records.len() - 1].key(),
        }
    }

    fn manifest(rows: &[Row], status: &str, header_written: Option<u64>) -> String {
        let items = rows
            .iter()
            .map(|row| {
                (
                    row.file.clone(),
                    row.records,
                    row.checksum,
                    row.gap_before,
                    row.first,
                    row.last,
                )
            })
            .collect::<Vec<_>>();
        let total = rows.iter().map(|row| row.records as u64).sum();
        let header = ManifestHeader {
            capture_complete: status == "complete",
            shutdown_report_required: false,
            segment_receipts_required: false,
            accepted: total,
            rejected: 0,
            queue_full: 0,
            written: header_written.unwrap_or(total),
            dropped: 0,
            capacity_drops: 0,
            write_errors: 0,
            worker_failed: 0,
            provenance: None,
        };
        render_manifest(&header, &items)
    }

    fn check(directory: &Path, text: &str) -> ReconciliationReport {
        let path = directory.join(MANIFEST_NAME);
        fs::write(path, text).unwrap();
        reconcile_capture_dir(directory)
    }

    fn clean_shutdown_report() -> &'static str {
        "# schema=1\nshutdown_started=true\nqueue_drained=true\nworker_terminated=true\nworker_join_status=joined\nworker_failed=false\nfinal_chunk_status=not_required\nmanifest_status=complete\npersistence_status=complete\nlifecycle_status=complete\naccepted=0\nenqueued=0\nqueue_dropped=0\nenqueue_failed=0\nworker_dropped=0\npersisted=0\npersistence_failed=0\noutstanding=0\nqueued_at_end=0\nin_progress_at_end=0\n"
    }

    #[test]
    fn shutdown_receipt_must_match_provenance_binding() {
        let dir = temp_dir("receipt-binding");
        fs::create_dir(&dir).unwrap();
        let binding = crate::route_provenance::Binding {
            session_id: "a1b2".into(),
            sidecar_sha256: Some("c3d4".into()),
            rows_sha256: "e5f6".into(),
            record_count: 0,
            first_key: None,
            last_key: None,
        };
        let receipt = format!(
            "{}provenance_session_id={}\nprovenance_sha256={}\nprovenance_rows_sha256={}\nprovenance_records=0\n",
            clean_shutdown_report(),
            binding.session_id,
            binding.sidecar_sha256.as_deref().unwrap(),
            binding.rows_sha256
        );
        fs::write(dir.join(SHUTDOWN_REPORT_NAME), receipt).unwrap();
        assert_eq!(
            shutdown_evidence_for(&dir, Some(&binding)),
            ShutdownEvidence::Complete
        );
        let mut mismatch = binding;
        mismatch.session_id = "ffff".into();
        assert!(
            matches!(shutdown_evidence_for(&dir, Some(&mismatch)), ShutdownEvidence::Malformed(reason) if reason.contains("binding mismatch"))
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn valid_capture_reconciles_and_marks_complete() {
        let dir = temp_dir("valid");
        fs::create_dir(&dir).unwrap();
        let data = records(&[1, 2]);
        let row = write_chunk(&dir, 0, &data);
        let text = manifest(std::slice::from_ref(&row), "complete", None);
        let report = check(&dir, &text);
        assert!(report.complete, "{:#?}", report.issues);
        assert!(!report.fully_verified);
        assert_eq!(report.complete_files, 1);
        assert_eq!(report.recovered_records, 2);
        assert!(
            report
                .issues
                .contains(&ReconcileIssue::LegacyProvenanceUnverified)
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn native_transition_chunks_do_not_invalidate_route_directory() {
        let dir = temp_dir("coexisting-native-streams");
        fs::create_dir(&dir).unwrap();
        let data = records(&[1, 2]);
        let row = write_chunk(&dir, 0, &data);
        fs::write(dir.join("chunk-0000.trnsv01"), b"native stream fixture").unwrap();
        fs::write(dir.join("chunk-0000.outcomv01"), b"native stream fixture").unwrap();
        fs::write(dir.join("chunk-0000.transl01"), b"native stream fixture").unwrap();
        let report = check(&dir, &manifest(&[row], "complete", None));
        assert!(report.complete, "{:#?}", report.issues);
        assert!(
            !report
                .issues
                .iter()
                .any(|issue| matches!(issue, ReconcileIssue::UnrecognizedChunkFile(_)))
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn shutdown_receipt_is_required_only_when_manifest_declares_it() {
        let dir = temp_dir("shutdown-receipt");
        fs::create_dir(&dir).unwrap();
        let data = records(&[1, 2]);
        let row = write_chunk(&dir, 0, &data);
        let legacy = manifest(std::slice::from_ref(&row), "complete", None);
        let required = legacy.replacen("shutdown_report=0", "shutdown_report=1", 1);

        let missing = check(&dir, &required);
        assert!(!missing.complete);
        assert!(
            missing
                .issues
                .contains(&ReconcileIssue::ShutdownReportMissing)
        );

        fs::write(
            dir.join(format!("{SHUTDOWN_REPORT_NAME}.partial")),
            b"partial",
        )
        .unwrap();
        let partial = check(&dir, &required);
        assert!(!partial.complete);
        assert!(
            partial
                .issues
                .contains(&ReconcileIssue::ShutdownReportPartial)
        );
        fs::remove_file(dir.join(format!("{SHUTDOWN_REPORT_NAME}.partial"))).unwrap();

        fs::write(
            dir.join(SHUTDOWN_REPORT_NAME),
            "# schema=1\nworker_terminated=maybe\n",
        )
        .unwrap();
        let malformed = check(&dir, &required);
        assert!(!malformed.complete);
        assert!(
            malformed
                .issues
                .iter()
                .any(|issue| matches!(issue, ReconcileIssue::ShutdownReportMalformed(_)))
        );

        fs::write(dir.join(SHUTDOWN_REPORT_NAME), clean_shutdown_report()).unwrap();
        let clean = check(&dir, &required);
        assert!(clean.complete, "{:#?}", clean.issues);

        fs::write(
            dir.join(SHUTDOWN_REPORT_NAME),
            clean_shutdown_report()
                .replace("lifecycle_status=complete", "lifecycle_status=incomplete"),
        )
        .unwrap();
        let incomplete = check(&dir, &required);
        assert!(!incomplete.complete);
        assert!(
            incomplete
                .issues
                .contains(&ReconcileIssue::ShutdownReportedIncomplete)
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn count_checksum_and_endpoint_mismatches_are_precise() {
        let dir = temp_dir("mismatch");
        fs::create_dir(&dir).unwrap();
        let data = records(&[1, 2]);
        let row = write_chunk(&dir, 0, &data);
        let good = manifest(std::slice::from_ref(&row), "complete", None);
        let wrong_count = good.replacen("chunk-0000.arnrou01,2,", "chunk-0000.arnrou01,1,", 1);
        assert!(
            check(&dir, &wrong_count)
                .issues
                .contains(&ReconcileIssue::CountMismatch {
                    file: row.file.clone(),
                    manifest: 1,
                    actual: 2
                })
        );
        let wrong_sum = good.replacen(&format!("{:016x}", row.checksum), "0000000000000000", 1);
        assert!(
            check(&dir, &wrong_sum)
                .issues
                .contains(&ReconcileIssue::ChecksumMismatch(row.file.clone()))
        );
        let mut fields: Vec<_> = good.lines().map(str::to_owned).collect();
        let mut row_fields: Vec<_> = fields[2].split(',').map(str::to_owned).collect();
        row_fields[6] = "99".into();
        fields[2] = row_fields.join(",");
        let wrong_first = fields.join("\n") + "\n";
        assert!(
            check(&dir, &wrong_first)
                .issues
                .contains(&ReconcileIssue::FirstKeyMismatch(row.file.clone()))
        );
        let mut fields: Vec<_> = good.lines().map(str::to_owned).collect();
        let mut row_fields: Vec<_> = fields[2].split(',').map(str::to_owned).collect();
        row_fields[10] = "99".into();
        fields[2] = row_fields.join(",");
        let wrong_last = fields.join("\n") + "\n";
        assert!(
            check(&dir, &wrong_last)
                .issues
                .contains(&ReconcileIssue::LastKeyMismatch(row.file.clone()))
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_and_duplicate_manifest_references_are_precise() {
        let dir = temp_dir("missing-duplicate");
        fs::create_dir(&dir).unwrap();
        let data = records(&[1]);
        let row = write_chunk(&dir, 0, &data);
        let missing = manifest(
            &[Row {
                file: "chunk-0001.arnrou01".into(),
                index: 1,
                ..row.clone()
            }],
            "incomplete",
            None,
        );
        assert!(
            check(&dir, &missing)
                .issues
                .contains(&ReconcileIssue::MissingChunk("chunk-0001.arnrou01".into()))
        );
        assert!(
            check(&dir, &missing)
                .issues
                .contains(&ReconcileIssue::UnreferencedChunk(
                    "chunk-0000.arnrou01".into()
                ))
        );
        let duplicated = manifest(&[row.clone(), row.clone()], "incomplete", None);
        assert!(check(&dir, &duplicated).issues.contains(
            &ReconcileIssue::DuplicateManifestReference(row.file.clone())
        ));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn duplicate_observations_and_out_of_order_chunks_are_precise() {
        let dir = temp_dir("ordering");
        fs::create_dir(&dir).unwrap();
        let repeated = records(&[1]);
        let first = write_chunk(&dir, 0, &repeated);
        let second = write_chunk(&dir, 1, &repeated);
        let text = manifest(&[first.clone(), second.clone()], "incomplete", None);
        assert!(
            check(&dir, &text)
                .issues
                .contains(&ReconcileIssue::DuplicateObservationKey {
                    file: second.file.clone(),
                    tick: 1
                })
        );
        fs::remove_dir_all(dir).unwrap();

        let dir = temp_dir("out-of-order");
        fs::create_dir(&dir).unwrap();
        let later = records(&[2]);
        let row0 = write_chunk(&dir, 0, &later);
        let earlier = records(&[1]);
        let row1 = write_chunk(&dir, 1, &earlier);
        let text = manifest(&[row0.clone(), row1.clone()], "incomplete", None);
        assert!(
            check(&dir, &text)
                .issues
                .iter()
                .any(|issue| matches!(issue, ReconcileIssue::OutOfOrderObservation { .. }))
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_empty_truncated_partial_and_unreferenced_files_are_reported() {
        let dir = temp_dir("file-classes");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("chunk-0000.arnrou01"), []).unwrap();
        let empty_row = Row {
            file: "chunk-0000.arnrou01".into(),
            index: 0,
            records: 1,
            checksum: 0,
            gap_before: false,
            first: RouteEvidenceKey {
                abi_version: 2,
                generation: 2,
                round_number: 2,
                capture_tick: 1,
                simulation_time_bits: 0.0_f64.to_bits(),
            },
            last: RouteEvidenceKey {
                abi_version: 2,
                generation: 2,
                round_number: 2,
                capture_tick: 1,
                simulation_time_bits: 0.0_f64.to_bits(),
            },
        };
        let text = manifest(std::slice::from_ref(&empty_row), "incomplete", None);
        assert!(
            check(&dir, &text)
                .issues
                .contains(&ReconcileIssue::EmptyChunk(empty_row.file.clone()))
        );

        fs::write(dir.join("chunk-0000.arnrou01"), b"ARNROU01").unwrap();
        let text = manifest(std::slice::from_ref(&empty_row), "incomplete", None);
        assert!(
            check(&dir, &text)
                .issues
                .contains(&ReconcileIssue::CorruptChunk(empty_row.file.clone()))
        );

        fs::write(dir.join("chunk-0000.arnrou01"), []).unwrap();
        fs::write(dir.join("chunk-0000.arnrou01.partial"), []).unwrap();
        let report = check(&dir, &text);
        assert!(report.issues.contains(&ReconcileIssue::EmptyPartialChunk(
            "chunk-0000.arnrou01.partial".into()
        )));
        assert!(report.issues.contains(&ReconcileIssue::PartialChunk {
            file: "chunk-0000.arnrou01.partial".into(),
            bytes: 0
        }));
        fs::write(dir.join("write-errors-v1.csv.partial"), b"partial").unwrap();
        assert!(
            check(&dir, &text)
                .issues
                .contains(&ReconcileIssue::PartialWriteErrorReport)
        );
        fs::remove_file(dir.join("write-errors-v1.csv.partial")).unwrap();
        fs::write(dir.join("write-errors-v1.csv"), b"# schema=1\n").unwrap();
        assert!(
            check(&dir, &text)
                .issues
                .contains(&ReconcileIssue::WriteErrorReportPresent)
        );

        let good = records(&[1, 2]);
        let row = write_chunk(&dir, 1, &good);
        let text = manifest(std::slice::from_ref(&empty_row), "incomplete", None);
        let report = check(&dir, &text);
        assert!(
            report
                .issues
                .contains(&ReconcileIssue::UnreferencedChunk(row.file.clone()))
        );
        assert!(
            report
                .issues
                .contains(&ReconcileIssue::HeaderRecoveredCountMismatch {
                    header: 1,
                    recovered: 2,
                })
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn loss_gap_and_incomplete_status_are_not_complete() {
        let dir = temp_dir("gap");
        fs::create_dir(&dir).unwrap();
        let data = records(&[1]);
        let mut row = write_chunk(&dir, 0, &data);
        row.gap_before = true;
        let text = manifest(std::slice::from_ref(&row), "incomplete", None);
        let report = check(&dir, &text);
        assert!(!report.complete);
        assert!(report.issues.contains(&ReconcileIssue::LossGap(row.file)));
        assert!(report.issues.contains(&ReconcileIssue::DeclaredIncomplete));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn legacy_manifest_without_status_is_unverified_not_complete() {
        let dir = temp_dir("legacy-status");
        fs::create_dir(&dir).unwrap();
        let data = records(&[1]);
        let row = write_chunk(&dir, 0, &data);
        let text = manifest(std::slice::from_ref(&row), "complete", None).replacen(
            " capture_status=complete",
            "",
            1,
        );
        let report = check(&dir, &text);
        assert!(!report.complete);
        assert!(
            report
                .issues
                .contains(&ReconcileIssue::ManifestStatusMissing)
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
