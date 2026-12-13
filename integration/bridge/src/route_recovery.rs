//! Non-destructive offline recovery of readback-verified route chunks.
//!
//! Recovery always writes to a new destination and always marks the result
//! incomplete. It never modifies, removes, or overwrites source evidence.

use crate::{
    observation::{MAX_OBSERVATION_PLAYERS, MAX_OBSERVATION_WALLS},
    route_input::RouteEvidenceKey,
    route_reconcile::{
        MANIFEST_NAME, MAX_CHUNKS, ManifestHeader, ReconcileIssue, ReconciliationReport, Row,
        ShutdownEvidence, parse_file_index, parse_manifest, reconcile_capture_dir, render_manifest,
        shutdown_evidence,
    },
    route_sequence::{OwnedRecord, read_sequence, validate_next},
};
use std::{
    collections::HashSet,
    error::Error,
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, BufReader, Read, Write},
    path::{Path, PathBuf},
};

const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const MAX_RECORDS_PER_CHUNK: usize = 16;
const MAX_CHUNK_BYTES: u64 = 20
    + MAX_RECORDS_PER_CHUNK as u64
        * (12 + 256 + MAX_OBSERVATION_WALLS as u64 * 48 + MAX_OBSERVATION_PLAYERS as u64 * 80);
const MAX_RECOVERY_WARNINGS: usize = MAX_CHUNKS * 4 + 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecoveryError {
    DestinationExists,
    SameSourceAndDestination,
    DestinationInsideSource,
    ManifestTooLarge,
    MalformedManifest(String),
    ManifestTotalsMismatch,
    DuplicateManifestReference(String),
    ManifestRowsOutOfOrder,
    DuplicateObservationKey {
        file: String,
        tick: u64,
    },
    OutOfOrderObservation {
        file: String,
        tick: u64,
    },
    NoVerifiedChunks(Vec<RecoveryWarning>),
    OutputReconciliation(Vec<ReconcileIssue>),
    Io {
        operation: &'static str,
        message: String,
    },
}

impl fmt::Display for RecoveryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{self:?}")
    }
}

impl Error for RecoveryError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryWarning {
    pub file: String,
    pub reason: String,
}

#[derive(Clone, Debug)]
pub struct RecoveryResult {
    pub destination: PathBuf,
    pub recovered_chunks: usize,
    pub recovered_records: u64,
    pub warnings: Vec<RecoveryWarning>,
    pub reconciliation: ReconciliationReport,
}

struct Candidate {
    row: Row,
    source: PathBuf,
}

fn io_failure(operation: &'static str, error: impl fmt::Display) -> RecoveryError {
    RecoveryError::Io {
        operation,
        message: error.to_string(),
    }
}

fn read_bounded_manifest(path: &Path) -> Result<String, RecoveryError> {
    let metadata = fs::metadata(path).map_err(|error| io_failure("manifest_metadata", error))?;
    if metadata.len() > MAX_MANIFEST_BYTES {
        return Err(RecoveryError::ManifestTooLarge);
    }
    fs::read_to_string(path).map_err(|error| io_failure("manifest_read", error))
}

fn decode_chunk(path: &Path) -> Result<(Vec<OwnedRecord>, u64), String> {
    let metadata = fs::metadata(path).map_err(|error| error.to_string())?;
    if metadata.len() > MAX_CHUNK_BYTES {
        return Err("chunk exceeds recovery byte limit".into());
    }
    let mut header = [0_u8; 12];
    File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .map_err(|error| error.to_string())?;
    if &header[..8] != b"ARNROU01" {
        return Err("invalid ARNROU01 magic".into());
    }
    let count = u32::from_le_bytes(header[8..12].try_into().expect("fixed header")) as usize;
    if !(1..=MAX_RECORDS_PER_CHUNK).contains(&count) {
        return Err("record count outside writer chunk bound".into());
    }
    read_sequence(&mut BufReader::new(
        File::open(path).map_err(|error| error.to_string())?,
    ))
    .map_err(|error| error.to_string())
}

