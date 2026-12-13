//! Outcome recorder: lifecycle, persistence, and provenance for outcome-v1 records.
//!
//! The recorder owns a bounded [`OutcomeQueue`] and drains it on shutdown,
//! writing OUTCOMV01 chunks and a provenance sidecar following the Phase 6
//! bounded-sidecar + atomic-rename pattern.

use crate::{
    outcome_queue::OutcomeQueue,
    outcome_record::{
        OUTCOME_MANIFEST_NAME, OUTCOME_WRITE_ERRORS_NAME, OutcomeBinding, OutcomeChunkHeader,
        OutcomeEvent, digest, encode_chunk,
    },
    route_input::RouteEvidenceKey,
    route_provenance::CaptureStart,
};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// C ABI-compatible statistics for an outcome recorder session.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct OutcomeRecorderStats {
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

impl OutcomeRecorderStats {
    pub fn new() -> Self {
        Self {
            version: 1,
            size: std::mem::size_of::<Self>() as u32,
            ..Self::default()
        }
    }
}

/// Statistics accumulated during an outcome capture session.
#[derive(Default)]
struct OutcomeStats {
    accepted: AtomicU64,
    pushed: AtomicU64,
    written: AtomicU64,
    write_errors: AtomicU64,
}

/// The outcome recorder.
pub struct OutcomeRecorder {
    queue: OutcomeQueue,
    directory: PathBuf,
    capture_start: CaptureStart,
    session_id: String,
    stats: OutcomeStats,
    finished: bool,
    final_stats: Option<OutcomeRecorderStats>,
}

