//! Streaming DATASETv2 writer (Stage 5).
//!
//! Writes TrainingSample records to DATASETv2 framed chunks with bounded
//! payload length and crash-safe output.
//!
//! Frame format:
//!   magic: u32 = 0x44535432 ("DS4V")
//!   version: u16 = 2
//!   flags: u16
//!   payload_len: u32 (<= MAX_PAYLOAD_LEN)
//!   payload: payload_len bytes (serialized TrainingSample records)
//!
//! Chunk format:
//!   chunk_header: 40 bytes (magic, version, record_count, first_tick, last_tick, gap_before, reserved)
//!   frames: concatenated framed records

use crate::dataset::chunk::ChunkHeader;
use crate::dataset::record::TrainingSample;
use crate::dataset::serialize::{FRAME_HEADER_SIZE, FrameHeader, MAX_PAYLOAD_LEN};
use std::io::{self, Write};
use std::path::PathBuf;

/// Streaming writer for DATASETv2 chunks.
///
/// Buffers records and flushes chunks when the payload limit is reached
/// or when the writer is finalized.
pub struct DatasetWriter {
    directory: PathBuf,
    chunk_index: u64,
    current_buffer: Vec<u8>,
    current_record_count: u64,
    current_first_tick: u64,
    current_last_tick: u64,
    total_bytes: u64,
    total_records: u64,
    total_chunks: u64,
    finished: bool,
}

impl DatasetWriter {
    /// Creates a new streaming dataset writer for the given output directory.
    pub fn new(directory: PathBuf) -> io::Result<Self> {
        std::fs::create_dir_all(&directory)?;
        Ok(Self {
            directory,
            chunk_index: 0,
            current_buffer: Vec::new(),
            current_record_count: 0,
            current_first_tick: 0,
            current_last_tick: 0,
            total_bytes: 0,
            total_records: 0,
            total_chunks: 0,
            finished: false,
        })
    }

    /// Writes a single training sample to the stream.
    ///
    /// Returns an error if the sample would exceed MAX_PAYLOAD_LEN.
    pub fn write_sample(&mut self, sample: &TrainingSample) -> io::Result<()> {
        if self.finished {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "writer has been finalized",
            ));
        }

        if !sample.verification_state().has_valid_content_integrity() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "dataset writer requires a sample with valid content integrity",
            ));
        }

        let serialized = sample.canonical_serialize();
        let payload_len = serialized.len() as u32;

        // Validate payload size
        if payload_len > MAX_PAYLOAD_LEN {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "sample payload length {} exceeds MAX_PAYLOAD_LEN {}",
                    payload_len, MAX_PAYLOAD_LEN
                ),
            ));
        }

        // Calculate frame size
        let frame_size = FRAME_HEADER_SIZE + payload_len as usize;

        // Check if adding this frame would exceed the chunk's accumulated payload
        // We flush when the current buffer would exceed a reasonable chunk size
        // or when we need to start a new chunk
        if self.current_buffer.len() + frame_size > MAX_PAYLOAD_LEN as usize
            && self.current_record_count > 0
        {
            self.flush_chunk()?;
        }

        // Encode frame header
        let header = FrameHeader::new(0, payload_len);
        let header_bytes = header.encode();

        // Write frame to buffer
        self.current_buffer.extend_from_slice(&header_bytes);
        self.current_buffer.extend_from_slice(&serialized);

        // Update tracking
        self.current_record_count += 1;
        let tick = sample.capture_tick;
        if self.current_record_count == 1 {
            self.current_first_tick = tick;
            self.current_last_tick = tick;
        } else {
            if tick < self.current_first_tick {
                self.current_first_tick = tick;
            }
            if tick > self.current_last_tick {
                self.current_last_tick = tick;
            }
        }
        self.total_bytes += frame_size as u64;
        self.total_records += 1;

        Ok(())
    }

    /// Finalizes the writer, flushing any remaining buffered records.
    ///
    /// Returns the final statistics.
    pub fn finalize(&mut self) -> io::Result<DatasetWriterStats> {
        if self.finished {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "writer has already been finalized",
            ));
        }

        // Flush any remaining records
        if self.current_record_count > 0 {
            self.flush_chunk()?;
        }

        self.finished = true;

        Ok(DatasetWriterStats {
            total_records: self.total_records,
            total_chunks: self.total_chunks,
            total_bytes: self.total_bytes,
        })
    }

    /// Flushes the current buffer as a chunk file.
    fn flush_chunk(&mut self) -> io::Result<()> {
        if self.current_record_count == 0 {
            return Ok(());
        }

        let header = ChunkHeader::new(
            self.current_record_count as u32,
            self.current_first_tick,
            self.current_last_tick,
            self.chunk_index > 0,
        );

        let chunk_bytes = header.encode();
        let mut out = Vec::with_capacity(chunk_bytes.len() + self.current_buffer.len());
        out.extend_from_slice(&chunk_bytes);
        out.extend_from_slice(&self.current_buffer);

        let chunk_name = format!("chunk-{:04}.ds4v", self.chunk_index);
        let chunk_path = self.directory.join(&chunk_name);
        let partial_path = self.directory.join(format!("{}.partial", chunk_name));

        // Write to .partial first
        {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(&partial_path)?;
            file.write_all(&out)?;
            file.sync_all()?;
        }

        // Atomic rename
        std::fs::rename(&partial_path, &chunk_path)?;

        // Update tracking
        self.current_buffer.clear();
        self.current_record_count = 0;
        self.current_first_tick = 0;
        self.current_last_tick = 0;
        self.total_chunks += 1;
        self.total_bytes += chunk_bytes.len() as u64;
        self.chunk_index += 1;

        Ok(())
    }
}

