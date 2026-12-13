//! Transition recorder: lifecycle, persistence, and provenance for transition-v1 records.
//!
//! The recorder owns a bounded [`TransitionQueue`] and drains it on shutdown,
//! writing TRANSV01 chunks and a provenance sidecar following the Phase 6
//! bounded-sidecar + atomic-rename pattern.

use crate::{
    route_input::RouteEvidenceKey,
    route_provenance::CaptureStart,
    transition_queue::TransitionQueue,
    transition_record::{
        CHUNK_EXTENSION, TRANSITION_MANIFEST_NAME, TRANSITION_WRITE_ERRORS_NAME, TransitionBinding,
        TransitionChunkHeader, TransitionRecord, encode_chunk, obs_digest,
    },
};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// C ABI-compatible statistics for a transition recorder session.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct TransitionRecorderStats {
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

impl TransitionRecorderStats {
    pub fn new() -> Self {
        Self {
            version: 1,
            size: std::mem::size_of::<Self>() as u32,
            ..Self::default()
        }
    }
}

/// Statistics accumulated during a transition capture session.
#[derive(Default)]
struct TransitionStats {
    accepted: AtomicU64,
    pushed: AtomicU64,
    written: AtomicU64,
    write_errors: AtomicU64,
}

/// The transition recorder.
pub struct TransitionRecorder {
    queue: TransitionQueue,
    directory: PathBuf,
    capture_start: CaptureStart,
    session_id: String,
    stats: TransitionStats,
    finished: bool,
    final_stats: Option<TransitionRecorderStats>,
}

impl TransitionRecorder {
    pub(crate) fn bind_capture_start(&mut self, capture_start: CaptureStart) -> bool {
        if self.finished || self.stats.accepted.load(Ordering::Relaxed) != 0 {
            return false;
        }
        self.session_id = capture_start.session_id().to_owned();
        self.capture_start = capture_start;
        true
    }
    /// Creates a new transition recorder for the given directory.
    pub fn start(directory: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&directory)?;
        let capture_start = CaptureStart::now();
        let session_id = capture_start.session_id().to_owned();
        Ok(Self {
            queue: TransitionQueue::new(),
            directory,
            capture_start,
            session_id,
            stats: TransitionStats::default(),
            finished: false,
            final_stats: None,
        })
    }

    /// Pushes a transition record into the bounded queue.
    ///
    /// Returns `1` on success, `0` if the record was dropped due to queue
    /// capacity overflow or mutex contention, or `-1` if the recorder has
    /// been finished.
    pub fn push(&mut self, record: &TransitionRecord) -> i32 {
        if self.finished {
            return -1;
        }
        let result = self.queue.push(*record);
        self.stats.accepted.fetch_add(1, Ordering::Relaxed);
        if result == 1 {
            self.stats.pushed.fetch_add(1, Ordering::Relaxed);
        }
        // capacity_drops and contention_drops are tracked by the queue's
        // atomic counters; read them here for consistency.
        result
    }

    /// Drains the queue and persists all records to TRANSV01 chunks.
    ///
    /// Returns the final statistics.
    pub fn finish(&mut self) -> TransitionRecorderStats {
        if let Some(stats) = self.final_stats {
            return stats;
        }
        if self.finished {
            return self.current_stats();
        }
        self.finished = true;

        // Drain nonblocking. If contended, retry a few times; the drain
        // thread should not hold the lock for long under normal operation.
        let mut records: Vec<TransitionRecord> = Vec::new();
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
            let start = chunk_index * crate::transition_record::MAX_RECORDS;
            if start >= records.len() {
                break;
            }
            let end = (start + crate::transition_record::MAX_RECORDS).min(records.len());
            let chunk_records = &records[start..end];

            let first_tick = chunk_records.first().map(|r| r.read_u64(36)).unwrap_or(0);
            let last_tick = chunk_records.last().map(|r| r.read_u64(36)).unwrap_or(0);
            // Chunk rotation is contiguous; a new chunk is not a loss gap.
            let gap_before = false;

            let header = TransitionChunkHeader::new(
                chunk_records.len() as u32,
                first_tick,
                last_tick,
                gap_before,
            );

            match encode_chunk(&header, chunk_records) {
                Ok(bytes) => {
                    let chunk_name = format!(
                        "chunk-{chunk_index:04}{}",
                        crate::transition_record::CHUNK_EXTENSION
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
                                "final transition chunk readback differs from staged bytes",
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
                .map(|(file, count, checksum, gap)| {
                    format!("{file},{count},{checksum},{}\n", u8::from(*gap))
                })
                .collect::<String>();
            let mut binding = TransitionBinding::new(
                self.session_id.clone(),
                None,
                crate::route_provenance::sha256(rows.as_bytes()),
                written,
                None,
                None,
            );
            let result = (|| -> io::Result<()> {
                crate::transition_record::write_transition_provenance(
                    &self.directory,
                    &binding,
                    &self.capture_start,
                )?;
                let sidecar = fs::read(
                    self.directory
                        .join(crate::transition_record::TRANSITION_PROVENANCE_NAME),
                )?;
                binding.sidecar_sha256 = Some(crate::route_provenance::sha256(&sidecar));
                write_transition_manifest(&self.directory, &completed_chunks, &binding)
            })();
            if let Err(error) = result {
                write_errors += 1;
                let _ = write_transition_write_errors(
                    &self.directory,
                    &[("finalize".into(), error.to_string())],
                );
            }
        } else {
            let _ = write_transition_write_errors(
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

        let final_stats = TransitionRecorderStats {
            version: 1,
            size: std::mem::size_of::<TransitionRecorderStats>() as u32,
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
    pub fn current_stats(&self) -> TransitionRecorderStats {
        TransitionRecorderStats {
            version: 1,
            size: std::mem::size_of::<TransitionRecorderStats>() as u32,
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
    /// Returns `None` if the mutex is contended.
    pub fn queue_len(&self) -> Option<usize> {
        self.queue.len()
    }
}

impl Drop for TransitionRecorder {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.finish();
        }
    }
}

/// Writes the transition manifest (additive CSV format).
pub fn write_transition_manifest(
    directory: &std::path::Path,
    chunks: &[(String, u64, u64, bool)], // (file_name, count, checksum, gap_before)
    binding: &TransitionBinding,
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

    let partial = directory.join(format!("{TRANSITION_MANIFEST_NAME}.partial"));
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
            "transition manifest readback differs from staged bytes",
        ));
    }

    let final_path = directory.join(TRANSITION_MANIFEST_NAME);
    if final_path.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "transition manifest final name already exists",
        ));
    }
    fs::rename(&partial, &final_path)?;
    Ok(())
}