impl OutcomeRecorder {
    pub(crate) fn bind_capture_start(&mut self, capture_start: CaptureStart) -> bool {
        if self.finished || self.stats.accepted.load(Ordering::Relaxed) != 0 {
            return false;
        }
        self.session_id = capture_start.session_id().to_owned();
        self.capture_start = capture_start;
        true
    }
    /// Creates a new outcome recorder for the given directory.
    pub fn start(directory: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&directory)?;
        let capture_start = CaptureStart::now();
        let session_id = capture_start.session_id().to_owned();
        Ok(Self {
            queue: OutcomeQueue::new(),
            directory,
            capture_start,
            session_id,
            stats: OutcomeStats::default(),
            finished: false,
            final_stats: None,
        })
    }

    /// Pushes an outcome event into the bounded queue.
    ///
    /// Returns `1` on success, `0` if the record was dropped due to queue
    /// capacity overflow or mutex contention, or `-1` if the recorder has
    /// been finished.
    pub fn push(&mut self, record: &OutcomeEvent) -> i32 {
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

    /// Drains the queue and returns all records without writing them.
    ///
    /// Returns `None` if the mutex is contended.
    /// The caller is responsible for persisting the records.
    pub fn drain_events(&mut self) -> Option<Vec<OutcomeEvent>> {
        self.queue.drain()
    }

    /// Drains the queue and persists all records to OUTCOMV01 chunks.
    ///
    /// Returns the final statistics.
    pub fn finish(&mut self) -> OutcomeRecorderStats {
        if let Some(stats) = self.final_stats {
            return stats;
        }
        if self.finished {
            return self.current_stats();
        }
        self.finished = true;

        // Drain nonblocking. If contended, retry a few times; the drain
        // thread should not hold the lock for long under normal operation.
        let mut records: Vec<OutcomeEvent> = Vec::new();
        for _ in 0..100 {
            match self.queue.drain() {
                Some(batch) => {
                    records.extend(batch);
                    break;
                }
                None => std::thread::yield_now(),
            }
        }
        // If drain never succeeded, records remains empty; those events
        // remain in the queue and are not counted as dropped.

        let mut written = 0u64;
        let mut chunks = 0u64;
        let mut write_errors = 0u64;
        let mut completed_chunks = Vec::new();

        // Write records in chunks of MAX_RECORDS.
        for chunk_index in 0.. {
            let start = chunk_index * crate::outcome_record::MAX_RECORDS;
            if start >= records.len() {
                break;
            }
            let end = (start + crate::outcome_record::MAX_RECORDS).min(records.len());
            let chunk_records = &records[start..end];

            let first_tick = chunk_records.first().map(|r| r.read_u64(36)).unwrap_or(0);
            let last_tick = chunk_records.last().map(|r| r.read_u64(36)).unwrap_or(0);
            // Chunk rotation is contiguous; a new chunk is not a loss gap.
            let gap_before = false;

            let header = OutcomeChunkHeader::new(
                chunk_records.len() as u32,
                first_tick,
                last_tick,
                gap_before,
            );

            match encode_chunk(&header, chunk_records) {
                Ok(bytes) => {
                    let chunk_name = format!(
                        "chunk-{chunk_index:04}{}",
                        crate::outcome_record::CHUNK_EXTENSION
                    );
                    let chunk_path = self.directory.join(&chunk_name);
                    let partial_path = self.directory.join(format!("{chunk_name}.partial"));

                    let write_result = (|| -> io::Result<()> {
                        let mut out = OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .open(&partial_path)?;
                        out.write_all(&bytes)?;
                        out.sync_all()?;
                        drop(out);

                        let readback = fs::read(&partial_path)?;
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
                        fs::rename(&partial_path, &chunk_path)?;
                        if fs::read(&chunk_path)? != bytes {
                            return Err(io::Error::new(
                                io::ErrorKind::InvalidData,
                                "final outcome chunk readback differs from staged bytes",
                            ));
                        }
                        Ok(())
                    })();

                    if write_result.is_err() {
                        write_errors += 1;
                        self.stats.write_errors.fetch_add(1, Ordering::Relaxed);
                        // Preserve partial and final files for forensic inspection.
                    } else {
                        written += chunk_records.len() as u64;
                        chunks += 1;
                        completed_chunks.push((
                            chunk_name,
                            chunk_records.len() as u64,
                            chunk_digest(&bytes),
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
                .map(|(file, count, checksum, gap)| {
                    format!("{file},{count},{checksum},{}\n", u8::from(*gap))
                })
                .collect::<String>();
            let mut binding = OutcomeBinding::new(
                self.session_id.clone(),
                None,
                crate::route_provenance::sha256(rows.as_bytes()),
                written,
                None,
                None,
            );
            let result = (|| -> io::Result<()> {
                crate::outcome_record::write_outcome_provenance(
                    &self.directory,
                    &binding,
                    &self.capture_start,
                )?;
                let sidecar = fs::read(
                    self.directory
                        .join(crate::outcome_record::OUTCOME_PROVENANCE_NAME),
                )?;
                binding.sidecar_sha256 = Some(crate::route_provenance::sha256(&sidecar));
                write_outcome_manifest(&self.directory, &completed_chunks, &binding)
            })();
            if let Err(error) = result {
                write_errors += 1;
                let _ = write_outcome_write_errors(
                    &self.directory,
                    &[("finalize".into(), error.to_string())],
                );
            }
        } else {
            let _ = write_outcome_write_errors(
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

        let final_stats = OutcomeRecorderStats {
            version: 1,
            size: std::mem::size_of::<OutcomeRecorderStats>() as u32,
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

    /// Returns current (not-yet-finalized) statistics.
    pub fn current_stats(&self) -> OutcomeRecorderStats {
        OutcomeRecorderStats {
            version: 1,
            size: std::mem::size_of::<OutcomeRecorderStats>() as u32,
            accepted: self.stats.accepted.load(Ordering::Relaxed),
            pushed: self.stats.pushed.load(Ordering::Relaxed),
            dropped: self.queue.dropped_count(),
            capacity_drops: self.queue.capacity_drops_count(),
            written: 0,
            chunks: 0,
            write_errors: self.stats.write_errors.load(Ordering::Relaxed),
        }
    }

    /// Returns the capture start for provenance binding.
    pub fn capture_start(&self) -> &CaptureStart {
        &self.capture_start
    }

    /// Returns the session ID.
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// Returns the directory.
    pub fn directory(&self) -> &std::path::Path {
        &self.directory
    }

    /// Returns the queue length.
    pub fn queue_len(&self) -> Option<usize> {
        self.queue.len()
    }
}

impl Drop for OutcomeRecorder {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.finish();
        }
    }
}

/// Writes the outcome manifest (additive CSV format).
pub fn write_outcome_manifest(
    directory: &std::path::Path,
    chunks: &[(String, u64, u64, bool)], // (file_name, count, checksum, gap_before)
    binding: &OutcomeBinding,
) -> io::Result<()> {
    let mut text = String::new();
    text.push_str("chunk_file,record_count,checksum,gap_before,provenance_session_id,provenance_sha256,provenance_rows_sha256,provenance_records\n");
    for (file_name, count, checksum, gap_before) in chunks {
        text.push_str(&format!(
            "{},{},{},{},{},{},{},{}\n",
            file_name,
            count,
            checksum,
            if *gap_before { 1 } else { 0 },
            binding.session_id,
            binding.sidecar_sha256.as_deref().unwrap_or("unknown"),
            binding.rows_sha256,
            binding.record_count
        ));
    }

    let partial = directory.join(format!("{OUTCOME_MANIFEST_NAME}.partial"));
    let mut out = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)?;
    out.write_all(text.as_bytes())?;
    out.sync_all()?;
    drop(out);

    let readback = fs::read_to_string(&partial)?;
    if readback != text {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "outcome manifest readback differs from staged bytes",
        ));
    }

    let final_path = directory.join(OUTCOME_MANIFEST_NAME);
    if final_path.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "outcome manifest final name already exists",
        ));
    }
    fs::rename(&partial, &final_path)?;
    Ok(())
}

/// Computes a simple digest of chunk bytes for the manifest.
pub fn chunk_digest(bytes: &[u8]) -> u64 {
    digest(bytes)
}

/// Writes the outcome write-errors sidecar (Phase 6 pattern).
pub fn write_outcome_write_errors(
    directory: &std::path::Path,
    errors: &[(String, String)], // (stage, message)
) -> io::Result<()> {
    let mut text = String::new();
    text.push_str("stage,message\n");
    for (stage, message) in errors {
        text.push_str(&format!("{stage},{message}\n"));
    }

    let path = directory.join(OUTCOME_WRITE_ERRORS_NAME);
    let mut out = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)?;
    out.write_all(text.as_bytes())?;
    out.sync_all()?;
    Ok(())
}