fn push_warning(
    warnings: &mut Vec<RecoveryWarning>,
    file: impl Into<String>,
    reason: impl Into<String>,
) {
    if warnings.len() < MAX_RECOVERY_WARNINGS {
        warnings.push(RecoveryWarning {
            file: file.into(),
            reason: reason.into(),
        });
    }
}

fn matches_row(row: &Row, records: &[OwnedRecord], checksum: u64) -> bool {
    records.len() == row.records
        && checksum == row.checksum
        && records
            .first()
            .is_some_and(|record| record.key() == row.first)
        && records
            .last()
            .is_some_and(|record| record.key() == row.last)
}

fn create_new_copy(source: &Path, target: &Path) -> io::Result<()> {
    let mut input = File::open(source)?;
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)?;
    io::copy(&mut input, &mut output)?;
    output.sync_all()
}

fn write_new_manifest(directory: &Path, text: &str) -> io::Result<()> {
    let partial = directory.join(format!("{MANIFEST_NAME}.partial"));
    let final_path = directory.join(MANIFEST_NAME);
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)?;
    output.write_all(text.as_bytes())?;
    output.sync_all()?;
    drop(output);
    if fs::read_to_string(&partial)? != text {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery manifest readback mismatch",
        ));
    }
    if final_path.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "recovery manifest collision",
        ));
    }
    fs::rename(partial, final_path)
}

fn write_recovery_report(directory: &Path, warnings: &[RecoveryWarning]) -> io::Result<()> {
    let partial = directory.join("recovery-report-v1.csv.partial");
    let final_path = directory.join("recovery-report-v1.csv");
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)?;
    output.write_all(b"# schema=1 recovery_status=incomplete\nfile,reason\n")?;
    for warning in warnings {
        let file = warning.file.replace('"', "\"\"").replace(['\r', '\n'], " ");
        let reason = warning
            .reason
            .replace('"', "\"\"")
            .replace(['\r', '\n'], " ");
        writeln!(output, "\"{file}\",\"{reason}\"")?;
    }
    output.sync_all()?;
    drop(output);
    if final_path.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "recovery report collision",
        ));
    }
    fs::rename(partial, final_path)
}

fn derive_rows_without_manifest(
    source: &Path,
    warnings: &mut Vec<RecoveryWarning>,
) -> Result<Vec<Row>, RecoveryError> {
    let mut rows = Vec::new();
    let mut scanned = 0_usize;
    for entry in fs::read_dir(source).map_err(|error| io_failure("source_scan", error))? {
        scanned += 1;
        if scanned > MAX_CHUNKS * 4 {
            return Err(RecoveryError::ManifestTooLarge);
        }
        let entry = entry.map_err(|error| io_failure("source_scan_entry", error))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("chunk-") {
            continue;
        }
        if name.ends_with(".arnrou01.partial") {
            push_warning(
                warnings,
                name,
                "unmanifested partial is preserved but cannot be promoted without a source manifest row",
            );
            continue;
        }
        let Some(index) = parse_file_index(&name) else {
            push_warning(warnings, name, "unrecognized chunk filename");
            continue;
        };
        if index >= MAX_CHUNKS {
            push_warning(warnings, name, "chunk index exceeds recovery capacity");
            continue;
        }
        let (records, checksum) = match decode_chunk(&entry.path()) {
            Ok(decoded) => decoded,
            Err(reason) => {
                push_warning(
                    warnings,
                    name,
                    format!("final chunk failed readback verification: {reason}"),
                );
                continue;
            }
        };
        rows.push(Row {
            file: name,
            index,
            records: records.len(),
            checksum,
            gap_before: false,
            first: records
                .first()
                .expect("verified sequence is nonempty")
                .key(),
            last: records.last().expect("verified sequence is nonempty").key(),
        });
    }
    rows.sort_by_key(|row| row.index);
    if rows.windows(2).any(|pair| pair[1].index == pair[0].index) {
        return Err(RecoveryError::DuplicateManifestReference(
            "duplicate chunk index".into(),
        ));
    }
    if let (Some(first), Some(last)) = (rows.first(), rows.last()) {
        let present = rows.iter().map(|row| row.index).collect::<HashSet<_>>();
        for index in first.index..=last.index {
            if !present.contains(&index) {
                push_warning(
                    warnings,
                    format!("chunk-{index:04}.arnrou01"),
                    "source final chunk index is missing",
                );
            }
        }
    }
    Ok(rows)
}

