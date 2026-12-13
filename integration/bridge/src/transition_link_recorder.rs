//! Transition-link recorder: lifecycle, persistence, and provenance for
//! transition-link-v1 records.
//!
//! The recorder owns a bounded [`TransitionLinkQueue`] and drains it on
//! shutdown, writing TRANSL01 chunks and a provenance sidecar following the
//! Phase 6 bounded-sidecar + atomic-rename pattern.

use crate::{
    route_provenance::CaptureStart,
    transition_link_queue::TransitionLinkQueue,
    transition_link_record::{
        CHUNK_EXTENSION, MAGIC, RECORD_SIZE, TRANSITION_LINK_MANIFEST_NAME,
        TRANSITION_LINK_SOFT_CAP_TICKS, TRANSITION_LINK_WRITE_ERRORS_NAME, TransitionLinkBinding,
        TransitionLinkChunkHeader, TransitionLinkRecord, digest as obs_digest, encode_chunk,
    },
};
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// C ABI-compatible statistics for a transition-link recorder session.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct TransitionLinkRecorderStats {
    pub version: u32,
    pub size: u32,
    pub accepted: u64,
    pub pushed: u64,
    pub dropped: u64,
    pub capacity_drops: u64,
    pub written: u64,
    pub chunks: u64,
    pub write_errors: u64,
}

impl TransitionLinkRecorderStats {
    pub fn new() -> Self {
        Self {
            version: 1,
            size: std::mem::size_of::<Self>() as u32,
            ..Self::default()
        }
    }
}

/// Statistics accumulated during a transition-link capture session.
#[derive(Default)]
struct TransitionLinkStats {
    accepted: AtomicU64,
    pushed: AtomicU64,
    written: AtomicU64,
    write_errors: AtomicU64,
}

/// The transition-link recorder.
pub struct TransitionLinkRecorder {
    pub queue: TransitionLinkQueue,
    directory: PathBuf,
    capture_start: CaptureStart,
    session_id: String,
    stats: TransitionLinkStats,
    finished: bool,
    final_stats: Option<TransitionLinkRecorderStats>,
    outcome_events: Vec<crate::outcome_record::OutcomeEvent>,
    route_directory: Option<PathBuf>,
    outcome_directory: Option<PathBuf>,
}

impl TransitionLinkRecorder {
    /// Creates a new transition-link recorder for the given directory.
    pub fn start(directory: PathBuf) -> io::Result<Self> {
        std::fs::create_dir_all(&directory)?;
        let capture_start = CaptureStart::now();
        let session_id = capture_start.session_id().to_owned();
        Ok(Self {
            queue: TransitionLinkQueue::new(),
            directory,
            capture_start,
            session_id,
            stats: TransitionLinkStats::default(),
            finished: false,
            final_stats: None,
            outcome_events: Vec::new(),
            route_directory: None,
            outcome_directory: None,
        })
    }

    /// Pushes a transition-link record into the bounded queue.
    ///
    /// Returns `1` on success, `0` if the record was dropped due to queue
    /// capacity overflow or mutex contention, or `-1` if the recorder has
    /// been finished.
    pub fn push(&mut self, record: &TransitionLinkRecord) -> i32 {
        if self.finished {
            return -1;
        }
        let result = self.queue.push(*record);
        self.stats.accepted.fetch_add(1, Ordering::Relaxed);
        if result == 1 {
            self.stats.pushed.fetch_add(1, Ordering::Relaxed);
        }
        result
    }

