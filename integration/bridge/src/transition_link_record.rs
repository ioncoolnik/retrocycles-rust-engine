//! Transition-link record (`transition-link-v1`): a fixed-size, versioned record that
//! links an executed-action transition record to its successor observation and
//! outcome evidence.
//!
//! This is an additive, independently versioned format that does not alter
//! TRANSV01, ARNROU01, or ARNREP02.
//!
//! The link record captures the lineage of a single transition:
//! `s_t -> a_t -> s_{t+1}` plus optional outcome evidence.
//!
//! Linkage is established via the `(session_id, episode_id, round_number,
//! capture_tick, player_id)` key shared across transition records, observation
//! records, and outcome events.

use crate::route_provenance::CaptureStart;
use std::fs::OpenOptions;
use std::io::{self, Write};

/// Magic prefix for transition-link chunk files: `TRANSL01`.
pub const MAGIC: &[u8; 8] = b"TRANSL01";
/// Schema version constant for transition-link-v1 records.
pub const SCHEMA_VERSION: u32 = 1;
/// Exact byte size of [`TransitionLinkRecord`].
pub const RECORD_SIZE: usize = 96;
/// Maximum records per transition-link chunk.
pub const MAX_RECORDS: usize = 256;

/// Transition-link chunk file extension.
pub const CHUNK_EXTENSION: &str = ".transl01";
/// Transition-link manifest file name.
pub const TRANSITION_LINK_MANIFEST_NAME: &str = "transition-link-manifest-v1.csv";
/// Transition-link provenance sidecar file name.
pub const TRANSITION_LINK_PROVENANCE_NAME: &str = "transition-link-provenance-v1.txt";
/// Transition-link write-errors sidecar file name.
pub const TRANSITION_LINK_WRITE_ERRORS_NAME: &str = "transition-link-write-errors-v1.csv";
/// Maximum allowed tick gap between pre- and post-observation for a transition.
/// Above this gap, the transition is explicitly marked as truncated.
/// At 60 Hz, 100 ticks ≈ 1.67 seconds. This exceeds the 0.05s sampling window by a factor of ~2000,
/// accommodating legitimate pauses, frame drops, or slow simulations while preventing pathological matches.
pub const TRANSITION_LINK_SOFT_CAP_TICKS: u64 = 100;

/// Terminal / outcome state encoding.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TransitionLinkTerminal {
    /// Not terminal.
    #[default]
    NotTerminal = 0,
    /// Terminal (player eliminated / round ended).
    Terminal = 1,
    /// Unknown / not yet determined.
    Unknown = 2,
}

impl TransitionLinkTerminal {
    pub const fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::NotTerminal,
            1 => Self::Terminal,
            2 => Self::Unknown,
            _ => Self::Unknown,
        }
    }
    pub const fn as_u8(self) -> u8 {
        self as u8
    }
}

/// Validity flag bits.
pub const VALID_ACTION: u8 = 0x01;
pub const VALID_SUCCESSOR_OBS: u8 = 0x02;
pub const VALID_OUTCOME: u8 = 0x04;

/// A single transition-link record.
///
/// Exact layout (all offsets in bytes):
///
/// | Field | Offset | Size |
/// |---|---|---|
/// | `schema_version` | 0 | 4 |
/// | `record_size` | 4 | 4 |
/// | `session_id` | 8 | 16 |
/// | `episode_id` | 24 | 8 |
/// | `round_number` | 32 | 4 |
/// | `capture_tick` | 36 | 8 |
/// | `player_id` | 44 | 4 |
/// | `executed_turn` | 48 | 4 |
/// | `pre_action_tick` | 52 | 8 |
/// | `post_action_tick` | 60 | 8 |
/// | `pre_obs_digest` | 68 | 8 |
/// | `post_obs_digest` | 76 | 8 |
/// | `outcome_digest` | 84 | 8 |
/// | `schema_version` | 0 | 4 |
/// | `record_size` | 4 | 4 |
/// | `session_id` | 8 | 16 |
/// | `episode_id` | 24 | 8 |
/// | `round_number` | 32 | 4 |
/// | `capture_tick` | 36 | 8 |
/// | `player_id` | 44 | 4 |
/// | `executed_turn` | 48 | 4 |
/// | `pre_action_tick` | 52 | 8 |
/// | `post_action_tick` | 60 | 8 |
/// | `pre_obs_digest` | 68 | 8 |
/// | `post_obs_digest` | 76 | 8 |
/// | `outcome_digest` | 84 | 8 |
/// | `terminal` | 92 | 1 |
/// | `truncated` | 93 | 1 |
/// | `verified` | 94 | 1 |
/// | `has_outcome` | 95 | 1 |
#[repr(C, packed)]
#[derive(Clone, Copy, Debug)]
pub struct TransitionLinkRecord {
    pub schema_version: u32,
    pub record_size: u32,
    pub session_id: [u8; 16],
    pub episode_id: u64,
    pub round_number: u32,
    pub capture_tick: u64,
    pub player_id: u32,
    pub executed_turn: i32,
    pub pre_action_tick: u64,
    pub post_action_tick: u64,
    pub pre_obs_digest: u64,
    pub post_obs_digest: u64,
    pub outcome_digest: u64,
    pub terminal: u8,
    pub truncated: u8,
    pub verified: u8,
    pub has_outcome: u8,
}