/// Copy only chunks that pass bounded sequence verification and, when a source
/// manifest exists, match its row into a fresh directory. The output is always
/// incomplete: a recovered subset cannot prove queued or unwritten records never existed.
pub fn recover_verified_chunks(
    source: &Path,
    destination: &Path,
) -> Result<RecoveryResult, RecoveryError> {
    if source == destination {
        return Err(RecoveryError::SameSourceAndDestination);
    }
    if destination.exists() {
        return Err(RecoveryError::DestinationExists);
    }
    let source_canonical = source
        .canonicalize()
        .map_err(|error| io_failure("source_directory", error))?;
    let destination_parent = destination.parent().unwrap_or_else(|| Path::new("."));
    let destination_parent = destination_parent
        .canonicalize()
        .map_err(|error| io_failure("destination_parent", error))?;
    let destination_candidate = destination_parent.join(
        destination
            .file_name()
            .ok_or(RecoveryError::SameSourceAndDestination)?,
    );
    if destination_candidate.starts_with(&source_canonical) {
        return Err(RecoveryError::DestinationInsideSource);
    }
    let final_manifest = source.join(MANIFEST_NAME);
    let partial_manifest = source.join(format!("{MANIFEST_NAME}.partial"));
    let mut warnings = Vec::with_capacity(MAX_RECOVERY_WARNINGS);
    push_warning(
        &mut warnings,
        "*",
        "recovered output is intentionally incomplete; original shutdown and unwritten records cannot be proven",
    );
    match shutdown_evidence(source) {
        ShutdownEvidence::Complete => push_warning(
            &mut warnings,
            "recorder-shutdown-v1.csv",
            "source has a valid clean-shutdown receipt; recovered output remains incomplete",
        ),
        ShutdownEvidence::Incomplete(reason) => push_warning(
            &mut warnings,
            "recorder-shutdown-v1.csv",
            format!("source reports an incomplete shutdown: {reason}"),
        ),
        ShutdownEvidence::Missing => push_warning(
            &mut warnings,
            "recorder-shutdown-v1.csv",
            "shutdown receipt is missing; clean termination is unverified",
        ),
        ShutdownEvidence::Partial => push_warning(
            &mut warnings,
            "recorder-shutdown-v1.csv.partial",
            "shutdown receipt is partial; clean termination is unverified",
        ),
        ShutdownEvidence::Malformed(reason) => push_warning(
            &mut warnings,
            "recorder-shutdown-v1.csv",
            format!("shutdown receipt is malformed: {reason}"),
        ),
        ShutdownEvidence::Legacy => push_warning(
            &mut warnings,
            "recorder-shutdown-v1.csv",
            "shutdown receipt uses an unknown version; clean termination is unverified",
        ),
    }
    let has_final_manifest = final_manifest.is_file();
    let has_partial_manifest = partial_manifest.is_file();
    let rows = if has_final_manifest || has_partial_manifest {
        let (manifest_path, used_partial) = if has_final_manifest {
            (final_manifest, false)
        } else {
            (partial_manifest.clone(), true)
        };
        let manifest_text = read_bounded_manifest(&manifest_path)?;
        let (header, rows) =
            parse_manifest(&manifest_text).map_err(RecoveryError::MalformedManifest)?;
        if header.provenance_required {
            push_warning(
                &mut warnings,
                MANIFEST_NAME,
                "source provenance binding was not copied; recovered output remains provenance-unverified",
            );
        } else {
            push_warning(
                &mut warnings,
                MANIFEST_NAME,
                "source is legacy and has no verifiable capture provenance",
            );
        }
        if rows.is_empty() {
            return Err(RecoveryError::NoVerifiedChunks(warnings));
        }
        let manifest_record_total = rows
            .iter()
            .fold(0_u64, |total, row| total.saturating_add(row.records as u64));
        if header.chunks != rows.len() || header.written != manifest_record_total {
            return Err(RecoveryError::ManifestTotalsMismatch);
        }
        if header.status.is_none() {
            push_warning(
                &mut warnings,
                MANIFEST_NAME,
                "legacy manifest has no capture completeness marker",
            );
        } else if header.status.as_deref() != Some("complete")
            && header.status.as_deref() != Some("incomplete")
        {
            push_warning(
                &mut warnings,
                MANIFEST_NAME,
                "source manifest has an unknown capture status",
            );
        }
        if used_partial {
            push_warning(
                &mut warnings,
                format!("{MANIFEST_NAME}.partial"),
                "using staged manifest; original final rename did not complete",
            );
        }
        if has_final_manifest && has_partial_manifest {
            push_warning(
                &mut warnings,
                format!("{MANIFEST_NAME}.partial"),
                "additional staged manifest preserved in source and not used",
            );
        }
        rows
    } else {
        push_warning(
            &mut warnings,
            MANIFEST_NAME,
            "source manifest is missing; rows will be derived only from final-named chunks that pass readback verification",
        );
        let rows = derive_rows_without_manifest(source, &mut warnings)?;
        if rows.is_empty() {
            return Err(RecoveryError::NoVerifiedChunks(warnings));
        }
        rows
    };
    if rows.windows(2).any(|pair| pair[1].index <= pair[0].index) {
        return Err(RecoveryError::ManifestRowsOutOfOrder);
    }
    let mut row_indices = HashSet::new();
    for row in &rows {
        if !row_indices.insert(row.index) {
            return Err(RecoveryError::DuplicateManifestReference(row.file.clone()));
        }
    }

    let mut candidates = Vec::new();
    let mut seen_keys = HashSet::new();
    let mut previous: Option<RouteEvidenceKey> = None;
    for row in rows {
        if row.records == 0 || row.records > MAX_RECORDS_PER_CHUNK {
            push_warning(
                &mut warnings,
                row.file,
                "manifest record count exceeds the writer's per-chunk bound",
            );
            continue;
        }
        let final_path = source.join(&row.file);
        let partial_path = source.join(format!("{}.partial", row.file));
        if !final_path.is_file() && !partial_path.is_file() {
            push_warning(
                &mut warnings,
                row.file,
                "manifest-referenced chunk is missing",
            );
            continue;
        }
        let mut verified = None;
        for (candidate_path, is_partial) in [(&final_path, false), (&partial_path, true)] {
            if !candidate_path.is_file() {
                continue;
            }
            let decoded = match decode_chunk(candidate_path) {
                Ok(decoded) => decoded,
                Err(reason) => {
                    push_warning(
                        &mut warnings,
                        row.file.clone(),
                        format!(
                            "{} candidate failed sequence verification: {reason}",
                            if is_partial { "partial" } else { "final" }
                        ),
                    );
                    continue;
                }
            };
            if !matches_row(&row, &decoded.0, decoded.1) {
                push_warning(
                    &mut warnings,
                    row.file.clone(),
                    format!(
                        "{} candidate count, checksum, or endpoint key does not match the manifest",
                        if is_partial { "partial" } else { "final" }
                    ),
                );
                continue;
            }
            verified = Some((candidate_path.to_path_buf(), is_partial, decoded));
            break;
        }
        let Some((candidate_path, selected_partial, (records, _checksum))) = verified else {
            continue;
        };
        for record in &records {
            let key = record.key();
            let identity = (
                key.abi_version,
                key.generation,
                key.round_number,
                key.capture_tick,
                key.simulation_time_bits,
            );
            if !seen_keys.insert(identity) {
                return Err(RecoveryError::DuplicateObservationKey {
                    file: row.file,
                    tick: key.capture_tick,
                });
            }
            if validate_next(previous, key).is_err() {
                return Err(RecoveryError::OutOfOrderObservation {
                    file: row.file,
                    tick: key.capture_tick,
                });
            }
            previous = Some(key);
        }
        let partial_exists = partial_path.is_file();
        if selected_partial {
            push_warning(
                &mut warnings,
                format!("{}.partial", row.file),
                "verified partial is retained in the source; its bytes are copied once under a final name in recovery output",
            );
        } else if partial_exists {
            let detail = match decode_chunk(&partial_path) {
                Ok((partial_records, partial_checksum))
                    if matches_row(&row, &partial_records, partial_checksum) =>
                {
                    "additional verified partial preserved in source; not copied to avoid duplicate records"
                }
                Ok(_) => {
                    "mismatched partial preserved in source; not copied to avoid duplicate records"
                }
                Err(_) => {
                    "corrupt partial preserved in source; not copied to avoid duplicate records"
                }
            };
            push_warning(&mut warnings, format!("{}.partial", row.file), detail);
        }
        candidates.push(Candidate {
            row,
            source: candidate_path,
        });
    }
    if candidates.is_empty() {
        return Err(RecoveryError::NoVerifiedChunks(warnings));
    }

    fs::create_dir(destination).map_err(|error| io_failure("destination_create", error))?;
    let mut output_rows = Vec::with_capacity(candidates.len());
    let mut total_records = 0_u64;
    let mut previous_index = None;
    for candidate in &candidates {
        let output_file = format!("chunk-{:04}.arnrou01", output_rows.len());
        let target = destination.join(&output_file);
        create_new_copy(&candidate.source, &target)
            .map_err(|error| io_failure("verified_chunk_copy", error))?;
        let (records, checksum) = decode_chunk(&target)
            .map_err(|reason| io_failure("recovered_chunk_readback", reason))?;
        if !matches_row(&candidate.row, &records, checksum) {
            return Err(io_failure(
                "recovered_chunk_verification",
                "copied chunk no longer matches its source manifest row",
            ));
        }
        let first = records
            .first()
            .expect("verified sequence is nonempty")
            .key();
        let last = records.last().expect("verified sequence is nonempty").key();
        let gap = output_rows.is_empty()
            || candidate.row.gap_before
            || previous_index.is_some_and(|index| candidate.row.index != index + 1);
        output_rows.push((output_file, records.len(), checksum, gap, first, last));
        total_records = total_records.saturating_add(records.len() as u64);
        previous_index = Some(candidate.row.index);
    }
    let header = ManifestHeader {
        capture_complete: false,
        shutdown_report_required: false,
        segment_receipts_required: false,
        accepted: total_records,
        rejected: 0,
        queue_full: 0,
        written: total_records,
        dropped: 0,
        capacity_drops: 0,
        write_errors: 0,
        worker_failed: 0,
        provenance: None,
    };
    let manifest = render_manifest(&header, &output_rows);
    write_new_manifest(destination, &manifest)
        .map_err(|error| io_failure("recovery_manifest_finalize", error))?;
    write_recovery_report(destination, &warnings)
        .map_err(|error| io_failure("recovery_report_finalize", error))?;
    let reconciliation = reconcile_capture_dir(destination);
    if !reconciliation.structurally_consistent() {
        return Err(RecoveryError::OutputReconciliation(reconciliation.issues));
    }
    if reconciliation.complete {
        return Err(RecoveryError::OutputReconciliation(vec![
            ReconcileIssue::ContradictoryCompleteStatus,
        ]));
    }
    Ok(RecoveryResult {
        destination: destination.to_path_buf(),
        recovered_chunks: output_rows.len(),
        recovered_records: total_records,
        warnings,
        reconciliation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        observation::ArenaObservation,
        observation::{
            ARENA_OBSERVATION_ABI_VERSION, ArenaBounds, ArenaCoord, ArenaGameState,
            ArenaPlayerState, ArenaWallSegment,
        },
        route_sequence::write_sequence,
    };
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Fixture {
        walls: Vec<ArenaWallSegment>,
        players: Vec<ArenaPlayerState>,
    }

    impl Fixture {
        fn record(tick: u64) -> OwnedRecord {
            let corners = [(0.0, 0.0), (64.0, 0.0), (64.0, 64.0), (0.0, 64.0)];
            let walls = (0..4)
                .map(|index| ArenaWallSegment {
                    start: ArenaCoord {
                        x: corners[index].0,
                        y: corners[index].1,
                    },
                    end: ArenaCoord {
                        x: corners[(index + 1) % 4].0,
                        y: corners[(index + 1) % 4].1,
                    },
                    height: 1.0,
                    obstacle: 1,
                    owner_id: 0,
                    team_id: 0,
                    creation_tick: 0,
                    segment_id: index as u64 + 1,
                })
                .collect();
            let players = vec![ArenaPlayerState {
                player_id: 1,
                team_id: 0,
                position: ArenaCoord { x: 32.0, y: 32.0 },
                direction: ArenaCoord { x: 1.0, y: 0.0 },
                speed: 10.0,
                face_index: 0,
                flags: 0xb,
                round_number: 1,
                last_turn_tick: 0,
                reserved: [(tick as f64 / 10.0).to_bits(), 0, 0],
            }];
            let fixture = Fixture { walls, players };
            let observation = ArenaObservation {
                abi_version: ARENA_OBSERVATION_ABI_VERSION,
                generation: 1,
                capture_tick: tick,
                bounds: ArenaBounds {
                    min: ArenaCoord { x: 0.0, y: 0.0 },
                    max: ArenaCoord { x: 64.0, y: 64.0 },
                },
                game_state: ArenaGameState {
                    round_number: 1,
                    round_tick: tick,
                    game_mode: 0,
                    alive_players: 1,
                    total_players: 1,
                    arena_area: 4096.0,
                    reserved: [0; 4],
                },
                walls: fixture.walls.as_ptr(),
                wall_count: fixture.walls.len(),
                players: fixture.players.as_ptr(),
                player_count: fixture.players.len(),
                reserved: [(tick as f64 / 10.0).to_bits(), 0, 0, 0],
            };
            // SAFETY: the fixture owns both arrays through the synchronous copy.
            unsafe { OwnedRecord::from_observation(&observation) }.unwrap()
        }
    }

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "route-recovery-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn create_chunk(dir: &Path, index: usize, ticks: &[u64], partial: bool) -> Row {
        let records = ticks
            .iter()
            .map(|tick| Fixture::record(*tick))
            .collect::<Vec<_>>();
        let mut bytes = Vec::new();
        let checksum = write_sequence(&mut bytes, &records).unwrap();
        let name = format!("chunk-{index:04}.arnrou01");
        fs::write(
            dir.join(if partial {
                format!("{name}.partial")
            } else {
                name.clone()
            }),
            bytes,
        )
        .unwrap();
        Row {
            file: name,
            index,
            records: records.len(),
            checksum,
            gap_before: false,
            first: records.first().unwrap().key(),
            last: records.last().unwrap().key(),
        }
    }

    fn manifest(rows: &[Row]) -> String {
        let entries = rows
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
        render_manifest(
            &ManifestHeader {
                capture_complete: false,
                shutdown_report_required: false,
                segment_receipts_required: false,
                accepted: total,
                rejected: 0,
                queue_full: 0,
                written: total,
                dropped: 1,
                capacity_drops: 0,
                write_errors: 1,
                worker_failed: 0,
                provenance: None,
            },
            &entries,
        )
    }

    #[test]
    fn recovers_only_manifest_verified_chunks_into_new_incomplete_directory() {
        let source = temp("source");
        let destination = temp("recovered");
        fs::create_dir(&source).unwrap();
        let row0 = create_chunk(&source, 0, &[1, 2], false);
        let row1 = create_chunk(&source, 1, &[3], true);
        fs::write(source.join(MANIFEST_NAME), manifest(&[row0, row1])).unwrap();

        let recovered = recover_verified_chunks(&source, &destination).unwrap();
        assert_eq!(recovered.recovered_chunks, 2);
        assert_eq!(recovered.recovered_records, 3);
        assert!(!recovered.reconciliation.complete);
        assert!(recovered.reconciliation.structurally_consistent());
        assert!(destination.join("chunk-0000.arnrou01").exists());
        assert!(destination.join("chunk-0001.arnrou01").exists());
        assert!(!destination.join("chunk-0001.arnrou01.partial").exists());
        assert!(source.join("chunk-0001.arnrou01.partial").exists());
        assert!(recovered.warnings.iter().any(|warning| {
            warning.file == "chunk-0001.arnrou01.partial"
                && warning.reason.contains("copied once under a final name")
        }));
        let final_report = reconcile_capture_dir(&destination);
        assert!(!final_report.complete);
        assert!(
            final_report
                .issues
                .contains(&ReconcileIssue::DeclaredIncomplete)
        );
        assert!(
            final_report
                .issues
                .contains(&ReconcileIssue::LossGap("chunk-0000.arnrou01".into()))
        );
        assert!(
            fs::read_to_string(destination.join("recovery-report-v1.csv"))
                .unwrap()
                .contains("intentionally incomplete")
        );
        assert!(recover_verified_chunks(&source, &destination).is_err());
        fs::remove_dir_all(source).unwrap();
        fs::remove_dir_all(destination).unwrap();
    }

    #[test]
    fn rejects_duplicate_keys_before_creating_recovery_output() {
        let source = temp("duplicate-source");
        let destination = temp("duplicate-output");
        fs::create_dir(&source).unwrap();
        let row0 = create_chunk(&source, 0, &[1], false);
        let row1 = create_chunk(&source, 1, &[1], false);
        fs::write(source.join(MANIFEST_NAME), manifest(&[row0, row1])).unwrap();
        assert!(matches!(
            recover_verified_chunks(&source, &destination),
            Err(RecoveryError::DuplicateObservationKey { tick: 1, .. })
        ));
        assert!(!destination.exists());
        fs::remove_dir_all(source).unwrap();
    }

    #[test]
    fn refuses_to_recover_a_chunk_that_does_not_match_manifest_checksum() {
        let source = temp("mismatch-source");
        let destination = temp("mismatch-output");
        fs::create_dir(&source).unwrap();
        let row = create_chunk(&source, 0, &[1], false);
        let good = manifest(std::slice::from_ref(&row));
        let mismatched = good.replacen(&format!("{:016x}", row.checksum), "0000000000000000", 1);
        fs::write(source.join(MANIFEST_NAME), mismatched).unwrap();
        assert!(matches!(
            recover_verified_chunks(&source, &destination),
            Err(RecoveryError::NoVerifiedChunks(_))
        ));
        assert!(!destination.exists());
        fs::remove_dir_all(source).unwrap();
    }

    #[test]
    fn corrupt_and_zero_byte_partials_are_reported_while_valid_neighbors_recover() {
        let source = temp("corrupt-source");
        let destination = temp("corrupt-output");
        fs::create_dir(&source).unwrap();
        let good = create_chunk(&source, 0, &[1], false);
        let corrupt = create_chunk(&source, 1, &[2], true);
        let later = create_chunk(&source, 2, &[3], false);
        let empty = create_chunk(&source, 3, &[4], true);
        fs::write(
            source.join("chunk-0001.arnrou01.partial"),
            b"corrupt partial bytes",
        )
        .unwrap();
        fs::write(source.join("chunk-0003.arnrou01.partial"), []).unwrap();
        fs::write(
            source.join(MANIFEST_NAME),
            manifest(&[good, corrupt, later, empty]),
        )
        .unwrap();
        let result = recover_verified_chunks(&source, &destination).unwrap();
        assert_eq!(result.recovered_chunks, 2);
        assert_eq!(result.recovered_records, 2);
        assert!(result.warnings.iter().any(|warning| {
            warning.file == "chunk-0001.arnrou01"
                && warning
                    .reason
                    .contains("partial candidate failed sequence verification")
        }));
        assert!(result.warnings.iter().any(|warning| {
            warning.file == "chunk-0003.arnrou01"
                && warning
                    .reason
                    .contains("partial candidate failed sequence verification")
        }));
        assert!(destination.join("chunk-0000.arnrou01").exists());
        assert!(destination.join("chunk-0001.arnrou01").exists());
        assert!(!destination.join("chunk-0002.arnrou01").exists());
        assert!(!result.reconciliation.complete);
        assert!(result.reconciliation.structurally_consistent());
        assert!(
            result
                .reconciliation
                .issues
                .contains(&ReconcileIssue::LossGap("chunk-0001.arnrou01".into()))
        );
        fs::remove_dir_all(source).unwrap();
        fs::remove_dir_all(destination).unwrap();
    }

    #[test]
    fn uses_manifest_matching_partial_when_final_name_is_corrupt() {
        let source = temp("fallback-source");
        let destination = temp("fallback-output");
        fs::create_dir(&source).unwrap();
        let row = create_chunk(&source, 0, &[1], true);
        fs::write(source.join(&row.file), b"corrupt final bytes").unwrap();
        fs::write(
            source.join(MANIFEST_NAME),
            manifest(std::slice::from_ref(&row)),
        )
        .unwrap();

        let result = recover_verified_chunks(&source, &destination).unwrap();
        assert_eq!(result.recovered_chunks, 1);
        assert_eq!(result.recovered_records, 1);
        assert!(result.warnings.iter().any(|warning| {
            warning.file == row.file && warning.reason.contains("final candidate failed")
        }));
        assert!(result.reconciliation.structurally_consistent());
        assert!(!result.reconciliation.complete);
        let (records, _) = decode_chunk(&destination.join(row.file)).unwrap();
        assert_eq!(records[0].key().capture_tick, 1);
        fs::remove_dir_all(source).unwrap();
        fs::remove_dir_all(destination).unwrap();
    }

    #[test]
    fn refuses_missing_manifest_and_destination_collision_without_overwrite() {
        let source = temp("collision-source");
        let destination = temp("collision-output");
        fs::create_dir(&source).unwrap();
        match recover_verified_chunks(&source, &destination) {
            Err(RecoveryError::NoVerifiedChunks(warnings)) => {
                assert!(
                    warnings.iter().any(|warning| warning.file == MANIFEST_NAME
                        && warning.reason.contains("missing"))
                )
            }
            other => panic!("expected missing-manifest recovery refusal, got {other:?}"),
        }
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("keep.txt"), b"keep").unwrap();
        assert!(matches!(
            recover_verified_chunks(&source, &destination),
            Err(RecoveryError::DestinationExists)
        ));
        assert_eq!(fs::read(destination.join("keep.txt")).unwrap(), b"keep");
        let nested = source.join("recovery-output");
        assert!(matches!(
            recover_verified_chunks(&source, &nested),
            Err(RecoveryError::DestinationInsideSource)
        ));
        assert!(!nested.exists());
        fs::remove_dir_all(source).unwrap();
        fs::remove_dir_all(destination).unwrap();
    }

    #[test]
    fn recovers_verified_final_files_without_manifest_but_never_partial_files() {
        let source = temp("orphan-source");
        let destination = temp("orphan-output");
        fs::create_dir(&source).unwrap();
        create_chunk(&source, 0, &[1], false);
        create_chunk(&source, 1, &[2], true);
        let result = recover_verified_chunks(&source, &destination).unwrap();
        assert_eq!(result.recovered_chunks, 1);
        assert_eq!(result.recovered_records, 1);
        assert!(result.warnings.iter().any(|warning| {
            warning.file == MANIFEST_NAME && warning.reason.contains("missing")
        }));
        assert!(result.warnings.iter().any(|warning| {
            warning.file.ends_with(".partial") && warning.reason.contains("cannot be promoted")
        }));
        assert!(destination.join("chunk-0000.arnrou01").exists());
        assert!(!destination.join("chunk-0001.arnrou01").exists());
        assert!(source.join("chunk-0001.arnrou01.partial").exists());
        assert!(result.reconciliation.structurally_consistent());
        assert!(!result.reconciliation.complete);
        fs::remove_dir_all(source).unwrap();
        fs::remove_dir_all(destination).unwrap();
    }

    #[test]
    fn validates_a_staged_manifest_then_recovers_to_final_names() {
        let source = temp("staged-source");
        let destination = temp("staged-output");
        fs::create_dir(&source).unwrap();
        let row = create_chunk(&source, 0, &[1], true);
        fs::write(
            source.join(format!("{MANIFEST_NAME}.partial")),
            manifest(&[row]),
        )
        .unwrap();
        let result = recover_verified_chunks(&source, &destination).unwrap();
        assert_eq!(result.recovered_chunks, 1);
        assert!(
            result
                .warnings
                .iter()
                .any(|warning| warning.file == format!("{MANIFEST_NAME}.partial"))
        );
        assert!(destination.join("chunk-0000.arnrou01").exists());
        assert!(destination.join("manifest-v1.csv").exists());
        assert!(!result.reconciliation.complete);
        fs::remove_dir_all(source).unwrap();
        fs::remove_dir_all(destination).unwrap();
    }
}