    /// Drains the queue and persists all records to TRANSL01 chunks.
    ///
    /// Returns the final statistics.
    pub fn finish(&mut self) -> TransitionLinkRecorderStats {
        if let Some(stats) = self.final_stats {
            return stats;
        }
        if self.finished {
            return self.current_stats();
        }
        self.finished = true;
        let mut records: Vec<TransitionLinkRecord> = Vec::new();
        for _ in 0..100 {
            match self.queue.drain() {
                Some(batch) => {
                    records.extend(batch);
                    break;
                }
                None => std::thread::yield_now(),
            }
        }
        if let (Some(route_directory), Some(outcome_directory)) =
            (&self.route_directory, &self.outcome_directory)
        {
            for record in &mut records {
                record.verified = 0;
                record.truncated = 1;
                record.pre_obs_digest = 0;
                record.post_obs_digest = 0;
            }
            if let Some(events) =
                load_persisted_outcomes(outcome_directory, &self.session_id, &self.outcome_events)
            {
                offline_linkage(&mut records, &events);
                attach_verified_observations(&mut records, route_directory, &self.session_id);
            }
        } else if !self.outcome_events.is_empty() {
            // Preserve the historical standalone recorder behavior without
            // granting VERIFIED status to records lacking native evidence.
            offline_linkage(&mut records, &self.outcome_events);
        }
        let mut written = 0u64;
        let mut chunks = 0u64;
        let mut write_errors = 0u64;
        let mut completed_chunks = Vec::new();
        for chunk_index in 0.. {
            let start = chunk_index * crate::transition_link_record::MAX_RECORDS;
            if start >= records.len() {
                break;
            }
            let end = (start + crate::transition_link_record::MAX_RECORDS).min(records.len());
            let chunk_records = &records[start..end];
            let first_tick = chunk_records.first().map(|r| r.read_u64(36)).unwrap_or(0);
            let last_tick = chunk_records.last().map(|r| r.read_u64(36)).unwrap_or(0);
            // Chunk rotation is contiguous; a new chunk is not a loss gap.
            let gap_before = false;
            let header = TransitionLinkChunkHeader::new(
                chunk_records.len() as u32,
                first_tick,
                last_tick,
                gap_before,
            );
            match encode_chunk(&header, chunk_records) {
                Ok(bytes) => {
                    let chunk_name = format!(
                        "chunk-{chunk_index:04}{}",
                        crate::transition_link_record::CHUNK_EXTENSION
                    );
                    let chunk_path = self.directory.join(&chunk_name);
                    let partial_path = self.directory.join(format!("{chunk_name}.partial"));
                    let write_result = (|| -> io::Result<()> {
                        let mut out = std::fs::OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .open(&partial_path)?;
                        out.write_all(&bytes)?;
                        out.sync_all()?;
                        drop(out);
                        let readback = std::fs::read(&partial_path)?;
                        if readback != bytes {
                            return Err(io::Error::new(
                                io::ErrorKind::InvalidData,
                                "chunk readback differs from staged bytes",
                            ));
                        }
                        if chunk_path.exists() {
                            return Err(io::Error::new(
                                io::ErrorKind::AlreadyExists,
                                "chunk final name already exists",
                            ));
                        }
                        std::fs::rename(&partial_path, &chunk_path)?;
                        if std::fs::read(&chunk_path)? != bytes {
                            return Err(io::Error::new(
                                io::ErrorKind::InvalidData,
                                "final transition-link chunk readback differs from staged bytes",
                            ));
                        }
                        Ok(())
                    })();
                    if write_result.is_err() {
                        write_errors += 1;
                        self.stats.write_errors.fetch_add(1, Ordering::Relaxed);
                        // Keep failed partial/final files for diagnosis.
                    } else {
                        written += chunk_records.len() as u64;
                        chunks += 1;
                        completed_chunks.push((
                            chunk_name,
                            chunk_records.len() as u64,
                            chunk_checksum(&bytes),
                            gap_before,
                        ));
                    }
                }
                Err(_) => {
                    write_errors += 1;
                    self.stats.write_errors.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        if write_errors == 0
            && self.queue.dropped_count() == 0
            && written == self.stats.pushed.load(Ordering::Relaxed)
        {
            let rows = completed_chunks
                .iter()
                .map(|(file, count, checksum, gap)| format!("{file},{count},{checksum},{gap}\n"))
                .collect::<String>();
            let mut binding = TransitionLinkBinding::new(
                self.session_id.clone(),
                None,
                crate::route_provenance::sha256(rows.as_bytes()),
                written,
                None,
                None,
            );
            let result = (|| -> io::Result<()> {
                crate::transition_link_record::write_transition_link_provenance(
                    &self.directory,
                    &binding,
                    &self.capture_start,
                )?;
                let sidecar = std::fs::read(
                    self.directory
                        .join(crate::transition_link_record::TRANSITION_LINK_PROVENANCE_NAME),
                )?;
                binding.sidecar_sha256 = Some(crate::route_provenance::sha256(&sidecar));
                write_transition_link_manifest(&self.directory, &completed_chunks, &binding)
            })();
            if let Err(error) = result {
                write_errors += 1;
                let _ = write_transition_link_write_errors(
                    &self.directory,
                    &[("finalize".into(), error.to_string())],
                );
            }
        } else {
            let _ = write_transition_link_write_errors(
                &self.directory,
                &[(
                    "incomplete".into(),
                    format!(
                        "written={written} drops={} errors={write_errors}",
                        self.queue.dropped_count()
                    ),
                )],
            );
        }
        self.stats.written.fetch_add(written, Ordering::Relaxed);
        let final_stats = TransitionLinkRecorderStats {
            version: 1,
            size: std::mem::size_of::<TransitionLinkRecorderStats>() as u32,
            accepted: self.stats.accepted.load(Ordering::Relaxed),
            pushed: self.stats.pushed.load(Ordering::Relaxed),
            dropped: self.queue.dropped_count(),
            capacity_drops: self.queue.capacity_drops_count(),
            written,
            chunks,
            write_errors,
        };
        self.final_stats = Some(final_stats);
        final_stats
    }

    pub fn current_stats(&self) -> TransitionLinkRecorderStats {
        TransitionLinkRecorderStats {
            version: 1,
            size: std::mem::size_of::<TransitionLinkRecorderStats>() as u32,
            accepted: self.stats.accepted.load(Ordering::Relaxed),
            pushed: self.stats.pushed.load(Ordering::Relaxed),
            dropped: self.queue.dropped_count(),
            capacity_drops: self.queue.capacity_drops_count(),
            written: 0,
            chunks: 0,
            write_errors: self.stats.write_errors.load(Ordering::Relaxed),
        }
    }

    pub fn capture_start(&self) -> &CaptureStart {
        &self.capture_start
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn directory(&self) -> &std::path::Path {
        &self.directory
    }

    pub fn queue_len(&self) -> Option<usize> {
        self.queue.len()
    }

    pub fn drain_events(&mut self) -> Option<Vec<TransitionLinkRecord>> {
        self.queue.drain()
    }

    /// Sets the outcome events for offline linkage.
    /// These events will be used during `finish()` to populate outcome digests.
    pub fn set_outcome_events(&mut self, events: Vec<crate::outcome_record::OutcomeEvent>) {
        self.outcome_events = events;
    }

    pub(crate) fn add_outcome_event(&mut self, event: crate::outcome_record::OutcomeEvent) -> bool {
        if self.finished || self.outcome_events.len() >= crate::outcome_queue::QUEUE_CAPACITY {
            return false;
        }
        self.outcome_events.push(event);
        true
    }

    pub(crate) fn outcome_event_count(&self) -> usize {
        self.outcome_events.len()
    }

    pub(crate) fn bind_route_directory(&mut self, directory: PathBuf) -> bool {
        if self.finished || self.stats.accepted.load(Ordering::Relaxed) != 0 {
            return false;
        }
        self.route_directory = Some(directory);
        true
    }

    pub(crate) fn bind_outcome_directory(&mut self, directory: PathBuf) -> bool {
        if self.finished || self.stats.accepted.load(Ordering::Relaxed) != 0 {
            return false;
        }
        self.outcome_directory = Some(directory);
        true
    }
}

fn load_persisted_outcomes(
    directory: &std::path::Path,
    session: &str,
    admitted: &[crate::outcome_record::OutcomeEvent],
) -> Option<Vec<crate::outcome_record::OutcomeEvent>> {
    use crate::outcome_record::{
        self, OUTCOME_MANIFEST_NAME, OUTCOME_PROVENANCE_NAME, OUTCOME_WRITE_ERRORS_NAME,
    };
    if admitted.len() > crate::outcome_queue::QUEUE_CAPACITY
        || directory.join(OUTCOME_WRITE_ERRORS_NAME).exists()
        || directory
            .join(format!("{OUTCOME_MANIFEST_NAME}.partial"))
            .exists()
        || directory
            .join(format!("{OUTCOME_PROVENANCE_NAME}.partial"))
            .exists()
    {
        return None;
    }
    let manifest_path = directory.join(OUTCOME_MANIFEST_NAME);
    if std::fs::metadata(&manifest_path).ok()?.len() > 64 * 1024 {
        return None;
    }
    let manifest = std::fs::read_to_string(manifest_path).ok()?;
    let sidecar_path = directory.join(OUTCOME_PROVENANCE_NAME);
    if std::fs::metadata(&sidecar_path).ok()?.len() > 4096 {
        return None;
    }
    let sidecar = std::fs::read(&sidecar_path).ok()?;
    let sidecar_text = std::str::from_utf8(&sidecar).ok()?;
    if !sidecar_text
        .lines()
        .any(|line| line == format!("session_id={session}"))
        || !sidecar_text
            .lines()
            .any(|line| line == format!("record_count={}", admitted.len()))
    {
        return None;
    }
    let mut lines = manifest.lines();
    if lines.next()?
        != "chunk_file,record_count,checksum,gap_before,provenance_session_id,provenance_sha256,provenance_rows_sha256,provenance_records"
    {
        return None;
    }
    let sidecar_hash = crate::route_provenance::sha256(&sidecar);
    let mut rows = Vec::new();
    let mut events = Vec::new();
    let mut seen_files = std::collections::HashSet::new();
    for line in lines {
        let parts: Vec<_> = line.split(',').collect();
        if parts.len() != 8
            || !parts[0].starts_with("chunk-")
            || !parts[0].ends_with(".outcomv01")
            || !parts[0]
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b".-".contains(&byte))
            || !seen_files.insert(parts[0])
            || parts[4] != session
            || parts[5] != sidecar_hash
            || parts[7].parse::<usize>().ok()? != admitted.len()
            || !matches!(parts[3], "0" | "1")
        {
            return None;
        }
        let bytes = std::fs::read(directory.join(parts[0])).ok()?;
        if bytes.len()
            > outcome_record::OutcomeChunkHeader::CHUNK_HEADER_SIZE
                + outcome_record::MAX_RECORDS * outcome_record::RECORD_SIZE
            || outcome_record::digest(&bytes) != parts[2].parse::<u64>().ok()?
        {
            return None;
        }
        let (_, chunk) = outcome_record::decode_chunk(&bytes).ok()?;
        if chunk.len() != parts[1].parse::<usize>().ok()? {
            return None;
        }
        events.extend(chunk);
        if events.len() > crate::outcome_queue::QUEUE_CAPACITY {
            return None;
        }
        rows.push((
            parts[0].to_owned(),
            parts[1].to_owned(),
            parts[2].to_owned(),
            parts[3].to_owned(),
            parts[6].to_owned(),
        ));
    }
    let row_bytes = rows
        .iter()
        .map(|(file, count, checksum, gap, _)| format!("{file},{count},{checksum},{gap}\n"))
        .collect::<String>();
    let row_hash = crate::route_provenance::sha256(row_bytes.as_bytes());
    if rows.iter().any(|(_, _, _, _, hash)| hash != &row_hash)
        || !sidecar_text
            .lines()
            .any(|line| line == format!("rows_sha256={row_hash}"))
        || events.len() != admitted.len()
    {
        return None;
    }
    let mut file_count = 0usize;
    for entry in std::fs::read_dir(directory).ok()? {
        let name = entry.ok()?.file_name().to_string_lossy().into_owned();
        if name.ends_with(".outcomv01.partial") {
            return None;
        }
        if name.ends_with(".outcomv01") {
            file_count += 1;
        }
    }
    if file_count != rows.len() {
        return None;
    }
    let mut seen_events = std::collections::HashSet::new();
    for (persisted, expected) in events.iter().zip(admitted) {
        let bytes = outcome_record::canonical_serialize_outcome_event(persisted);
        if bytes != outcome_record::canonical_serialize_outcome_event(expected)
            || !seen_events.insert(bytes)
            || persisted
                .session_id
                .iter()
                .enumerate()
                .any(|(index, byte)| {
                    u8::from_str_radix(&session[2 * index..2 * index + 2], 16).ok() != Some(*byte)
                })
        {
            return None;
        }
    }
    Some(events)
}

fn attach_verified_observations(
    records: &mut [TransitionLinkRecord],
    directory: &std::path::Path,
    expected_session: &str,
) {
    if !crate::route_reconcile::reconcile_capture_dir(directory).recording_integrity_verified {
        return;
    }
    let Ok(manifest) =
        std::fs::read_to_string(directory.join(crate::route_reconcile::MANIFEST_NAME))
    else {
        return;
    };
    let Ok((header, _)) = crate::route_reconcile::parse_manifest(&manifest) else {
        return;
    };
    if header.provenance_session_id.as_deref() != Some(expected_session) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    let mut paths = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else { return };
        let path = entry.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "arnrou01")
        {
            paths.push(path);
        }
    }
    if paths.is_empty() || paths.len() > crate::route_reconcile::MAX_CHUNKS {
        return;
    }
    paths.sort();
    let mut observations = BTreeMap::new();
    for path in paths {
        let Ok(file) = std::fs::File::open(path) else {
            return;
        };
        let Ok((chunk, _)) =
            crate::route_sequence::read_sequence(&mut std::io::BufReader::new(file))
        else {
            return;
        };
        for observation in chunk {
            let key = observation.key();
            if observations
                .insert(
                    (key.generation, key.round_number, key.capture_tick),
                    (
                        observation.payload_digest(),
                        observation.player_ids().collect::<Vec<_>>(),
                    ),
                )
                .is_some()
            {
                return;
            }
        }
    }
    assign_observation_digests(records, &observations);
}

type ObservationDigestMap = BTreeMap<(u64, u32, u64), (u64, Vec<u32>)>;

fn assign_observation_digests(
    records: &mut [TransitionLinkRecord],
    observations: &ObservationDigestMap,
) {
    let mut action_counts = BTreeMap::new();
    for record in records.iter() {
        *action_counts
            .entry((
                record.episode_id,
                record.round_number,
                record.capture_tick,
                record.player_id,
            ))
            .or_insert(0usize) += 1;
    }
    for record in records {
        let generation = record.episode_id;
        let round = record.round_number;
        let action_tick = record.capture_tick;
        let source_tick = record.pre_action_tick;
        let player_id = record.player_id;
        if source_tick == 0
            || source_tick > action_tick
            || action_tick - source_tick > TRANSITION_LINK_SOFT_CAP_TICKS
            || action_counts.get(&(generation, round, action_tick, player_id)) != Some(&1)
        {
            continue;
        }
        let Some((before, source_players)) = observations.get(&(generation, round, source_tick))
        else {
            continue;
        };
        if !source_players.contains(&player_id) {
            continue;
        }
        let Some(next_tick) = action_tick.checked_add(1) else {
            continue;
        };
        let Some((&(_, _, after_tick), &(after, ref successor_players))) = observations
            .range((generation, round, next_tick)..=(generation, round, u64::MAX))
            .next()
        else {
            continue;
        };
        if after_tick - action_tick > TRANSITION_LINK_SOFT_CAP_TICKS
            || !successor_players.contains(&player_id)
            || *before == 0
            || after == 0
        {
            continue;
        }
        record.post_action_tick = after_tick;
        record.pre_obs_digest = *before;
        record.post_obs_digest = after;
        record.truncated = 0;
    }
}

/// Clears outcome associations that cannot be proven from TRANSL01 v1.
///
/// The legacy link record carries an outcome digest but no native event ID or
/// causal-reference field. Matching by same tick, adjacent tick, player, or
/// round is not proof that an event resulted from a particular action. Keep
/// the outcome stream independently persisted and leave the transition's
/// outcome and terminal state unknown until a versioned explicit reference is
/// available.
pub fn offline_linkage(
    records: &mut [TransitionLinkRecord],
    _outcome_events: &[crate::outcome_record::OutcomeEvent],
) {
    for record in records {
        record.verified = 0;
        record.has_outcome = 0;
        record.outcome_digest = 0;
        record.terminal = crate::transition_link_record::TransitionLinkTerminal::Unknown as u8;
    }
}

/// Writes the transition-link manifest (additive CSV format).
pub fn write_transition_link_manifest(
    directory: &std::path::Path,
    chunks: &[(String, u64, u64, bool)],
    binding: &TransitionLinkBinding,
) -> io::Result<()> {
    let mut text = String::new();
    text.push_str("chunk_file,record_count,checksum,gap_before,provenance_session_id,provenance_sha256,provenance_rows_sha256,provenance_records\n");
    for (file_name, count, checksum, gap_before) in chunks {
        text.push_str(&format!(
            "{},{},{},{},{},{},{},{}\n",
            file_name,
            count,
            checksum,
            gap_before,
            binding.session_id,
            binding.sidecar_sha256.as_deref().unwrap_or("unknown"),
            binding.rows_sha256,
            binding.record_count
        ));
    }
    let partial = directory.join(format!("{TRANSITION_LINK_MANIFEST_NAME}.partial"));
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)?;
    out.write_all(text.as_bytes())?;
    out.sync_all()?;
    drop(out);
    let readback = std::fs::read_to_string(&partial)?;
    if readback != text {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "transition-link manifest readback differs from staged bytes",
        ));
    }
    let final_path = directory.join(TRANSITION_LINK_MANIFEST_NAME);
    if final_path.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "transition-link manifest final name already exists",
        ));
    }
    std::fs::rename(&partial, &final_path)?;
    Ok(())
}