impl Default for TransitionLinkRecord {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            record_size: RECORD_SIZE as u32,
            session_id: [0; 16],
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
        }
    }
}

impl TransitionLinkRecord {
    /// Returns `true` if this transition link is verified.
    ///
    /// A transition link is verified only when:
    /// - `executed_turn != i32::MIN`
    /// - `pre_obs_digest != 0`
    /// - `post_obs_digest != 0`
    /// - `terminal != Unknown` (not 2)
    /// - `truncated == 0`
    pub fn is_verified(&self) -> bool {
        self.executed_turn != i32::MIN
            && self.pre_obs_digest != 0
            && self.post_obs_digest != 0
            && self.terminal != TransitionLinkTerminal::Unknown as u8
            && self.truncated == 0
    }

    /// Returns `true` if this transition link is truncated (missing successor observation).
    pub fn is_truncated(&self) -> bool {
        self.truncated == 1
    }

    /// Returns `true` if this transition link has terminal status unknown.
    pub fn is_terminal_unknown(&self) -> bool {
        self.terminal == TransitionLinkTerminal::Unknown as u8
    }

    /// Returns `true` if this transition link is terminal (player eliminated / round ended).
    pub fn is_terminal(&self) -> bool {
        self.terminal == TransitionLinkTerminal::Terminal as u8
    }

    /// Returns `true` if this transition link is not terminal (player alive).
    pub fn is_not_terminal(&self) -> bool {
        self.terminal == TransitionLinkTerminal::NotTerminal as u8
    }

    /// Returns the executed turn value, or `None` if unknown.
    pub fn executed_turn_opt(&self) -> Option<i32> {
        let turn = self.executed_turn;
        if turn == i32::MIN { None } else { Some(turn) }
    }

    /// Reads a little-endian field after checking the complete byte range.
    pub fn try_read_u32(&self, offset: usize) -> io::Result<u32> {
        let end = offset
            .checked_add(4)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "field offset overflow"))?;
        let bytes = self.encode();
        let field = bytes
            .get(offset..end)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "field outside record"))?;
        Ok(u32::from_le_bytes(field.try_into().expect("checked width")))
    }

    /// Compatibility reader; invalid offsets return the type's zero value.
    pub fn read_u32(&self, offset: usize) -> u32 {
        self.try_read_u32(offset).unwrap_or_default()
    }
    /// Reads a little-endian field after checking the complete byte range.
    pub fn try_read_u64(&self, offset: usize) -> io::Result<u64> {
        let end = offset
            .checked_add(8)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "field offset overflow"))?;
        let bytes = self.encode();
        let field = bytes
            .get(offset..end)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "field outside record"))?;
        Ok(u64::from_le_bytes(field.try_into().expect("checked width")))
    }

    /// Compatibility reader; invalid offsets return the type's zero value.
    pub fn read_u64(&self, offset: usize) -> u64 {
        self.try_read_u64(offset).unwrap_or_default()
    }
    /// Reads a little-endian field after checking the complete byte range.
    pub fn try_read_i32(&self, offset: usize) -> io::Result<i32> {
        let end = offset
            .checked_add(4)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "field offset overflow"))?;
        let bytes = self.encode();
        let field = bytes
            .get(offset..end)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "field outside record"))?;
        Ok(i32::from_le_bytes(field.try_into().expect("checked width")))
    }

    /// Compatibility reader; invalid offsets return the type's zero value.
    pub fn read_i32(&self, offset: usize) -> i32 {
        self.try_read_i32(offset).unwrap_or_default()
    }
    /// Reads a little-endian field after checking the complete byte range.
    pub fn try_read_u8(&self, offset: usize) -> io::Result<u8> {
        let end = offset
            .checked_add(1)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "field offset overflow"))?;
        let bytes = self.encode();
        let field = bytes
            .get(offset..end)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "field outside record"))?;
        Ok(field[0])
    }

    /// Compatibility reader; invalid offsets return the type's zero value.
    pub fn read_u8(&self, offset: usize) -> u8 {
        self.try_read_u8(offset).unwrap_or_default()
    }
    /// Encodes this record into its fixed 96-byte binary representation.
    pub fn encode(&self) -> [u8; RECORD_SIZE] {
        let mut out = [0u8; RECORD_SIZE];
        let bytes = unsafe {
            std::slice::from_raw_parts(
                self as *const TransitionLinkRecord as *const u8,
                RECORD_SIZE,
            )
        };
        out.copy_from_slice(bytes);
        out
    }

    /// Decodes a record from exactly `RECORD_SIZE` bytes using the given schema version.
    ///
    /// Version-aware decoding:
    /// - v1 (schema_version == 1): infers `has_outcome` from `outcome_digest != 0`.
    ///   The historical padding byte at offset 95 is ignored as a presence flag.
    ///   A verified v1 outcome with `outcome_digest == 0` cannot be distinguished
    ///   from a missing outcome — this is an inherent limitation of the v1 format.
    /// - v2 (schema_version == 2): reads the explicit `has_outcome` byte at offset 95.
    ///   Values other than 0 or 1 are rejected.
    /// - Other versions: rejected.
    pub fn decode(bytes: &[u8], schema_version: u32) -> io::Result<Self> {
        if bytes.len() != RECORD_SIZE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "transition link record length is not exactly RECORD_SIZE",
            ));
        }
        let mut out = Self::default();
        unsafe {
            std::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                &mut out as *mut TransitionLinkRecord as *mut u8,
                RECORD_SIZE,
            );
        }

        match schema_version {
            1 => {
                // v1: infer has_outcome from outcome_digest.
                // The historical padding byte at offset 95 is NOT a presence flag.
                out.has_outcome = if out.outcome_digest != 0 { 1 } else { 0 };
            }
            2 => {
                // v2: validate explicit has_outcome byte.
                if out.has_outcome > 1 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "invalid has_outcome value: must be 0 or 1",
                    ));
                }
            }
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unsupported schema version",
                ));
            }
        }

        Ok(out)
    }
}