/// Statistics from a completed dataset write.
#[derive(Clone, Debug, Default)]
pub struct DatasetWriterStats {
    pub total_records: u64,
    pub total_chunks: u64,
    pub total_bytes: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::record::TrainingSample;
    use crate::outcome_record::{
        OutcomeEvent, OutcomeEventSource, OutcomeEventType, WallType,
        canonical_serialize_outcome_event,
    };
    use crate::transition_link_record::TransitionLinkRecord;
    use crate::transition_link_record::TransitionLinkTerminal;
    use crate::transition_link_record::digest;
    use std::fs;
    use tempfile::TempDir;

    fn make_sample(tick: u64, player_id: u32) -> TrainingSample {
        let mut link = TransitionLinkRecord {
            schema_version: 2,
            session_id: [1u8; 16],
            episode_id: 42,
            round_number: 7,
            capture_tick: tick,
            player_id,
            executed_turn: 1,
            pre_action_tick: tick - 1,
            post_action_tick: tick + 1,
            pre_obs_digest: 0xdeadbeefcafebabe,
            post_obs_digest: 0xfeedface12345678,
            terminal: TransitionLinkTerminal::Terminal as u8,
            verified: 1,
            has_outcome: 1,
            ..TransitionLinkRecord::default()
        };

        let event = OutcomeEvent {
            session_id: link.session_id,
            episode_id: link.episode_id,
            round_number: link.round_number,
            capture_tick: tick,
            player_id,
            event_type: OutcomeEventType::Elimination as u8,
            event_source: OutcomeEventSource::ObservedDeathCall as u8,
            death_position_x: 5.0,
            wall_type: WallType::Unknown as u8,
            validity_flags: 1,
            ..OutcomeEvent::default()
        };
        link.outcome_digest = digest(&canonical_serialize_outcome_event(&event));
        let sample = TrainingSample::from_link_record(&link, Some(&event)).unwrap();
        assert!(sample.verification_state().has_valid_content_integrity());
        assert!(!sample.verification_state().is_training_eligible());
        sample
    }

    #[test]
    fn writer_rejects_unverified_truncated_and_corrupt_samples_without_counting_them() {
        let dir = TempDir::new().unwrap();
        let mut writer = DatasetWriter::new(dir.path().to_path_buf()).unwrap();
        let valid = make_sample(100, 1);
        let mut unverified = valid;
        unverified.verified = 0;
        let mut truncated = valid;
        truncated.truncated = 1;
        let mut corrupt = valid;
        corrupt.outcome_digest ^= 1;
        for sample in [unverified, truncated, corrupt] {
            let error = writer.write_sample(&sample).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        }
        let stats = writer.finalize().unwrap();
        assert_eq!(stats.total_records, 0);
        assert_eq!(stats.total_chunks, 0);
        assert_eq!(stats.total_bytes, 0);
    }

    #[test]
    fn writer_emits_identical_chunks_for_identical_verified_samples() {
        let samples: Vec<_> = (100..6_100).map(|tick| make_sample(tick, 1)).collect();
        let first = TempDir::new().unwrap();
        let second = TempDir::new().unwrap();
        let mut outputs = Vec::new();
        for directory in [first.path(), second.path()] {
            let mut writer = DatasetWriter::new(directory.to_path_buf()).unwrap();
            for sample in &samples {
                writer.write_sample(sample).unwrap();
            }
            let stats = writer.finalize().unwrap();
            assert!(stats.total_chunks >= 2);
            let chunks: Vec<_> = (0..stats.total_chunks)
                .map(|index| fs::read(directory.join(format!("chunk-{index:04}.ds4v"))).unwrap())
                .collect();
            outputs.push((stats.total_records, stats.total_bytes, chunks));
        }
        assert_eq!(outputs[0], outputs[1]);
    }