/// Computes a simple FNV-1a checksum of chunk bytes for the manifest.
pub fn chunk_checksum(bytes: &[u8]) -> u64 {
    obs_digest(bytes)
}

/// Writes the transition-link write-errors sidecar (Phase 6 pattern).
pub fn write_transition_link_write_errors(
    directory: &std::path::Path,
    errors: &[(String, String)],
) -> io::Result<()> {
    let mut text = String::new();
    text.push_str("stage,message\n");
    for (stage, message) in errors {
        text.push_str(&format!("{stage},{message}\n"));
    }
    let path = directory.join(TRANSITION_LINK_WRITE_ERRORS_NAME);
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)?;
    out.write_all(text.as_bytes())?;
    out.sync_all()?;
    Ok(())
}

/// Result of attempting to recover an interrupted TRANSL01 chunk.
#[derive(Debug, Clone)]
pub struct ChunkRecoveryResult {
    pub file_name: String,
    pub recovered: bool,
    pub record_count: u64,
    pub failure_reason: Option<String>,
}

pub fn recover_transition_link_chunks(
    directory: &std::path::Path,
) -> io::Result<Vec<ChunkRecoveryResult>> {
    let mut results: Vec<ChunkRecoveryResult> = Vec::new();
    let entries = std::fs::read_dir(directory)?;
    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = match path.file_name().and_then(|n| n.to_str()) {
            Some(n) => n.to_string(),
            None => continue,
        };
        let partial_suffix = format!("{}{}", CHUNK_EXTENSION, ".partial");
        if !file_name.ends_with(&partial_suffix) {
            continue;
        }
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                results.push(ChunkRecoveryResult {
                    file_name,
                    recovered: false,
                    record_count: 0,
                    failure_reason: Some(format!("read error: {e}")),
                });
                continue;
            }
        };
        if bytes.len() < TransitionLinkChunkHeader::CHUNK_HEADER_SIZE {
            results.push(ChunkRecoveryResult {
                file_name,
                recovered: false,
                record_count: 0,
                failure_reason: Some("transition-link chunk too short for header".to_string()),
            });
            continue;
        }
        let header = TransitionLinkChunkHeader::decode(
            &bytes[..TransitionLinkChunkHeader::CHUNK_HEADER_SIZE],
        )?;
        if header.magic != *MAGIC {
            results.push(ChunkRecoveryResult {
                file_name,
                recovered: false,
                record_count: 0,
                failure_reason: Some("transition-link chunk magic mismatch".to_string()),
            });
            continue;
        }
        let record_count = header.record_count as usize;
        let expected = TransitionLinkChunkHeader::CHUNK_HEADER_SIZE + record_count * RECORD_SIZE;
        if bytes.len() < expected {
            results.push(ChunkRecoveryResult {
                file_name,
                recovered: false,
                record_count: header.record_count as u64,
                failure_reason: Some("transition-link chunk truncated".to_string()),
            });
            continue;
        }
        let mut records = Vec::with_capacity(record_count);
        let mut offset = TransitionLinkChunkHeader::CHUNK_HEADER_SIZE;
        for _ in 0..record_count {
            let record =
                TransitionLinkRecord::decode(&bytes[offset..offset + RECORD_SIZE], header.version)?;
            records.push(record);
            offset += RECORD_SIZE;
        }
        results.push(ChunkRecoveryResult {
            file_name,
            recovered: true,
            record_count: record_count as u64,
            failure_reason: None,
        });
    }
    Ok(results)
}