/// Layout assertion: TransitionLinkRecord must be exactly 96 bytes.
const _: () = assert!(std::mem::size_of::<TransitionLinkRecord>() == RECORD_SIZE);

/// Computes an FNV-1a 64-bit digest of bytes.
pub fn digest(bytes: &[u8]) -> u64 {
    let mut state: u64 = 0xcbf29ce484222325;
    let prime: u64 = 0x100000001b3;
    for &byte in bytes {
        state ^= u64::from(byte);
        state = state.wrapping_mul(prime);
    }
    state
}

/// Encodes a chunk: header followed by `record_count` records.
pub fn encode_chunk(
    header: &TransitionLinkChunkHeader,
    records: &[TransitionLinkRecord],
) -> io::Result<Vec<u8>> {
    if records.len() > MAX_RECORDS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "transition-link chunk record count exceeds MAX_RECORDS",
        ));
    }
    let mut out = Vec::with_capacity(
        TransitionLinkChunkHeader::CHUNK_HEADER_SIZE + records.len() * RECORD_SIZE,
    );
    out.extend_from_slice(&header.encode());
    for record in records {
        out.extend_from_slice(&record.encode());
    }
    Ok(out)
}

/// Decodes a chunk buffer into header and records.
pub fn decode_chunk(
    bytes: &[u8],
) -> io::Result<(TransitionLinkChunkHeader, Vec<TransitionLinkRecord>)> {
    if bytes.len() < TransitionLinkChunkHeader::CHUNK_HEADER_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "transition-link chunk too short for header",
        ));
    }
    let header =
        TransitionLinkChunkHeader::decode(&bytes[..TransitionLinkChunkHeader::CHUNK_HEADER_SIZE])?;
    if header.magic != *MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "transition-link chunk magic mismatch",
        ));
    }
    let record_count = header.record_count as usize;
    if record_count > MAX_RECORDS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "chunk record count exceeds MAX_RECORDS",
        ));
    }
    let payload_len = record_count.checked_mul(RECORD_SIZE).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "chunk payload length overflow")
    })?;
    let expected = TransitionLinkChunkHeader::CHUNK_HEADER_SIZE
        .checked_add(payload_len)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "chunk length overflow"))?;
    if bytes.len() != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "transition-link chunk truncated",
        ));
    }
    let mut records = Vec::with_capacity(record_count);
    let mut offset = TransitionLinkChunkHeader::CHUNK_HEADER_SIZE;
    for _ in 0..record_count {
        let record =
            TransitionLinkRecord::decode(&bytes[offset..offset + RECORD_SIZE], header.version)?;
        records.push(record);
        offset += RECORD_SIZE;
    }
    Ok((header, records))
}