    #[test]
    #[ignore = "synthetic offline performance measurement"]
    fn synthetic_verified_sample_write_and_readback_benchmark() {
        const SAMPLES: u64 = 10_000;
        let samples: Vec<_> = (100..100 + SAMPLES)
            .map(|tick| make_sample(tick, 1))
            .collect();
        let dir = TempDir::new().unwrap();
        let mut writer = DatasetWriter::new(dir.path().to_path_buf()).unwrap();

        let write_start = std::time::Instant::now();
        for sample in &samples {
            writer.write_sample(sample).unwrap();
        }
        let stats = writer.finalize().unwrap();
        let write_us = write_start.elapsed().as_micros();

        let read_start = std::time::Instant::now();
        let mut decoded = 0u64;
        for index in 0..stats.total_chunks {
            let bytes = fs::read(dir.path().join(format!("chunk-{index:04}.ds4v"))).unwrap();
            let header = ChunkHeader::decode(&bytes[..ChunkHeader::CHUNK_HEADER_SIZE]).unwrap();
            let mut offset = ChunkHeader::CHUNK_HEADER_SIZE;
            for _ in 0..header.record_count {
                let frame =
                    FrameHeader::decode(&bytes[offset..offset + FRAME_HEADER_SIZE]).unwrap();
                offset += FRAME_HEADER_SIZE;
                let end = offset + frame.payload_len as usize;
                TrainingSample::canonical_deserialize(&bytes[offset..end]).unwrap();
                offset = end;
                decoded += 1;
            }
            assert_eq!(offset, bytes.len());
        }
        let read_validate_us = read_start.elapsed().as_micros();
        assert_eq!(decoded, SAMPLES);
        assert_eq!(stats.total_records, SAMPLES);
        assert!(stats.total_chunks >= 2);
        println!(
            "STEP8C_SYNTHETIC samples={SAMPLES} chunks={} bytes={} write_us={write_us} read_validate_us={read_validate_us}",
            stats.total_chunks, stats.total_bytes
        );
    }

    #[test]
    fn writer_writes_and_reads_back() {
        let dir = TempDir::new().unwrap();
        let mut writer = DatasetWriter::new(dir.path().to_path_buf()).unwrap();

        let samples: Vec<TrainingSample> = (0..5).map(|i| make_sample(100 + i, 1)).collect();
        for sample in &samples {
            writer.write_sample(sample).unwrap();
        }

        let stats = writer.finalize().unwrap();
        assert_eq!(stats.total_records, 5);
        assert!(stats.total_chunks > 0);
        assert!(stats.total_bytes > 0);

        // Verify chunk files exist
        let entries: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
        assert!(!entries.is_empty());
    }

    #[test]
    fn writer_flushes_on_payload_limit() {
        let dir = TempDir::new().unwrap();
        let mut writer = DatasetWriter::new(dir.path().to_path_buf()).unwrap();

        // Write enough samples to trigger a flush
        let samples: Vec<TrainingSample> = (0..100).map(|i| make_sample(100 + i, 1)).collect();
        for sample in &samples {
            writer.write_sample(sample).unwrap();
        }

        let stats = writer.finalize().unwrap();
        assert_eq!(stats.total_records, 100);
        assert!(stats.total_chunks >= 1);
    }

    #[test]
    fn writer_rejects_after_finalize() {
        let dir = TempDir::new().unwrap();
        let mut writer = DatasetWriter::new(dir.path().to_path_buf()).unwrap();

        let sample = make_sample(100, 1);
        writer.write_sample(&sample).unwrap();
        writer.finalize().unwrap();

        let result = writer.write_sample(&make_sample(200, 1));
        assert!(result.is_err());
    }

    #[test]
    fn writer_empty_dataset() {
        let dir = TempDir::new().unwrap();
        let mut writer = DatasetWriter::new(dir.path().to_path_buf()).unwrap();

        let stats = writer.finalize().unwrap();
        assert_eq!(stats.total_records, 0);
        assert_eq!(stats.total_chunks, 0);
        assert_eq!(stats.total_bytes, 0);
    }

    #[test]
    fn writer_creates_partial_files() {
        let dir = TempDir::new().unwrap();
        let mut writer = DatasetWriter::new(dir.path().to_path_buf()).unwrap();

        let sample = make_sample(100, 1);
        writer.write_sample(&sample).unwrap();
        writer.finalize().unwrap();

        // No .partial files should remain after successful finalize
        let entries: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .path()
                    .extension()
                    .is_some_and(|ext| ext == "partial")
            })
            .collect();
        assert_eq!(entries.len(), 0);
    }
}