/// A chunk entry: (file_name, record_count, checksum, gap_before, first_key, last_key).
type ChunkEntry = (
    String,
    u64,
    u64,
    bool,
    Option<RouteEvidenceKey>,
    Option<RouteEvidenceKey>,
);

/// Builds an `OutcomeBinding` from chunk entries and capture start.
pub fn build_outcome_binding(
    capture_start: &CaptureStart,
    chunks: &[ChunkEntry],
    record_count: u64,
    sidecar_sha256: Option<String>,
    rows_sha256: String,
) -> OutcomeBinding {
    let first_key = chunks.first().and_then(|c| c.4);
    let last_key = chunks.last().and_then(|c| c.5);
    OutcomeBinding::new(
        capture_start.session_id().to_owned(),
        sidecar_sha256,
        rows_sha256,
        record_count,
        first_key,
        last_key,
    )
}

/// Result of attempting to recover an interrupted OUTCOMV01 chunk.
#[derive(Debug, Clone)]
pub struct ChunkRecoveryResult {
    /// File name of the chunk.
    pub file_name: String,
    /// Whether the chunk was successfully recovered as complete.
    pub recovered: bool,
    /// Number of valid records recovered.
    pub record_count: u64,
    /// Reason for failure, if not recovered.
    pub failure_reason: Option<String>,
}