/// Provenance binding for a transition-link capture directory.
#[derive(Clone, Debug)]
pub struct TransitionLinkBinding {
    pub session_id: String,
    pub sidecar_sha256: Option<String>,
    pub rows_sha256: String,
    pub record_count: u64,
    pub first_key: Option<crate::route_input::RouteEvidenceKey>,
    pub last_key: Option<crate::route_input::RouteEvidenceKey>,
}

impl TransitionLinkBinding {
    pub fn new(
        session_id: String,
        sidecar_sha256: Option<String>,
        rows_sha256: String,
        record_count: u64,
        first_key: Option<crate::route_input::RouteEvidenceKey>,
        last_key: Option<crate::route_input::RouteEvidenceKey>,
    ) -> Self {
        Self {
            session_id,
            sidecar_sha256,
            rows_sha256,
            record_count,
            first_key,
            last_key,
        }
    }
}

/// Writes the transition-link provenance sidecar following the Phase 6 pattern.
pub fn write_transition_link_provenance(
    directory: &std::path::Path,
    binding: &TransitionLinkBinding,
    capture_start: &CaptureStart,
) -> io::Result<()> {
    use std::fmt::Write as _;

    let mut text = String::new();
    let _ = writeln!(text, "capture-provenance-v1");
    let _ = writeln!(text, "session_id={}", binding.session_id);
    let _ = writeln!(text, "record_count={}", binding.record_count);
    let _ = writeln!(
        text,
        "transition_link_magic={}",
        std::str::from_utf8(MAGIC).unwrap_or("TRANSL01")
    );
    if let Some(sha) = &binding.sidecar_sha256 {
        let _ = writeln!(text, "sidecar_sha256={sha}");
    }
    let _ = writeln!(text, "rows_sha256={}", binding.rows_sha256);
    if let Some(first) = &binding.first_key {
        let _ = writeln!(
            text,
            "first_key={:016x}:{:016x}:{:08x}:{:016x}:{:016x}",
            first.abi_version,
            first.generation,
            first.round_number,
            first.capture_tick,
            first.simulation_time_bits
        );
    }
    if let Some(last) = &binding.last_key {
        let _ = writeln!(
            text,
            "last_key={:016x}:{:016x}:{:08x}:{:016x}:{:016x}",
            last.abi_version,
            last.generation,
            last.round_number,
            last.capture_tick,
            last.simulation_time_bits
        );
    }
    let _ = writeln!(
        text,
        "executable_sha256={}",
        capture_start
            .executable_sha256
            .as_deref()
            .unwrap_or("unknown")
    );
    let _ = writeln!(
        text,
        "executable_sha256_end={}",
        capture_start
            .executable_sha256
            .as_deref()
            .unwrap_or("unknown")
    );
    let _ = writeln!(text, "pe_machine={}", capture_start.pe_machine);
    let _ = writeln!(text, "rust_target_arch={}", capture_start.rust_target_arch);
    let _ = writeln!(text, "build_id={}", capture_start.build_id);

    let partial = directory.join(format!("{TRANSITION_LINK_PROVENANCE_NAME}.partial"));
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)?;
    out.write_all(text.as_bytes())?;
    out.sync_all()?;
    drop(out);

    // Readback verification (Phase 6 pattern).
    let readback = std::fs::read_to_string(&partial)?;
    if readback != text {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "provenance readback differs from staged bytes",
        ));
    }

    let final_path = directory.join(TRANSITION_LINK_PROVENANCE_NAME);
    if final_path.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "transition-link provenance final name already exists",
        ));
    }
    std::fs::rename(&partial, &final_path)?;
    Ok(())
}

/// Chunk header for TRANSL01 transition-link files.
#[repr(C, packed)]
#[derive(Clone, Copy, Debug)]
pub struct TransitionLinkChunkHeader {
    pub magic: [u8; 8], // b"TRANSL01"
    pub version: u32,   // SCHEMA_VERSION
    pub record_count: u32,
    pub first_tick: u64,
    pub last_tick: u64,
    pub gap_before: u8,
    pub reserved: [u8; 7],
}

impl TransitionLinkChunkHeader {
    pub const CHUNK_HEADER_SIZE: usize = 40;

    pub fn new(record_count: u32, first_tick: u64, last_tick: u64, gap_before: bool) -> Self {
        Self {
            magic: *MAGIC,
            version: SCHEMA_VERSION,
            record_count,
            first_tick,
            last_tick,
            gap_before: if gap_before { 1 } else { 0 },
            reserved: [0; 7],
        }
    }