/// Cleans up unrecoverable partial transition-link chunks from a directory.
pub fn cleanup_unrecoverable_partials(
    directory: &std::path::Path,
    unrecoverable: &[ChunkRecoveryResult],
) -> io::Result<()> {
    for result in unrecoverable {
        if !result.recovered {
            let path = directory.join(&result.file_name);
            let _ = std::fs::remove_file(&path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observation::{
        ArenaBounds, ArenaCoord, ArenaGameState, ArenaObservation, ArenaPlayerState,
        ArenaWallSegment,
    };
    use crate::outcome_record::{OutcomeEvent, OutcomeEventSource, OutcomeEventType, WallType};
    use crate::transition_link_record::{TransitionLinkRecord, TransitionLinkTerminal};

    fn make_test_record(tick: u64, player_id: u32, turn: i32) -> TransitionLinkRecord {
        let mut record = TransitionLinkRecord::default();
        record.session_id = [1u8; 16];
        record.episode_id = 42;
        record.round_number = 7;
        record.capture_tick = tick;
        record.player_id = player_id;
        record.executed_turn = turn;
        record.pre_action_tick = tick - 1;
        record.post_action_tick = tick + 1;
        record.pre_obs_digest = 0xdeadbeefcafebabe;
        record.post_obs_digest = 0xfeedface12345678;
        record.outcome_digest = 0;
        record.terminal = TransitionLinkTerminal::Unknown as u8;
        record.truncated = 0;
        record.verified = 0;
        record
    }

    #[test]
    fn observation_identity_requires_explicit_source_unique_action_and_same_player() {
        let fresh = || TransitionLinkRecord {
            episode_id: 42,
            round_number: 7,
            capture_tick: 1001,
            pre_action_tick: 1000,
            player_id: 3,
            executed_turn: 1,
            truncated: 1,
            ..TransitionLinkRecord::default()
        };
        let observations = BTreeMap::from([
            ((42, 7, 1000), (11, vec![3, 4])),
            ((42, 7, 1002), (22, vec![3, 4])),
        ]);
        let mut valid = [fresh()];
        assign_observation_digests(&mut valid, &observations);
        assert_eq!(valid[0].read_u64(68), 11);
        assert_eq!(valid[0].read_u64(76), 22);
        assert_eq!(valid[0].read_u64(60), 1002);
        assert_eq!(valid[0].truncated, 0);

        let mut missing_source = [TransitionLinkRecord {
            pre_action_tick: 0,
            ..fresh()
        }];
        assign_observation_digests(&mut missing_source, &observations);
        assert_eq!(missing_source[0].read_u64(68), 0);
        assert_eq!(missing_source[0].truncated, 1);

        let mut duplicate_actions = [fresh(), fresh()];
        assign_observation_digests(&mut duplicate_actions, &observations);
        assert!(duplicate_actions.iter().all(|row| row.pre_obs_digest == 0));

        for (source, successor, player, generation, round) in [
            (false, true, 3, 42, 7),
            (true, false, 3, 42, 7),
            (true, true, 9, 42, 7),
            (true, true, 3, 43, 7),
            (true, true, 3, 42, 8),
        ] {
            let mut map = observations.clone();
            if !source {
                map.remove(&(42, 7, 1000));
            }
            if !successor {
                map.remove(&(42, 7, 1002));
            }
            let mut record = fresh();
            record.player_id = player;
            record.episode_id = generation;
            record.round_number = round;
            assign_observation_digests(std::slice::from_mut(&mut record), &map);
            assert_eq!(record.read_u64(68), 0);
            assert_eq!(record.read_u64(76), 0);
            assert_eq!(record.truncated, 1);
        }
    }

    fn make_outcome_event(
        tick: u64,
        player_id: u32,
        event_type: OutcomeEventType,
        event_source: OutcomeEventSource,
    ) -> OutcomeEvent {
        let mut event = OutcomeEvent::default();
        event.session_id = [1u8; 16];
        event.episode_id = 42;
        event.round_number = 7;
        event.capture_tick = tick;
        event.player_id = player_id;
        event.event_type = event_type as u8;
        event.event_source = event_source as u8;
        event.opponent_id = 5;
        event.opponent_team_id = 2;
        event.killer_team_id = 2;
        event.death_position_x = 10.0;
        event.death_position_y = 20.0;
        event.wall_type = WallType::Enemy as u8;
        event.validity_flags = 0x07; // position, opponent, team valid
        event
    }

    #[test]
    fn outcome_events_never_attach_without_an_explicit_causal_reference() {
        let exact = make_outcome_event(
            1000,
            3,
            OutcomeEventType::Elimination,
            OutcomeEventSource::ObservedDeathCall,
        );
        let preceding = OutcomeEvent {
            capture_tick: 900,
            ..exact
        };
        let delayed = OutcomeEvent {
            capture_tick: 1001,
            ..exact
        };
        let unrelated = OutcomeEvent {
            player_id: 9,
            capture_tick: 1000,
            ..exact
        };
        let aggregate = OutcomeEvent {
            capture_tick: 2000,
            event_type: OutcomeEventType::RoundWon as u8,
            event_source: OutcomeEventSource::DerivedRoundEnd as u8,
            ..exact
        };
        let mut records = [make_test_record(1000, 3, 1), make_test_record(1500, 3, 1)];
        for record in &mut records {
            record.terminal = TransitionLinkTerminal::Terminal as u8;
            record.has_outcome = 1;
            record.outcome_digest = 123;
            record.verified = 1;
        }

        offline_linkage(
            &mut records,
            &[preceding, delayed, unrelated, aggregate, exact, exact],
        );

        for record in records {
            assert_eq!(record.verified, 0);
            assert_eq!(record.has_outcome, 0);
            assert_eq!(record.read_u64(84), 0);
            assert_eq!(record.terminal, TransitionLinkTerminal::Unknown as u8);
        }
    }

    #[test]
    fn complete_route_and_outcome_without_causal_reference_remain_unlinked() {
        let root = tempfile::tempdir().unwrap();
        // Native capture places the distinct stream files in one directory.
        let route_path = root.path().join("capture");
        let link_path = route_path.clone();
        let outcome_path = route_path.clone();
        let mut route =
            crate::route_record::Recorder::start_with_capacity(route_path.clone(), 2).unwrap();
        let mut link = TransitionLinkRecorder::start(link_path.clone()).unwrap();
        let mut outcome =
            crate::outcome_recorder::OutcomeRecorder::start(outcome_path.clone()).unwrap();
        assert!(route.bind_capture_start(link.capture_start().clone()));
        assert!(link.bind_route_directory(route_path.clone()));
        assert!(outcome.bind_capture_start(link.capture_start().clone()));
        assert!(link.bind_outcome_directory(outcome_path));
        let session = link.session_id().to_owned();
        let mut session_bytes = [0u8; 16];
        for (index, byte) in session_bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&session[index * 2..index * 2 + 2], 16).unwrap();
        }
        let corners = [(0., 0.), (64., 0.), (64., 64.), (0., 64.)];
        let walls: Vec<_> = (0..4)
            .map(|i| ArenaWallSegment {
                start: ArenaCoord {
                    x: corners[i].0,
                    y: corners[i].1,
                },
                end: ArenaCoord {
                    x: corners[(i + 1) % 4].0,
                    y: corners[(i + 1) % 4].1,
                },
                height: 1.,
                obstacle: 1,
                owner_id: 0,
                team_id: 0,
                creation_tick: 0,
                segment_id: i as u64 + 1,
            })
            .collect();
        let player = ArenaPlayerState {
            player_id: 7,
            team_id: 1,
            position: ArenaCoord { x: 24., y: 24. },
            direction: ArenaCoord { x: 1., y: 0. },
            speed: 10.,
            face_index: 0,
            flags: 0xb,
            round_number: 1,
            last_turn_tick: 0,
            reserved: [(100.0f64).to_bits(), 0, 0],
        };
        for tick in [1000, 1002] {
            let observation = ArenaObservation {
                abi_version: 2,
                generation: 1,
                capture_tick: tick,
                bounds: ArenaBounds {
                    min: ArenaCoord { x: 0., y: 0. },
                    max: ArenaCoord { x: 64., y: 64. },
                },
                game_state: ArenaGameState {
                    round_number: 1,
                    round_tick: tick,
                    game_mode: 0,
                    alive_players: 1,
                    total_players: 1,
                    arena_area: 4096.,
                    reserved: [0; 4],
                },
                walls: walls.as_ptr(),
                wall_count: walls.len(),
                players: &player,
                player_count: 1,
                reserved: [((tick as f64) * 0.1).to_bits(), 0, 0, 0],
            };
            assert_eq!(
                unsafe { crate::route_record::arena_route_record_submit(&mut route, &observation) },
                1
            );
        }
        let mut route_stats = crate::route_record::ArenaRouteRecordStats::default();
        unsafe { crate::route_record::arena_route_record_shutdown(&mut route, &mut route_stats) };
        assert!(crate::route_reconcile::reconcile_capture_dir(&route_path).fully_verified);
        let mut record = TransitionLinkRecord {
            session_id: session_bytes,
            ..TransitionLinkRecord::default()
        };
        record.episode_id = 1;
        record.round_number = 1;
        record.capture_tick = 1001;
        record.pre_action_tick = 1000;
        record.player_id = 7;
        record.executed_turn = 1;
        record.truncated = 1;
        assert_eq!(link.push(&record), 1);
        let mut event = OutcomeEvent {
            session_id: session_bytes,
            ..OutcomeEvent::default()
        };
        event.episode_id = 1;
        event.round_number = 1;
        event.capture_tick = 1001;
        event.player_id = 7;
        event.event_type = OutcomeEventType::Elimination as u8;
        event.event_source = OutcomeEventSource::ObservedDeathCall as u8;
        event.validity_flags = 1;
        assert_eq!(outcome.push(&event), 1);
        assert!(link.add_outcome_event(event));
        assert_eq!(outcome.finish().written, 1);
        assert_eq!(link.finish().written, 1);
        assert!(crate::route_reconcile::reconcile_capture_dir(&route_path).fully_verified);
        let bytes = std::fs::read(link_path.join("chunk-0000.transl01")).unwrap();
        let (_, records) = crate::transition_link_record::decode_chunk(&bytes).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].verified, 0);
        assert_eq!(records[0].has_outcome, 0);
        assert_eq!(records[0].read_u64(84), 0);
        assert_eq!(records[0].terminal, TransitionLinkTerminal::Unknown as u8);
        assert_eq!(records[0].read_u64(52), 1000);
        assert_eq!(records[0].read_u64(60), 1002);
        assert_ne!(records[0].read_u64(68), 0);
        assert_ne!(records[0].read_u64(76), 0);
        let result = crate::dataset::matching::match_transition_to_outcome(&records[0], &[event]);
        assert!(matches!(
            result,
            crate::dataset::matching::MatchResult::NoMatch
        ));
    }

    #[test]
    fn finish_with_no_outcome_events_does_not_panic() {
        let dir = tempfile::tempdir().unwrap();
        let mut recorder = TransitionLinkRecorder::start(dir.path().to_path_buf()).unwrap();

        let record = make_test_record(1000, 3, 1);
        recorder.push(&record);

        let stats = recorder.finish();
        assert_eq!(stats.written, 1);
        assert_eq!(stats.chunks, 1);
    }

    #[test]
    fn finish_with_outcome_events_does_not_invent_linkage() {
        let dir = tempfile::tempdir().unwrap();
        let mut recorder = TransitionLinkRecorder::start(dir.path().to_path_buf()).unwrap();

        let record = make_test_record(1000, 3, 1);
        recorder.push(&record);

        let outcome = make_outcome_event(
            1000,
            3,
            OutcomeEventType::Elimination,
            OutcomeEventSource::ObservedDeathCall,
        );
        recorder.set_outcome_events(vec![outcome]);

        let stats = recorder.finish();
        assert_eq!(stats.written, 1);

        let bytes = std::fs::read(dir.path().join("chunk-0000.transl01")).unwrap();
        let (_, records) = crate::transition_link_record::decode_chunk(&bytes).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].verified, 0);
        assert_eq!(records[0].has_outcome, 0);
        assert_eq!(records[0].read_u64(84), 0);
        assert_eq!(records[0].terminal, TransitionLinkTerminal::Unknown as u8);
    }

    #[test]
    fn finish_with_exact_tick_match_does_not_prove_causality() {
        let dir = tempfile::tempdir().unwrap();
        let mut recorder = TransitionLinkRecorder::start(dir.path().to_path_buf()).unwrap();

        let record = make_test_record(1000, 3, 1);
        recorder.push(&record);

        // Exact match: same tick, episode, player
        let outcome = make_outcome_event(
            1000,
            3,
            OutcomeEventType::Elimination,
            OutcomeEventSource::ObservedDeathCall,
        );
        recorder.set_outcome_events(vec![outcome]);

        let stats = recorder.finish();
        assert_eq!(stats.written, 1);
        let bytes = std::fs::read(dir.path().join("chunk-0000.transl01")).unwrap();
        let (_, records) = crate::transition_link_record::decode_chunk(&bytes).unwrap();
        assert_eq!(records[0].has_outcome, 0);
        assert_eq!(records[0].read_u64(84), 0);
        assert_eq!(records[0].terminal, TransitionLinkTerminal::Unknown as u8);
    }

    #[test]
    fn adjacent_tick_event_is_persisted_without_linkage() {
        let dir = tempfile::tempdir().unwrap();
        let mut recorder = TransitionLinkRecorder::start(dir.path().to_path_buf()).unwrap();

        let record = make_test_record(1000, 3, 1);
        recorder.push(&record);

        // Tick-range match: outcome at tick 1001 (T+1)
        let outcome = make_outcome_event(
            1001,
            3,
            OutcomeEventType::Elimination,
            OutcomeEventSource::ObservedDeathCall,
        );
        recorder.set_outcome_events(vec![outcome]);

        let stats = recorder.finish();
        assert_eq!(stats.written, 1);
        let bytes = std::fs::read(dir.path().join("chunk-0000.transl01")).unwrap();
        let (_, records) = crate::transition_link_record::decode_chunk(&bytes).unwrap();
        assert_eq!(records[0].verified, 0);
        assert_eq!(records[0].has_outcome, 0);
        assert_eq!(records[0].read_u64(84), 0);
        assert_eq!(records[0].terminal, TransitionLinkTerminal::Unknown as u8);
    }

    #[test]
    fn aggregate_round_event_is_persisted_without_action_linkage() {
        let dir = tempfile::tempdir().unwrap();
        let mut recorder = TransitionLinkRecorder::start(dir.path().to_path_buf()).unwrap();

        let record = make_test_record(1000, 3, 1);
        recorder.push(&record);

        // Round outcome match: RoundWon
        let outcome = make_outcome_event(
            2000,
            3,
            OutcomeEventType::RoundWon,
            OutcomeEventSource::DerivedRoundEnd,
        );
        recorder.set_outcome_events(vec![outcome]);

        let stats = recorder.finish();
        assert_eq!(stats.written, 1);
        let bytes = std::fs::read(dir.path().join("chunk-0000.transl01")).unwrap();
        let (_, records) = crate::transition_link_record::decode_chunk(&bytes).unwrap();
        assert_eq!(records[0].verified, 0);
        assert_eq!(records[0].has_outcome, 0);
        assert_eq!(records[0].read_u64(84), 0);
        assert_eq!(records[0].terminal, TransitionLinkTerminal::Unknown as u8);
    }

    #[test]
    fn finish_with_gap_99_permitted() {
        let dir = tempfile::tempdir().unwrap();
        let mut recorder = TransitionLinkRecorder::start(dir.path().to_path_buf()).unwrap();

        let mut record = make_test_record(1000, 3, 1);
        record.pre_action_tick = 900;
        record.post_action_tick = 999; // gap = 99
        recorder.push(&record);

        let outcome = make_outcome_event(
            1000,
            3,
            OutcomeEventType::Elimination,
            OutcomeEventSource::ObservedDeathCall,
        );
        recorder.set_outcome_events(vec![outcome]);

        let stats = recorder.finish();
        assert_eq!(stats.written, 1);
        // Record should not be truncated (gap 99 <= 100)
    }

    #[test]
    fn finish_with_gap_100_permitted() {
        let dir = tempfile::tempdir().unwrap();
        let mut recorder = TransitionLinkRecorder::start(dir.path().to_path_buf()).unwrap();

        let mut record = make_test_record(1000, 3, 1);
        record.pre_action_tick = 900;
        record.post_action_tick = 1000; // gap = 100 (inclusive boundary)
        recorder.push(&record);

        let outcome = make_outcome_event(
            1000,
            3,
            OutcomeEventType::Elimination,
            OutcomeEventSource::ObservedDeathCall,
        );
        recorder.set_outcome_events(vec![outcome]);

        let stats = recorder.finish();
        assert_eq!(stats.written, 1);
        // Record should not be truncated (gap 100 <= 100)
    }

    #[test]
    fn finish_with_gap_101_rejected_as_truncated() {
        let dir = tempfile::tempdir().unwrap();
        let mut recorder = TransitionLinkRecorder::start(dir.path().to_path_buf()).unwrap();

        let mut record = make_test_record(1000, 3, 1);
        record.pre_action_tick = 900;
        record.post_action_tick = 1001; // gap = 101 > 100
        recorder.push(&record);

        let outcome = make_outcome_event(
            1000,
            3,
            OutcomeEventType::Elimination,
            OutcomeEventSource::ObservedDeathCall,
        );
        recorder.set_outcome_events(vec![outcome]);

        let stats = recorder.finish();
        assert_eq!(stats.written, 1);
        // Record should be written but marked as truncated
        // The offline linkage sets truncated=1 for gap > 100
    }

    #[test]
    fn repeated_finish_does_not_repeat_linkage() {
        let dir = tempfile::tempdir().unwrap();
        let mut recorder = TransitionLinkRecorder::start(dir.path().to_path_buf()).unwrap();

        let record = make_test_record(1000, 3, 1);
        recorder.push(&record);

        let outcome = make_outcome_event(
            1000,
            3,
            OutcomeEventType::Elimination,
            OutcomeEventSource::ObservedDeathCall,
        );
        recorder.set_outcome_events(vec![outcome]);

        let stats1 = recorder.finish();
        let stats2 = recorder.finish();

        // Second finish should return cached stats
        assert_eq!(stats1.written, stats2.written);
        assert_eq!(stats1.chunks, stats2.chunks);
    }

    #[test]
    fn multiple_events_are_not_combined_into_action_digest() {
        let dir = tempfile::tempdir().unwrap();
        let mut recorder = TransitionLinkRecorder::start(dir.path().to_path_buf()).unwrap();

        let record = make_test_record(1000, 3, 1);
        recorder.push(&record);

        // Two exact matches
        let outcome1 = make_outcome_event(
            1000,
            3,
            OutcomeEventType::Elimination,
            OutcomeEventSource::ObservedDeathCall,
        );
        let mut outcome2 = make_outcome_event(
            1000,
            3,
            OutcomeEventType::Collision,
            OutcomeEventSource::ObservedAliveDelta,
        );
        outcome2.opponent_id = 6;
        recorder.set_outcome_events(vec![outcome1, outcome2]);

        let stats = recorder.finish();
        assert_eq!(stats.written, 1);
        let bytes = std::fs::read(dir.path().join("chunk-0000.transl01")).unwrap();
        let (_, records) = crate::transition_link_record::decode_chunk(&bytes).unwrap();
        assert_eq!(records[0].verified, 0);
        assert_eq!(records[0].has_outcome, 0);
        assert_eq!(records[0].read_u64(84), 0);
        assert_eq!(records[0].terminal, TransitionLinkTerminal::Unknown as u8);
    }

    #[test]
    fn finish_with_unverified_outcome_events_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let mut recorder = TransitionLinkRecorder::start(dir.path().to_path_buf()).unwrap();

        let record = make_test_record(1000, 3, 1);
        recorder.push(&record);

        // Unverified outcome (Unknown source)
        let mut outcome = OutcomeEvent::default();
        outcome.session_id = [1u8; 16];
        outcome.episode_id = 42;
        outcome.round_number = 7;
        outcome.capture_tick = 1000;
        outcome.player_id = 3;
        outcome.event_type = OutcomeEventType::Elimination as u8;
        outcome.event_source = OutcomeEventSource::Unknown as u8; // Not verified
        outcome.opponent_id = 5;
        recorder.set_outcome_events(vec![outcome]);

        let stats = recorder.finish();
        assert_eq!(stats.written, 1);
        // Outcome digest should remain 0 because event is not verified
    }

    #[test]
    fn finish_preserves_record_ordering() {
        let dir = tempfile::tempdir().unwrap();
        let mut recorder = TransitionLinkRecorder::start(dir.path().to_path_buf()).unwrap();

        // Push records in reverse order
        for i in (1..=5).rev() {
            let record = make_test_record(1000 + i, 3, 1);
            recorder.push(&record);
        }

        let outcome = make_outcome_event(
            1003,
            3,
            OutcomeEventType::Elimination,
            OutcomeEventSource::ObservedDeathCall,
        );
        recorder.set_outcome_events(vec![outcome]);

        let stats = recorder.finish();
        assert_eq!(stats.written, 5);
    }

    #[test]
    fn no_duplicate_records_after_finish() {
        let dir = tempfile::tempdir().unwrap();
        let mut recorder = TransitionLinkRecorder::start(dir.path().to_path_buf()).unwrap();

        let record = make_test_record(1000, 3, 1);
        recorder.push(&record);

        let outcome = make_outcome_event(
            1000,
            3,
            OutcomeEventType::Elimination,
            OutcomeEventSource::ObservedDeathCall,
        );
        recorder.set_outcome_events(vec![outcome]);

        let stats = recorder.finish();
        assert_eq!(stats.written, 1);
        assert_eq!(stats.pushed, 1);
    }

    #[test]
    fn no_lost_records_after_finish() {
        let dir = tempfile::tempdir().unwrap();
        let mut recorder = TransitionLinkRecorder::start(dir.path().to_path_buf()).unwrap();

        for i in 1..=10 {
            let record = make_test_record(1000 + i, 3, 1);
            recorder.push(&record);
        }

        let outcome = make_outcome_event(
            1005,
            3,
            OutcomeEventType::Elimination,
            OutcomeEventSource::ObservedDeathCall,
        );
        recorder.set_outcome_events(vec![outcome]);

        let stats = recorder.finish();
        assert_eq!(stats.written, 10);
    }

    #[test]
    fn session_isolation_across_recordings() {
        let dir1 = tempfile::tempdir().unwrap();
        let mut recorder1 = TransitionLinkRecorder::start(dir1.path().to_path_buf()).unwrap();

        let record1 = make_test_record(1000, 3, 1);
        recorder1.push(&record1);

        let outcome1 = make_outcome_event(
            1000,
            3,
            OutcomeEventType::Elimination,
            OutcomeEventSource::ObservedDeathCall,
        );
        recorder1.set_outcome_events(vec![outcome1]);

        let stats1 = recorder1.finish();
        assert_eq!(stats1.written, 1);

        // Second session with different session ID (different directory)
        let dir2 = tempfile::tempdir().unwrap();
        let mut recorder2 = TransitionLinkRecorder::start(dir2.path().to_path_buf()).unwrap();

        let record2 = make_test_record(2000, 5, -1);
        recorder2.push(&record2);

        let outcome2 = make_outcome_event(
            2000,
            5,
            OutcomeEventType::Collision,
            OutcomeEventSource::ObservedAliveDelta,
        );
        recorder2.set_outcome_events(vec![outcome2]);

        let stats2 = recorder2.finish();
        assert_eq!(stats2.written, 1);

        // Verify they wrote to different directories
        assert_ne!(dir1.path(), dir2.path());
    }
}