/// Attempts to recover interrupted OUTCOMV01 chunks (`.partial` files) from
/// a directory. Never modifies the original partial files; reads them and
/// validates header, magic, record count, and total length.
///
/// A recovered chunk is considered complete only if:
/// - The header decodes with valid OUTCOMV01 magic
/// - The declared record count matches the actual byte length
/// - Every record decodes to exactly RECORD_SIZE bytes
///
/// Partial or corrupt chunks are reported as unrecoverable and left in
/// place for manual inspection.
pub fn recover_outcome_chunks(directory: &std::path::Path) -> io::Result<Vec<ChunkRecoveryResult>> {
    let mut results = Vec::new();

    let entries = fs::read_dir(directory)?;
    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = match path.file_name().and_then(|n| n.to_str()) {
            Some(n) => n.to_string(),
            None => continue,
        };

        // Only process .partial OUTCOMV01 chunks.
        let partial_suffix = format!("{}{}", crate::outcome_record::CHUNK_EXTENSION, ".partial");
        if !file_name.ends_with(&partial_suffix) {
            continue;
        }

        let bytes = match fs::read(&path) {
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

        if bytes.len() < crate::outcome_record::OutcomeChunkHeader::CHUNK_HEADER_SIZE {
            results.push(ChunkRecoveryResult {
                file_name,
                recovered: false,
                record_count: 0,
                failure_reason: Some("chunk too short for header".into()),
            });
            continue;
        }

        let header = match crate::outcome_record::OutcomeChunkHeader::decode(
            &bytes[..crate::outcome_record::OutcomeChunkHeader::CHUNK_HEADER_SIZE],
        ) {
            Ok(h) => h,
            Err(e) => {
                results.push(ChunkRecoveryResult {
                    file_name,
                    recovered: false,
                    record_count: 0,
                    failure_reason: Some(format!("header decode error: {e}")),
                });
                continue;
            }
        };

        if header.magic != *crate::outcome_record::MAGIC {
            results.push(ChunkRecoveryResult {
                file_name,
                recovered: false,
                record_count: header.record_count as u64,
                failure_reason: Some("magic mismatch".into()),
            });
            continue;
        }

        let record_count = header.record_count as usize;
        let expected_len = crate::outcome_record::OutcomeChunkHeader::CHUNK_HEADER_SIZE
            + record_count * crate::outcome_record::RECORD_SIZE;

        if bytes.len() < expected_len {
            results.push(ChunkRecoveryResult {
                file_name,
                recovered: false,
                record_count: header.record_count as u64,
                failure_reason: Some(format!(
                    "truncated: expected {expected_len} bytes, got {}",
                    bytes.len()
                )),
            });
            continue;
        }

        // Validate every record decodes correctly.
        let mut offset = crate::outcome_record::OutcomeChunkHeader::CHUNK_HEADER_SIZE;
        let mut valid_records = 0usize;
        let mut corrupt = false;
        for _ in 0..record_count {
            match crate::outcome_record::OutcomeEvent::decode(
                &bytes[offset..offset + crate::outcome_record::RECORD_SIZE],
            ) {
                Ok(_) => {
                    valid_records += 1;
                }
                Err(_) => {
                    corrupt = true;
                    break;
                }
            }
            offset += crate::outcome_record::RECORD_SIZE;
        }

        if corrupt {
            results.push(ChunkRecoveryResult {
                file_name,
                recovered: false,
                record_count: valid_records as u64,
                failure_reason: Some("corrupt record data".into()),
            });
            continue;
        }

        results.push(ChunkRecoveryResult {
            file_name,
            recovered: true,
            record_count: valid_records as u64,
            failure_reason: None,
        });
    }

    results.sort_by(|a, b| a.file_name.cmp(&b.file_name));
    Ok(results)
}