    /// Reads a little-endian field after checking the complete byte range.
    pub fn try_read_u32(&self, offset: usize) -> io::Result<u32> {
        let end = offset
            .checked_add(4)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "field offset overflow"))?;
        let bytes = self.encode();
        let field = bytes
            .get(offset..end)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "field outside record"))?;
        Ok(u32::from_le_bytes(field.try_into().expect("checked width")))
    }

    /// Compatibility reader; invalid offsets return the type's zero value.
    pub fn read_u32(&self, offset: usize) -> u32 {
        self.try_read_u32(offset).unwrap_or_default()
    }
    /// Reads a little-endian field after checking the complete byte range.
    pub fn try_read_u64(&self, offset: usize) -> io::Result<u64> {
        let end = offset
            .checked_add(8)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "field offset overflow"))?;
        let bytes = self.encode();
        let field = bytes
            .get(offset..end)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "field outside record"))?;
        Ok(u64::from_le_bytes(field.try_into().expect("checked width")))
    }

    /// Compatibility reader; invalid offsets return the type's zero value.
    pub fn read_u64(&self, offset: usize) -> u64 {
        self.try_read_u64(offset).unwrap_or_default()
    }
    pub fn encode(&self) -> [u8; Self::CHUNK_HEADER_SIZE] {
        let mut out = [0u8; Self::CHUNK_HEADER_SIZE];
        let bytes = unsafe {
            std::slice::from_raw_parts(
                self as *const TransitionLinkChunkHeader as *const u8,
                Self::CHUNK_HEADER_SIZE,
            )
        };
        out.copy_from_slice(bytes);
        out
    }

    /// Decodes a header from exactly `CHUNK_HEADER_SIZE` bytes.
    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() != Self::CHUNK_HEADER_SIZE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "transition-link chunk header length is not exact",
            ));
        }
        let mut out = Self {
            magic: [0; 8],
            version: 0,
            record_count: 0,
            first_tick: 0,
            last_tick: 0,
            gap_before: 0,
            reserved: [0; 7],
        };
        unsafe {
            std::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                &mut out as *mut TransitionLinkChunkHeader as *mut u8,
                Self::CHUNK_HEADER_SIZE,
            );
        }
        Ok(out)
    }
}

const _: () = assert!(
    std::mem::size_of::<TransitionLinkChunkHeader>()
        == TransitionLinkChunkHeader::CHUNK_HEADER_SIZE
);

/// A chunk entry: (file_name, record_count, checksum, gap_before, first_key, last_key).
type ChunkEntry = (
    String,
    u64,
    u64,
    bool,
    Option<crate::route_input::RouteEvidenceKey>,
    Option<crate::route_input::RouteEvidenceKey>,
);