/// Computes a simple FNV-1a checksum of chunk bytes for the manifest.
pub fn chunk_checksum(bytes: &[u8]) -> u64 {
    obs_digest(bytes)
}

/// Writes the transition write-errors sidecar (Phase 6 pattern).
pub fn write_transition_write_errors(
    directory: &std::path::Path,
    errors: &[(String, String)], // (stage, message)
) -> io::Result<()> {
    let mut text = String::new();
    text.push_str("stage,message\n");
    for (stage, message) in errors {
        text.push_str(&format!("{stage},{message}\n"));
    }

    let path = directory.join(TRANSITION_WRITE_ERRORS_NAME);
    let mut out = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)?;
    out.write_all(text.as_bytes())?;
    out.sync_all()?;
    Ok(())
}

/// Result of attempting to recover an interrupted TRANSV01 chunk.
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

/// Attempts to recover interrupted TRANSV01 chunks (`.partial` files) from
/// a directory. Never modifies the original partial files; reads them and
/// validates header, magic, record count, and total length.
///
/// A recovered chunk is considered complete only if:
/// - The header decodes with valid TRANSV01 magic
/// - The declared record count matches the actual byte length
/// - Every record decodes to exactly RECORD_SIZE bytes
///
/// Partial or corrupt chunks are reported as unrecoverable and left in
/// place for manual inspection.
pub fn recover_transition_chunks(
    directory: &std::path::Path,
) -> io::Result<Vec<ChunkRecoveryResult>> {
    let mut results = Vec::new();

    let entries = fs::read_dir(directory)?;
    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = match path.file_name().and_then(|n| n.to_str()) {
            Some(n) => n.to_string(),
            None => continue,
        };

        // Only process .partial TRANSV01 chunks.
        let partial_suffix = format!("{}{}", CHUNK_EXTENSION, ".partial");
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

        if bytes.len() < crate::transition_record::TransitionChunkHeader::CHUNK_HEADER_SIZE {
            results.push(ChunkRecoveryResult {
                file_name,
                recovered: false,
                record_count: 0,
                failure_reason: Some("chunk too short for header".into()),
            });
            continue;
        }

        let header = match crate::transition_record::TransitionChunkHeader::decode(
            &bytes[..crate::transition_record::TransitionChunkHeader::CHUNK_HEADER_SIZE],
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

        if header.magic != *crate::transition_record::MAGIC {
            results.push(ChunkRecoveryResult {
                file_name,
                recovered: false,
                record_count: header.record_count as u64,
                failure_reason: Some("magic mismatch".into()),
            });
            continue;
        }

        let record_count = header.record_count as usize;
        let expected_len = crate::transition_record::TransitionChunkHeader::CHUNK_HEADER_SIZE
            + record_count * crate::transition_record::RECORD_SIZE;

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
        let mut offset = crate::transition_record::TransitionChunkHeader::CHUNK_HEADER_SIZE;
        let mut valid_records = 0usize;
        let mut corrupt = false;
        for _ in 0..record_count {
            match crate::transition_record::TransitionRecord::decode(
                &bytes[offset..offset + crate::transition_record::RECORD_SIZE],
            ) {
                Ok(_) => {
                    valid_records += 1;
                }
                Err(_) => {
                    corrupt = true;
                    break;
                }
            }
            offset += crate::transition_record::RECORD_SIZE;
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

/// Cleans up unrecoverable `.partial` TRANSV01 chunk files from a directory.
///
/// Only removes files that were previously reported as unrecoverable by
/// [`recover_transition_chunks`]. Safe to call after recovery inspection.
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

/// A chunk entry: (file_name, record_count, checksum, gap_before, first_key, last_key).
type ChunkEntry = (
    String,
    u64,
    u64,
    bool,
    Option<RouteEvidenceKey>,
    Option<RouteEvidenceKey>,
);

/// Builds a `TransitionBinding` from chunk entries and capture start.
pub fn build_transition_binding(
    capture_start: &CaptureStart,
    chunks: &[ChunkEntry],
    record_count: u64,
    sidecar_sha256: Option<String>,
    rows_sha256: String,
) -> TransitionBinding {
    let first_key = chunks.first().and_then(|c| c.4);
    let last_key = chunks.last().and_then(|c| c.5);
    TransitionBinding::new(
        capture_start.session_id().to_owned(),
        sidecar_sha256,
        rows_sha256,
        record_count,
        first_key,
        last_key,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transition_record::TransitionRecord;

    fn make_record(tick: u64, source: u8, turn: i32) -> TransitionRecord {
        let mut r = TransitionRecord::default();
        r.capture_tick = tick;
        r.action_source = source;
        r.executed_turn = turn;
        r.player_id = 1;
        r
    }

    #[test]
    fn recorder_push_and_finish_writes_chunks() {
        let dir = std::env::temp_dir().join(format!("tr-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut recorder = TransitionRecorder::start(dir.clone()).unwrap();
        for i in 0..10 {
            let record = make_record(i, 1, 1);
            assert_eq!(recorder.push(&record), 1);
        }
        let stats = recorder.finish();
        assert_eq!(stats.written, 10);
        assert_eq!(stats.chunks, 1);
        assert_eq!(stats.write_errors, 0);
        // Verify chunk file exists
        let chunk_path = dir.join(format!(
            "chunk-0000{}",
            crate::transition_record::CHUNK_EXTENSION
        ));
        assert!(chunk_path.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn recorder_finish_is_idempotent() {
        let dir = std::env::temp_dir().join(format!("tr-test-idem-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut recorder = TransitionRecorder::start(dir.clone()).unwrap();
        let record = make_record(1, 1, 1);
        recorder.push(&record);
        let stats1 = recorder.finish();
        let stats2 = recorder.finish();
        assert_eq!(stats1.written, stats2.written);
        assert_eq!(stats1.chunks, stats2.chunks);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn recorder_queue_overflow_drops() {
        let dir = std::env::temp_dir().join(format!("tr-test-overflow-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut recorder = TransitionRecorder::start(dir.clone()).unwrap();
        // Push beyond capacity
        for i in 0..(crate::transition_queue::QUEUE_CAPACITY + 50) {
            let record = make_record(i as u64, 1, 1);
            recorder.push(&record);
        }
        let stats = recorder.finish();
        assert_eq!(stats.capacity_drops, 50);
        assert_eq!(
            stats.written,
            crate::transition_queue::QUEUE_CAPACITY as u64
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stats_size_is_constant() {
        assert_eq!(
            std::mem::size_of::<TransitionRecorderStats>(),
            TransitionRecorderStats::new().size as usize
        );
    }

    #[test]
    fn recovery_recovers_complete_partial_chunk() {
        use crate::transition_record::{TransitionChunkHeader, encode_chunk};

        let dir = std::env::temp_dir().join(format!("tr-test-recovery-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Build a valid chunk with 3 records.
        let header = TransitionChunkHeader::new(3, 100, 102, false);
        let mut records = Vec::new();
        for i in 0..3 {
            let mut r = TransitionRecord::default();
            r.capture_tick = 100 + i as u64;
            r.player_id = 1;
            r.action_source = 1;
            r.executed_turn = 1;
            records.push(r);
        }
        let encoded = encode_chunk(&header, &records).unwrap();

        // Write as a .partial file (interrupted chunk).
        let partial_name = format!("chunk-0000{CHUNK_EXTENSION}.partial");
        fs::write(dir.join(&partial_name), &encoded).unwrap();

        let results = super::recover_transition_chunks(&dir).unwrap();
        assert_eq!(results.len(), 1);
        assert!(results[0].recovered);
        assert_eq!(results[0].record_count, 3);
        assert!(results[0].failure_reason.is_none());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn recovery_rejects_truncated_partial_chunk() {
        let dir =
            std::env::temp_dir().join(format!("tr-test-recovery-trunc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Write a partial file that is too short (truncated header + partial record).
        let partial_name = format!("chunk-0001{CHUNK_EXTENSION}.partial");
        let short = vec![0u8; 20]; // less than header size (40)
        fs::write(dir.join(&partial_name), &short).unwrap();

        let results = super::recover_transition_chunks(&dir).unwrap();
        assert_eq!(results.len(), 1);
        assert!(!results[0].recovered);
        assert!(results[0].failure_reason.is_some());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn recovery_rejects_bad_magic_partial_chunk() {
        let dir =
            std::env::temp_dir().join(format!("tr-test-recovery-magic-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Header with bad magic.
        let mut header_bytes = [0u8; 40];
        header_bytes[0..8].copy_from_slice(b"BADMAGIC");
        let partial_name = format!("chunk-0002{CHUNK_EXTENSION}.partial");
        fs::write(dir.join(&partial_name), &header_bytes).unwrap();

        let results = super::recover_transition_chunks(&dir).unwrap();
        assert_eq!(results.len(), 1);
        assert!(!results[0].recovered);
        assert_eq!(results[0].failure_reason.as_deref(), Some("magic mismatch"));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn recovery_ignores_non_partial_files() {
        let dir = std::env::temp_dir().join(format!(
            "tr-test-recovery-nonpartial-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Write a final-named chunk (not .partial) — should be ignored by recovery.
        let final_name = format!("chunk-0003{CHUNK_EXTENSION}");
        fs::write(dir.join(&final_name), b"some final data").unwrap();

        let results = super::recover_transition_chunks(&dir).unwrap();
        assert_eq!(results.len(), 0);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cleanup_removes_only_unrecoverable() {
        use crate::transition_record::{TransitionChunkHeader, encode_chunk};

        let dir = std::env::temp_dir().join(format!("tr-test-cleanup-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // One recoverable partial, one unrecoverable (bad magic).
        let header = TransitionChunkHeader::new(1, 0, 0, false);
        let r = TransitionRecord::default();
        let encoded = encode_chunk(&header, std::slice::from_ref(&r)).unwrap();
        fs::write(
            dir.join(format!("chunk-0004{CHUNK_EXTENSION}.partial")),
            &encoded,
        )
        .unwrap();

        let mut bad = [0u8; 40];
        bad[0..8].copy_from_slice(b"BADMAGIC");
        fs::write(
            dir.join(format!("chunk-0005{CHUNK_EXTENSION}.partial")),
            &bad,
        )
        .unwrap();

        let results = super::recover_transition_chunks(&dir).unwrap();
        assert_eq!(results.len(), 2);
        assert!(results[0].recovered);
        assert!(!results[1].recovered);

        super::cleanup_unrecoverable_partials(&dir, &results).unwrap();

        // Recoverable partial should still exist (cleanup only removes unrecoverable).
        assert!(
            dir.join(format!("chunk-0004{CHUNK_EXTENSION}.partial"))
                .exists()
        );
        // Unrecoverable partial should be removed.
        assert!(
            !dir.join(format!("chunk-0005{CHUNK_EXTENSION}.partial"))
                .exists()
        );

        fs::remove_dir_all(&dir).unwrap();
    }
}