/// Cleans up unrecoverable `.partial` OUTCOMV01 chunk files from a directory.
///
/// Only removes files that were previously reported as unrecoverable by
/// [`recover_outcome_chunks`]. Safe to call after recovery inspection.
pub fn cleanup_unrecoverable_partials(
    directory: &std::path::Path,
    unrecoverable: &[ChunkRecoveryResult],
) -> io::Result<()> {
    for result in unrecoverable {
        if !result.recovered {
            let path = directory.join(&result.file_name);
            let _ = fs::remove_file(&path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outcome_record::OutcomeEvent;

    fn make_record(tick: u64, event_type: u8, event_source: u8) -> OutcomeEvent {
        let mut r = OutcomeEvent::default();
        r.capture_tick = tick;
        r.event_type = event_type;
        r.event_source = event_source;
        r.player_id = 1;
        r
    }

    #[test]
    fn recorder_push_and_finish_writes_chunks() {
        let dir = std::env::temp_dir().join(format!("outcome-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut recorder = OutcomeRecorder::start(dir.clone()).unwrap();
        for i in 0..10 {
            let record = make_record(
                i,
                crate::outcome_record::OutcomeEventType::Collision as u8,
                crate::outcome_record::OutcomeEventSource::ObservedAliveDelta as u8,
            );
            assert_eq!(recorder.push(&record), 1);
        }
        let stats = recorder.finish();
        assert_eq!(stats.written, 10);
        assert_eq!(stats.chunks, 1);
        assert_eq!(stats.write_errors, 0);
        // Verify chunk file exists
        let chunk_path = dir.join(format!(
            "chunk-0000{}",
            crate::outcome_record::CHUNK_EXTENSION
        ));
        assert!(chunk_path.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn contiguous_rotation_does_not_claim_a_loss_gap() {
        let dir = tempfile::tempdir().unwrap();
        let mut recorder = OutcomeRecorder::start(dir.path().to_path_buf()).unwrap();
        for tick in 1..=crate::outcome_record::MAX_RECORDS + 1 {
            let record = make_record(
                tick as u64,
                crate::outcome_record::OutcomeEventType::Collision as u8,
                crate::outcome_record::OutcomeEventSource::ObservedAliveDelta as u8,
            );
            assert_eq!(recorder.push(&record), 1);
        }
        let stats = recorder.finish();
        assert_eq!(
            stats.written,
            (crate::outcome_record::MAX_RECORDS + 1) as u64
        );
        assert_eq!(stats.chunks, 2);
        assert_eq!(stats.write_errors, 0);
        let manifest = std::fs::read_to_string(
            dir.path()
                .join(crate::outcome_record::OUTCOME_MANIFEST_NAME),
        )
        .unwrap();
        let rows: Vec<_> = manifest.lines().skip(1).collect();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|row| row.split(',').nth(3) == Some("0")));
    }

    #[test]
    fn recorder_finish_is_idempotent() {
        let dir = std::env::temp_dir().join(format!("outcome-test-idem-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut recorder = OutcomeRecorder::start(dir.clone()).unwrap();
        let record = make_record(
            1,
            crate::outcome_record::OutcomeEventType::Collision as u8,
            crate::outcome_record::OutcomeEventSource::ObservedAliveDelta as u8,
        );
        recorder.push(&record);
        let stats1 = recorder.finish();
        let stats2 = recorder.finish();
        assert_eq!(stats1.written, stats2.written);
        assert_eq!(stats1.chunks, stats2.chunks);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn recorder_queue_overflow_drops() {
        let dir =
            std::env::temp_dir().join(format!("outcome-test-overflow-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut recorder = OutcomeRecorder::start(dir.clone()).unwrap();
        // Push beyond capacity
        for i in 0..(crate::outcome_queue::QUEUE_CAPACITY + 50) {
            let record = make_record(
                i as u64,
                crate::outcome_record::OutcomeEventType::Collision as u8,
                crate::outcome_record::OutcomeEventSource::ObservedAliveDelta as u8,
            );
            recorder.push(&record);
        }
        let stats = recorder.finish();
        assert_eq!(stats.capacity_drops, 50);
        assert_eq!(stats.written, crate::outcome_queue::QUEUE_CAPACITY as u64);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stats_size_is_constant() {
        assert_eq!(
            std::mem::size_of::<OutcomeRecorderStats>(),
            OutcomeRecorderStats::new().size as usize
        );
    }

    #[test]
    fn recovery_recovers_complete_partial_chunk() {
        use crate::outcome_record::{OutcomeChunkHeader, encode_chunk};

        let dir =
            std::env::temp_dir().join(format!("outcome-test-recovery-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Build a valid chunk with 3 records.
        let header = OutcomeChunkHeader::new(3, 100, 102, false);
        let mut records = Vec::new();
        for i in 0..3 {
            let mut r = OutcomeEvent::default();
            r.capture_tick = 100 + i as u64;
            r.player_id = 1;
            r.event_type = crate::outcome_record::OutcomeEventType::Collision as u8;
            r.event_source = crate::outcome_record::OutcomeEventSource::ObservedAliveDelta as u8;
            records.push(r);
        }
        let encoded = encode_chunk(&header, &records).unwrap();

        // Write as a .partial file (interrupted chunk).
        let partial_name = format!(
            "chunk-0000{}.partial",
            crate::outcome_record::CHUNK_EXTENSION
        );
        fs::write(dir.join(&partial_name), &encoded).unwrap();

        let results = super::recover_outcome_chunks(&dir).unwrap();
        assert_eq!(results.len(), 1);
        assert!(results[0].recovered);
        assert_eq!(results[0].record_count, 3);
        assert!(results[0].failure_reason.is_none());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn recovery_rejects_truncated_partial_chunk() {
        let dir = std::env::temp_dir().join(format!(
            "outcome-test-recovery-trunc-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Write a partial file that is too short (truncated header + partial record).
        let partial_name = format!(
            "chunk-0001{}.partial",
            crate::outcome_record::CHUNK_EXTENSION
        );
        let short = vec![0u8; 20]; // less than header size (40)
        fs::write(dir.join(&partial_name), &short).unwrap();

        let results = super::recover_outcome_chunks(&dir).unwrap();
        assert_eq!(results.len(), 1);
        assert!(!results[0].recovered);
        assert!(results[0].failure_reason.is_some());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn recovery_rejects_bad_magic_partial_chunk() {
        let dir = std::env::temp_dir().join(format!(
            "outcome-test-recovery-magic-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Header with bad magic.
        let mut header_bytes = [0u8; 41];
        header_bytes[0..9].copy_from_slice(b"BADMAGICX");
        let partial_name = format!(
            "chunk-0002{}.partial",
            crate::outcome_record::CHUNK_EXTENSION
        );
        fs::write(dir.join(&partial_name), &header_bytes).unwrap();

        let results = super::recover_outcome_chunks(&dir).unwrap();
        assert_eq!(results.len(), 1);
        assert!(!results[0].recovered);
        assert_eq!(results[0].failure_reason.as_deref(), Some("magic mismatch"));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn recovery_ignores_non_partial_files() {
        let dir = std::env::temp_dir().join(format!(
            "outcome-test-recovery-nonpartial-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Write a final-named chunk (not .partial) — should be ignored by recovery.
        let final_name = format!("chunk-0003{}", crate::outcome_record::CHUNK_EXTENSION);
        fs::write(dir.join(&final_name), b"some final data").unwrap();

        let results = super::recover_outcome_chunks(&dir).unwrap();
        assert_eq!(results.len(), 0);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cleanup_removes_only_unrecoverable() {
        use crate::outcome_record::{OutcomeChunkHeader, encode_chunk};

        let dir = std::env::temp_dir().join(format!("outcome-test-cleanup-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // One recoverable partial, one unrecoverable (bad magic).
        let header = OutcomeChunkHeader::new(1, 0, 0, false);
        let r = OutcomeEvent::default();
        let encoded = encode_chunk(&header, std::slice::from_ref(&r)).unwrap();
        fs::write(
            dir.join(format!(
                "chunk-0004{}.partial",
                crate::outcome_record::CHUNK_EXTENSION
            )),
            &encoded,
        )
        .unwrap();

        let mut bad = [0u8; 41];
        bad[0..9].copy_from_slice(b"BADMAGICX");
        fs::write(
            dir.join(format!(
                "chunk-0005{}.partial",
                crate::outcome_record::CHUNK_EXTENSION
            )),
            &bad,
        )
        .unwrap();

        let results = super::recover_outcome_chunks(&dir).unwrap();
        assert_eq!(results.len(), 2);
        assert!(results[0].recovered);
        assert!(!results[1].recovered);

        super::cleanup_unrecoverable_partials(&dir, &results).unwrap();

        // Recoverable partial should still exist (cleanup only removes unrecoverable).
        assert!(
            dir.join(format!(
                "chunk-0004{}.partial",
                crate::outcome_record::CHUNK_EXTENSION
            ))
            .exists()
        );
        // Unrecoverable partial should be removed.
        assert!(
            !dir.join(format!(
                "chunk-0005{}.partial",
                crate::outcome_record::CHUNK_EXTENSION
            ))
            .exists()
        );

        fs::remove_dir_all(&dir).unwrap();
    }
}