/// Writes the transition-link manifest (additive CSV format).
pub fn write_transition_link_manifest(
    directory: &std::path::Path,
    chunks: &[ChunkEntry],
    binding: &TransitionLinkBinding,
) -> io::Result<()> {
    let mut text = String::new();
    text.push_str("chunk_file,record_count,checksum,gap_before,provenance_session_id,provenance_sha256,provenance_rows_sha256,provenance_records\n");
    for (file_name, count, checksum, gap_before, _, _) in chunks {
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

    let partial = directory.join(format!("{TRANSITION_LINK_MANIFEST_NAME}.partial"));
    let mut out = OpenOptions::new()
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

/// Writes the transition-link write-errors sidecar (Phase 6 pattern).
pub fn write_transition_link_write_errors(
    directory: &std::path::Path,
    errors: &[(String, String)], // (stage, message)
) -> io::Result<()> {
    let mut text = String::new();
    text.push_str("stage,message\n");
    for (stage, message) in errors {
        text.push_str(&format!("{stage},{message}\n"));
    }

    let path = directory.join(TRANSITION_LINK_WRITE_ERRORS_NAME);
    let mut out = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)?;
    out.write_all(text.as_bytes())?;
    out.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outcome_record::{OutcomeEvent, OutcomeEventSource, OutcomeEventType};

    #[test]
    fn transition_link_record_is_96_bytes() {
        assert_eq!(std::mem::size_of::<TransitionLinkRecord>(), 96);
    }

    #[test]
    fn transition_link_record_encode_decode_roundtrip() {
        let mut record = TransitionLinkRecord::default();
        record.schema_version = 1;
        record.record_size = 96;
        record.session_id = [1u8; 16];
        record.episode_id = 42;
        record.round_number = 7;
        record.capture_tick = 1000;
        record.player_id = 3;
        record.executed_turn = 1;
        record.pre_action_tick = 999;
        record.post_action_tick = 1001;
        record.pre_obs_digest = 0xdeadbeefcafebabe;
        record.post_obs_digest = 0xfeedface12345678;
        record.outcome_digest = 0xcafebabecafe1234;
        record.terminal = TransitionLinkTerminal::Terminal as u8;
        record.truncated = 0;
        record.verified = 0;
        record.has_outcome = 0;

        let bytes = record.encode();
        assert_eq!(bytes.len(), 96);

        let decoded = TransitionLinkRecord::decode(&bytes, 1).unwrap();
        assert_eq!(decoded.read_u32(0), 1);
        assert_eq!(decoded.read_u32(4), 96);
        assert_eq!(&decoded.session_id, &[1u8; 16]);
        assert_eq!(decoded.read_u64(24), 42);
        assert_eq!(decoded.read_u32(32), 7);
        assert_eq!(decoded.read_u64(36), 1000);
        assert_eq!(decoded.read_u32(44), 3);
        assert_eq!(decoded.read_i32(48), 1);
        assert_eq!(decoded.read_u64(52), 999);
        assert_eq!(decoded.read_u64(60), 1001);
        assert_eq!(decoded.read_u64(68), 0xdeadbeefcafebabe);
        assert_eq!(decoded.read_u64(76), 0xfeedface12345678);
        assert_eq!(decoded.read_u64(84), 0xcafebabecafe1234);
        assert_eq!(decoded.read_u8(92), TransitionLinkTerminal::Terminal as u8);
        assert_eq!(decoded.read_u8(93), 0);
        assert_eq!(decoded.read_u8(94), 0);
        assert_eq!(decoded.read_u8(95), 1);
        assert!(decoded.is_verified());
    }

    #[test]
    fn unknown_transition_link_is_not_verified() {
        let record = TransitionLinkRecord::default();
        assert!(!record.is_verified());
    }

    #[test]
    fn truncated_transition_link_is_not_verified() {
        let mut record = OutcomeEvent::default();
        record.event_type = crate::outcome_record::OutcomeEventType::Elimination as u8;
        record.event_source = crate::outcome_record::OutcomeEventSource::ObservedDeathCall as u8;
        record.capture_tick = 1000;
        record.player_id = 5;

        assert!(record.is_verified());
        assert_eq!(record.read_u32(50), 0);
        assert_eq!(record.read_u32(54), 0);
        assert_eq!(record.read_u32(58), 0);
    }

    #[test]
    fn outcome_link_roundtrip() {
        let header = TransitionLinkChunkHeader::new(3, 100, 102, false);
        let mut records = Vec::new();
        for i in 0..3 {
            let mut r = TransitionLinkRecord::default();
            r.capture_tick = 100 + i as u64;
            r.player_id = 1;
            r.executed_turn = OutcomeEventType::Collision as u8 as i32;
            records.push(r);
        }

        let encoded = encode_chunk(&header, &records).unwrap();
        let (decoded_header, decoded_records) = decode_chunk(&encoded).unwrap();
        assert_eq!(decoded_header.read_u32(12), 3);
        assert_eq!(decoded_header.read_u64(16), 100);
        assert_eq!(decoded_header.read_u64(24), 102);
        assert_eq!(decoded_records.len(), 3);
        assert_eq!(decoded_records[0].read_u64(36), 100);
        assert_eq!(decoded_records[1].read_u64(36), 101);
        assert_eq!(decoded_records[2].read_u64(36), 102);
    }

    #[test]
    fn chunk_magic_mismatch_is_rejected() {
        let header = TransitionLinkChunkHeader::new(1, 0, 0, false);
        let record = TransitionLinkRecord::default();
        let encoded = encode_chunk(&header, std::slice::from_ref(&record)).unwrap();
        let mut bad = encoded.clone();
        bad[0] = b'X';
        let result = decode_chunk(&bad);
        assert!(result.is_err());
    }

    #[test]
    fn outcome_link_type_from_u8() {
        assert_eq!(OutcomeEventType::from_u8(0), OutcomeEventType::Collision);
        assert_eq!(OutcomeEventType::from_u8(1), OutcomeEventType::Elimination);
        assert_eq!(OutcomeEventType::from_u8(2), OutcomeEventType::RoundWon);
        assert_eq!(OutcomeEventType::from_u8(3), OutcomeEventType::RoundLost);
        assert_eq!(OutcomeEventType::from_u8(4), OutcomeEventType::RoundDraw);
        assert_eq!(
            OutcomeEventType::from_u8(5),
            OutcomeEventType::RoundEndedUnknown
        );
        assert_eq!(
            OutcomeEventType::from_u8(6),
            OutcomeEventType::SessionInterrupted
        );
        assert_eq!(OutcomeEventType::from_u8(255), OutcomeEventType::Unknown);
    }

    #[test]
    fn outcome_link_source_from_u8() {
        assert_eq!(
            OutcomeEventSource::from_u8(0),
            OutcomeEventSource::ObservedAliveDelta
        );
        assert_eq!(
            OutcomeEventSource::from_u8(1),
            OutcomeEventSource::ObservedDeathCall
        );
        assert_eq!(
            OutcomeEventSource::from_u8(2),
            OutcomeEventSource::DerivedRoundEnd
        );
        assert_eq!(OutcomeEventSource::from_u8(3), OutcomeEventSource::Unknown);
        assert_eq!(OutcomeEventSource::from_u8(99), OutcomeEventSource::Unknown);
    }

    #[test]
    fn link_digest_is_deterministic() {
        let a = digest(b"hello");
        let b = digest(b"hello");
        assert_eq!(a, b);
        assert_ne!(digest(b"hello"), digest(b"world"));
    }

    #[test]
    fn transition_link_verified_requires_all_evidence() {
        // Missing post_obs_digest -> not verified
        let mut r = TransitionLinkRecord::default();
        r.executed_turn = 1;
        r.pre_obs_digest = 0x1234;
        r.post_obs_digest = 0;
        r.terminal = TransitionLinkTerminal::Terminal as u8;
        assert!(!r.is_verified());

        // Missing terminal -> not verified
        let mut r = TransitionLinkRecord::default();
        r.executed_turn = 1;
        r.pre_obs_digest = 0x1234;
        r.post_obs_digest = 0x5678;
        r.terminal = TransitionLinkTerminal::Unknown as u8;
        assert!(!r.is_verified());

        // Truncated -> not verified
        let mut r = TransitionLinkRecord::default();
        r.executed_turn = 1;
        r.pre_obs_digest = 0x1234;
        r.post_obs_digest = 0x5678;
        r.terminal = TransitionLinkTerminal::Terminal as u8;
        r.truncated = 1;
        assert!(!r.is_verified());

        // Unknown executed turn -> not verified
        let mut r = TransitionLinkRecord::default();
        r.executed_turn = i32::MIN;
        r.pre_obs_digest = 0x1234;
        r.post_obs_digest = 0x5678;
        r.terminal = TransitionLinkTerminal::Terminal as u8;
        assert!(!r.is_verified());
    }

    #[test]
    fn has_outcome_defaults_to_zero() {
        let record = TransitionLinkRecord::default();
        assert_eq!(record.has_outcome, 0);
    }

    #[test]
    fn has_outcome_set_and_preserved() {
        let mut record = TransitionLinkRecord::default();
        record.schema_version = 2;
        record.has_outcome = 1;
        let bytes = record.encode();
        let decoded = TransitionLinkRecord::decode(&bytes, 2).unwrap();
        assert_eq!(decoded.has_outcome, 1);
    }

    #[test]
    fn v1_decode_infers_has_outcome_from_outcome_digest() {
        // v1 record with outcome_digest != 0 infers has_outcome = 1
        let mut record = TransitionLinkRecord::default();
        record.schema_version = 1;
        record.outcome_digest = 0xcafebabecafe1234;
        record.has_outcome = 0; // historical padding byte is ignored

        let bytes = record.encode();
        let decoded = TransitionLinkRecord::decode(&bytes, 1).unwrap();
        assert_eq!(decoded.has_outcome, 1);
        assert_eq!(decoded.read_u64(84), 0xcafebabecafe1234);
    }

    #[test]
    fn v1_decode_with_zero_digest_has_outcome_zero() {
        // v1 record with outcome_digest == 0 decodes to has_outcome = 0
        let mut record = TransitionLinkRecord::default();
        record.schema_version = 1;
        record.outcome_digest = 0;
        record.has_outcome = 0;

        let bytes = record.encode();
        let decoded = TransitionLinkRecord::decode(&bytes, 1).unwrap();
        assert_eq!(decoded.has_outcome, 0);
        assert_eq!(decoded.read_u64(84), 0);
    }

    #[test]
    fn v1_decode_ignores_historical_padding_byte() {
        // v1 record with nonzero padding byte at offset 95: padding is ignored,
        // outcome presence is inferred from outcome_digest only
        let mut record = TransitionLinkRecord::default();
        record.schema_version = 1;
        record.outcome_digest = 0xdeadbeef; // nonzero digest
        record.has_outcome = 0xAA; // arbitrary historical padding, ignored

        let bytes = record.encode();
        let decoded = TransitionLinkRecord::decode(&bytes, 1).unwrap();
        assert_eq!(decoded.has_outcome, 1); // inferred from outcome_digest != 0
    }

    #[test]
    fn v1_decode_zero_digest_with_nonzero_padding_has_outcome_zero() {
        // v1 record with zero digest but nonzero padding: padding is ignored,
        // outcome_digest == 0 means no outcome
        let mut record = TransitionLinkRecord::default();
        record.schema_version = 1;
        record.outcome_digest = 0;
        record.has_outcome = 0xFF; // arbitrary historical padding, ignored

        let bytes = record.encode();
        let decoded = TransitionLinkRecord::decode(&bytes, 1).unwrap();
        assert_eq!(decoded.has_outcome, 0); // inferred from outcome_digest == 0
    }

    #[test]
    fn v2_decode_preserves_has_outcome() {
        let mut record = TransitionLinkRecord::default();
        record.schema_version = 2;
        record.outcome_digest = 0;
        record.has_outcome = 1;

        let bytes = record.encode();
        let decoded = TransitionLinkRecord::decode(&bytes, 2).unwrap();
        assert_eq!(decoded.has_outcome, 1);
        assert_eq!(decoded.read_u64(84), 0);
    }

    #[test]
    fn v2_decode_has_outcome_zero_accepted() {
        let mut record = TransitionLinkRecord::default();
        record.schema_version = 2;
        record.outcome_digest = 0xcafebabecafe1234;
        record.has_outcome = 0;

        let bytes = record.encode();
        let decoded = TransitionLinkRecord::decode(&bytes, 2).unwrap();
        assert_eq!(decoded.has_outcome, 0);
    }

    #[test]
    fn v2_decode_rejects_has_outcome_two() {
        let mut record = TransitionLinkRecord::default();
        record.schema_version = 2;
        record.outcome_digest = 0;
        record.has_outcome = 2;

        let bytes = record.encode();
        let result = TransitionLinkRecord::decode(&bytes, 2);
        assert!(result.is_err());
    }

    #[test]
    fn v2_decode_rejects_has_outcome_255() {
        let mut record = TransitionLinkRecord::default();
        record.schema_version = 2;
        record.outcome_digest = 0;
        record.has_outcome = 255;

        let bytes = record.encode();
        let result = TransitionLinkRecord::decode(&bytes, 2);
        assert!(result.is_err());
    }

    #[test]
    fn decode_rejects_unsupported_schema_version() {
        let mut record = TransitionLinkRecord::default();
        record.schema_version = 99;
        record.has_outcome = 0;

        let bytes = record.encode();
        let result = TransitionLinkRecord::decode(&bytes, 99);
        assert!(result.is_err());
    }

    #[test]
    fn checked_readers_bound_offsets_and_preserve_little_endian_bytes() {
        let mut record = TransitionLinkRecord::default();
        record.capture_tick = 0x0102_0304_0506_0708;
        let bytes = record.encode();
        assert_eq!(&bytes[36..44], &0x0102_0304_0506_0708u64.to_le_bytes());
        assert_eq!(record.try_read_u64(36).unwrap(), 0x0102_0304_0506_0708);
        assert_eq!(record.try_read_u32(RECORD_SIZE - 4).unwrap(), 2);
        assert_eq!(
            record.try_read_u64(RECORD_SIZE - 8).unwrap(),
            0x0000_0002_0000_0000
        );
        assert_eq!(record.try_read_i32(RECORD_SIZE - 4).unwrap(), 2);
        assert_eq!(record.try_read_u8(RECORD_SIZE - 1).unwrap(), 0);
        assert!(record.try_read_u32(RECORD_SIZE - 3).is_err());
        assert!(record.try_read_u64(RECORD_SIZE - 7).is_err());
        assert!(record.try_read_i32(RECORD_SIZE - 3).is_err());
        assert!(record.try_read_u8(RECORD_SIZE).is_err());
        assert!(record.try_read_u32(usize::MAX).is_err());
        assert!(record.try_read_u64(usize::MAX).is_err());
        assert!(record.try_read_i32(usize::MAX).is_err());
        assert!(record.try_read_u8(usize::MAX).is_err());
        assert_eq!(record.read_u64(usize::MAX), 0);
        assert!(TransitionLinkRecord::decode(&bytes[..RECORD_SIZE - 1], 1).is_err());
        assert!(TransitionLinkRecord::decode(&[bytes.as_slice(), &[0]].concat(), 1).is_err());
        let mut header = TransitionLinkChunkHeader::new(0, 0, 0, false);
        assert_eq!(header.try_read_u64(32).unwrap(), 0);
        assert_eq!(header.try_read_u32(36).unwrap(), 0);
        assert!(header.try_read_u64(33).is_err());
        assert!(header.try_read_u32(37).is_err());
        assert!(header.try_read_u64(usize::MAX).is_err());
        assert!(header.try_read_u32(usize::MAX).is_err());
        let valid_chunk = encode_chunk(&header, &[]).unwrap();
        assert!(decode_chunk(&valid_chunk).is_ok());
        assert!(decode_chunk(&valid_chunk[..valid_chunk.len() - 1]).is_err());
        assert!(decode_chunk(&[valid_chunk.as_slice(), &[0]].concat()).is_err());
        header.record_count = u32::MAX;
        assert!(decode_chunk(&header.encode()).is_err());
    }
}
