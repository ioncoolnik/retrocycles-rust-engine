//! Transition record (`transition-v1`): a fixed-size, versioned record of a
//! successfully applied native turn action.
//!
//! This is the Rust-side representation of the `a_t` component of the
//! `(s_t, a_t, s_{t+1}, r_t, terminal_t)` transition tuple.
//!
//! The record is exactly 112 bytes, `#[repr(C, packed)]`, layout-asserted, and
//! magic-prefixed with `TRANSV01`. The C++ capture hook writes these into a
//! bounded queue that Rust drains into bounded sidecar chunks.
//!
//! Observations are not embedded inline; they are referenced by digest and
//! stored in the associated ARNROU01 chunks.

use crate::route_provenance::CaptureStart;
use std::io::{self, Write};

/// Magic prefix for transition chunk files: `TRANSV01`.
pub const MAGIC: &[u8; 8] = b"TRANSV01";
/// Schema version constant for transition-v1 records.
pub const SCHEMA_VERSION: u32 = 1;
/// Exact byte size of [`TransitionRecord`].
pub const RECORD_SIZE: usize = 112;
/// Maximum records per transition chunk.
pub const MAX_RECORDS: usize = 256;

/// Transition chunk file extension.
pub const CHUNK_EXTENSION: &str = ".trnsv01";
/// Transition manifest file name.
pub const TRANSITION_MANIFEST_NAME: &str = "transition-manifest-v1.csv";
/// Transition provenance sidecar file name.
pub const TRANSITION_PROVENANCE_NAME: &str = "transition-provenance-v1.txt";
/// Transition write-errors sidecar file name.
pub const TRANSITION_WRITE_ERRORS_NAME: &str = "transition-write-errors-v1.csv";

/// Source of the executed action. Matches the C++ call-context attribution.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ActionSource {
    /// Interface does not exist in this build.
    #[default]
    Unavailable = 0,
    /// Human player input via `su_HandleEvent`.
    Human = 1,
    /// Native bot AI `Activate`.
    NativeBot = 2,
    /// Policy / planner decision (shadow only, never conflated with executed).
    Policy = 3,
    /// Source cannot be determined.
    Unknown = 255,
}

impl ActionSource {
    pub const fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Unavailable,
            1 => Self::Human,
            2 => Self::NativeBot,
            3 => Self::Policy,
            255 => Self::Unknown,
            _ => Self::Unknown,
        }
    }
    pub const fn as_u8(self) -> u8 {
        self as u8
    }
}

/// Terminal / outcome state encoding.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TransitionTerminal {
    /// Not terminal.
    #[default]
    NotTerminal = 0,
    /// Terminal (player eliminated / round ended).
    Terminal = 1,
    /// Unknown / not yet determined.
    Unknown = 2,
}

impl TransitionTerminal {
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

/// A single executed-action transition record.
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
/// | `action_source` | 48 | 1 |
/// | `executed_turn` | 52 | 4 |
/// | `proposed_turn` | 56 | 4 |
/// | `legal_turns` | 60 | 4 |
/// | `pre_action_tick` | 64 | 8 |
/// | `post_action_tick` | 72 | 8 |
/// | `pre_obs_digest` | 80 | 8 |
/// | `post_obs_digest` | 88 | 8 |
/// | `collision` | 96 | 1 |
/// | `elimination` | 97 | 1 |
/// | `round_complete` | 98 | 1 |
/// | `round_outcome` | 99 | 1 |
/// | `terminal` | 100 | 1 |
/// | `truncated` | 101 | 1 |
/// | `padding` | 102 | 2 |
/// | `reserved` | 104 | 8 |
#[repr(C, packed)]
#[derive(Clone, Copy, Debug)]
pub struct TransitionRecord {
    pub schema_version: u32,
    pub record_size: u32,
    pub session_id: [u8; 16],
    pub episode_id: u64,
    pub round_number: u32,
    pub capture_tick: u64,
    pub player_id: u32,
    pub action_source: u8,
    /// Explicit padding to align executed_turn at offset 52 per the design.
    pub _pad_49_51: [u8; 3],
    pub executed_turn: i32,
    pub proposed_turn: i32,
    pub legal_turns: u32,
    pub pre_action_tick: u64,
    pub post_action_tick: u64,
    pub pre_obs_digest: u64,
    pub post_obs_digest: u64,
    pub collision: u8,
    pub elimination: u8,
    pub round_complete: u8,
    pub round_outcome: u8,
    pub terminal: u8,
    pub truncated: u8,
    pub padding: [u8; 2],
    pub reserved: u64,
}

impl Default for TransitionRecord {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            record_size: RECORD_SIZE as u32,
            session_id: [0; 16],
            episode_id: 0,
            round_number: 0,
            capture_tick: 0,
            player_id: 0,
            action_source: ActionSource::Unknown as u8,
            _pad_49_51: [0; 3],
            executed_turn: i32::MIN,
            proposed_turn: i32::MIN,
            legal_turns: 0,
            pre_action_tick: 0,
            post_action_tick: 0,
            pre_obs_digest: 0,
            post_obs_digest: 0,
            collision: 2,       // unknown
            elimination: 2,     // unknown
            round_complete: 2,  // unknown
            round_outcome: 255, // unknown
            terminal: TransitionTerminal::Unknown as u8,
            truncated: 0,
            padding: [0; 2],
            reserved: 0,
        }
    }
}

impl TransitionRecord {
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
    /// Returns `true` if this record represents a verified transition.
    ///
    /// A transition is verified only when: `action_source != unknown`,
    /// `executed_turn != unknown`, both observation digests present,
    /// and `terminal` known.
    pub fn is_verified(&self) -> bool {
        self.read_u8(48) != ActionSource::Unknown as u8
            && self.read_i32(52) != i32::MIN
            && self.read_u64(80) != 0
            && self.read_u64(88) != 0
            && self.read_u8(100) != TransitionTerminal::Unknown as u8
            && self.read_u8(101) == 0
    }

    /// Returns `true` if this transition is truncated (missing post-action evidence).
    pub fn is_truncated(&self) -> bool {
        self.read_u8(101) == 1
    }

    /// Returns the executed turn value, or `None` if unknown.
    pub fn executed_turn_opt(&self) -> Option<i32> {
        let turn = self.read_i32(52);
        if turn == i32::MIN { None } else { Some(turn) }
    }

    /// Encodes this record into its fixed 112-byte binary representation.
    pub fn encode(&self) -> [u8; RECORD_SIZE] {
        let mut out = [0u8; RECORD_SIZE];
        let bytes = unsafe {
            std::slice::from_raw_parts(self as *const TransitionRecord as *const u8, RECORD_SIZE)
        };
        out.copy_from_slice(bytes);
        out
    }

    /// Decodes a record from exactly `RECORD_SIZE` bytes.
    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() != RECORD_SIZE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "transition record length is not exactly RECORD_SIZE",
            ));
        }
        let mut out = Self::default();
        unsafe {
            std::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                &mut out as *mut TransitionRecord as *mut u8,
                RECORD_SIZE,
            );
        }
        Ok(out)
    }
}

/// Layout assertion: TransitionRecord must be exactly 112 bytes.
const _: () = assert!(std::mem::size_of::<TransitionRecord>() == RECORD_SIZE);
const _: () = assert!(std::mem::align_of::<TransitionRecord>() == 1);
const _: () = assert!(std::mem::offset_of!(TransitionRecord, capture_tick) == 36);
const _: () = assert!(std::mem::offset_of!(TransitionRecord, player_id) == 44);
const _: () = assert!(std::mem::offset_of!(TransitionRecord, executed_turn) == 52);
const _: () = assert!(std::mem::offset_of!(TransitionRecord, pre_obs_digest) == 80);
const _: () = assert!(std::mem::offset_of!(TransitionRecord, reserved) == 104);

/// Chunk header for TRANSV01 transition files.
#[repr(C, packed)]
#[derive(Clone, Copy, Debug)]
pub struct TransitionChunkHeader {
    pub magic: [u8; 8], // b"TRANSV01"
    pub version: u32,   // SCHEMA_VERSION
    pub record_count: u32,
    pub first_tick: u64,
    pub last_tick: u64,
    pub gap_before: u8,
    pub reserved: [u8; 7],
}

impl TransitionChunkHeader {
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
                self as *const TransitionChunkHeader as *const u8,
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
                "transition chunk header length is not exact",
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
                &mut out as *mut TransitionChunkHeader as *mut u8,
                Self::CHUNK_HEADER_SIZE,
            );
        }
        Ok(out)
    }
}

const _: () = assert!(
    std::mem::size_of::<TransitionChunkHeader>() == TransitionChunkHeader::CHUNK_HEADER_SIZE
);

/// Computes an FNV-1a 64-bit digest of serialized observation bytes.
pub fn obs_digest(bytes: &[u8]) -> u64 {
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
    header: &TransitionChunkHeader,
    records: &[TransitionRecord],
) -> io::Result<Vec<u8>> {
    if records.len() > MAX_RECORDS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "transition chunk record count exceeds MAX_RECORDS",
        ));
    }
    let mut out =
        Vec::with_capacity(TransitionChunkHeader::CHUNK_HEADER_SIZE + records.len() * RECORD_SIZE);
    out.extend_from_slice(&header.encode());
    for record in records {
        out.extend_from_slice(&record.encode());
    }
    Ok(out)
}

/// Decodes a chunk buffer into header and records.
pub fn decode_chunk(bytes: &[u8]) -> io::Result<(TransitionChunkHeader, Vec<TransitionRecord>)> {
    if bytes.len() < TransitionChunkHeader::CHUNK_HEADER_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "transition chunk too short for header",
        ));
    }
    let header = TransitionChunkHeader::decode(&bytes[..TransitionChunkHeader::CHUNK_HEADER_SIZE])?;
    if header.magic != *MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "transition chunk magic mismatch",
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
    let expected = TransitionChunkHeader::CHUNK_HEADER_SIZE
        .checked_add(payload_len)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "chunk length overflow"))?;
    if bytes.len() != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "transition chunk truncated",
        ));
    }
    let mut records = Vec::with_capacity(record_count);
    let mut offset = TransitionChunkHeader::CHUNK_HEADER_SIZE;
    for _ in 0..record_count {
        let record = TransitionRecord::decode(&bytes[offset..offset + RECORD_SIZE])?;
        records.push(record);
        offset += RECORD_SIZE;
    }
    Ok((header, records))
}

/// Provenance binding for a transition capture directory.
#[derive(Clone, Debug)]
pub struct TransitionBinding {
    pub session_id: String,
    pub sidecar_sha256: Option<String>,
    pub rows_sha256: String,
    pub record_count: u64,
    pub first_key: Option<crate::route_input::RouteEvidenceKey>,
    pub last_key: Option<crate::route_input::RouteEvidenceKey>,
}

impl TransitionBinding {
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

/// Writes the transition provenance sidecar following the Phase 6 pattern.
pub fn write_transition_provenance(
    directory: &std::path::Path,
    binding: &TransitionBinding,
    capture_start: &CaptureStart,
) -> io::Result<()> {
    use std::fmt::Write as _;

    let mut text = String::new();
    let _ = writeln!(text, "capture-provenance-v1");
    let _ = writeln!(text, "session_id={}", binding.session_id);
    let _ = writeln!(text, "record_count={}", binding.record_count);
    let _ = writeln!(
        text,
        "transition_magic={}",
        std::str::from_utf8(MAGIC).unwrap_or("TRANSV01")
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
            "last_key={:016x}:{:016x}:{:016x}:{:016x}:{:016x}",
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

    let partial = directory.join(format!("{TRANSITION_PROVENANCE_NAME}.partial"));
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

    let final_path = directory.join(TRANSITION_PROVENANCE_NAME);
    if final_path.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "transition provenance final name already exists",
        ));
    }
    std::fs::rename(&partial, &final_path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transition_record_is_112_bytes() {
        assert_eq!(std::mem::size_of::<TransitionRecord>(), 112);
    }

    #[test]
    fn transition_record_encode_decode_roundtrip() {
        let mut record = TransitionRecord::default();
        record.schema_version = 1;
        record.record_size = 112;
        record.session_id = [1u8; 16];
        record.episode_id = 42;
        record.round_number = 7;
        record.capture_tick = 1000;
        record.player_id = 3;
        record.action_source = ActionSource::Human as u8;
        record.executed_turn = 1;
        record.proposed_turn = 1;
        record.legal_turns = 0b11;
        record.pre_action_tick = 999;
        record.post_action_tick = 1001;
        record.pre_obs_digest = 0xdeadbeefcafebabe;
        record.post_obs_digest = 0xfeedface12345678;
        record.collision = 0;
        record.elimination = 0;
        record.round_complete = 1;
        record.round_outcome = 1;
        record.terminal = TransitionTerminal::Terminal as u8;
        record.truncated = 0;
        record.padding = [0; 2];
        record.reserved = 0;

        let bytes = record.encode();
        assert_eq!(bytes.len(), 112);

        let decoded = TransitionRecord::decode(&bytes).unwrap();
        // Read fields via safe accessors (packed struct, fields may be unaligned).
        assert_eq!(decoded.read_u32(0), 1);
        assert_eq!(decoded.read_u32(4), 112);
        assert_eq!(&decoded.session_id, &[1u8; 16]);
        assert_eq!(decoded.read_u64(24), 42);
        assert_eq!(decoded.read_u32(32), 7);
        assert_eq!(decoded.read_u64(36), 1000);
        assert_eq!(decoded.read_u32(44), 3);
        assert_eq!(decoded.read_u8(48), ActionSource::Human as u8);
        assert_eq!(decoded.read_i32(52), 1);
        assert_eq!(decoded.read_i32(56), 1);
        assert_eq!(decoded.read_u32(60), 0b11);
        assert_eq!(decoded.read_u64(64), 999);
        assert_eq!(decoded.read_u64(72), 1001);
        assert_eq!(decoded.read_u64(80), 0xdeadbeefcafebabe);
        assert_eq!(decoded.read_u64(88), 0xfeedface12345678);
        assert_eq!(decoded.read_u8(96), 0);
        assert_eq!(decoded.read_u8(97), 0);
        assert_eq!(decoded.read_u8(98), 1);
        assert_eq!(decoded.read_u8(99), 1);
        assert_eq!(decoded.read_u8(100), TransitionTerminal::Terminal as u8);
        assert_eq!(decoded.read_u8(101), 0);
        assert_eq!(decoded.read_u64(104), 0);
        assert!(decoded.is_verified());
    }

    #[test]
    fn unknown_transition_is_not_verified() {
        let record = TransitionRecord::default();
        assert!(!record.is_verified());
        assert_eq!(record.read_u8(48), ActionSource::Unknown as u8);
        assert_eq!(record.read_i32(52), i32::MIN);
    }

    #[test]
    fn transition_chunk_roundtrip() {
        let header = TransitionChunkHeader::new(3, 100, 102, false);
        let mut records = Vec::new();
        for i in 0..3 {
            let mut r = TransitionRecord::default();
            r.capture_tick = 100 + i as u64;
            r.player_id = 1;
            r.action_source = ActionSource::NativeBot as u8;
            r.executed_turn = if i % 2 == 0 { 1 } else { -1 };
            records.push(r);
        }

        let encoded = encode_chunk(&header, &records).unwrap();
        let (decoded_header, decoded_records) = decode_chunk(&encoded).unwrap();
        assert_eq!(decoded_header.read_u32(12), 3);
        assert_eq!(decoded_header.read_u64(16), 100);
        assert_eq!(decoded_header.read_u64(24), 102);
        assert_eq!(decoded_records.len(), 3);
        assert_eq!(decoded_records[0].read_i32(52), 1);
        assert_eq!(decoded_records[1].read_i32(52), -1);
        assert_eq!(decoded_records[2].read_i32(52), 1);
    }

    #[test]
    fn chunk_magic_mismatch_is_rejected() {
        let header = TransitionChunkHeader::new(1, 0, 0, false);
        let record = TransitionRecord::default();
        let encoded = encode_chunk(&header, std::slice::from_ref(&record)).unwrap();
        let mut bad = encoded.clone();
        bad[0] = b'X';
        let result = decode_chunk(&bad);
        assert!(result.is_err());
    }

    #[test]
    fn action_source_from_u8() {
        assert_eq!(ActionSource::from_u8(0), ActionSource::Unavailable);
        assert_eq!(ActionSource::from_u8(1), ActionSource::Human);
        assert_eq!(ActionSource::from_u8(2), ActionSource::NativeBot);
        assert_eq!(ActionSource::from_u8(3), ActionSource::Policy);
        assert_eq!(ActionSource::from_u8(255), ActionSource::Unknown);
        assert_eq!(ActionSource::from_u8(99), ActionSource::Unknown);
    }

    #[test]
    fn obs_digest_is_deterministic() {
        let a = obs_digest(b"hello");
        let b = obs_digest(b"hello");
        assert_eq!(a, b);
        assert_ne!(obs_digest(b"hello"), obs_digest(b"world"));
    }

    #[test]
    fn truncated_record_is_not_verified() {
        let mut record = TransitionRecord::default();
        record.action_source = ActionSource::Human as u8;
        record.executed_turn = 1;
        record.pre_obs_digest = 0x1234;
        record.post_obs_digest = 0x5678;
        record.terminal = TransitionTerminal::Terminal as u8;
        record.truncated = 1;
        assert!(!record.is_verified());
    }

    #[test]
    fn verified_requires_all_evidence() {
        // Missing post_obs_digest -> not verified
        let mut r = TransitionRecord::default();
        r.action_source = ActionSource::Human as u8;
        r.executed_turn = 1;
        r.pre_obs_digest = 0x1234;
        r.post_obs_digest = 0;
        r.terminal = TransitionTerminal::Terminal as u8;
        assert!(!r.is_verified());

        // Missing terminal -> not verified
        let mut r = TransitionRecord::default();
        r.action_source = ActionSource::Human as u8;
        r.executed_turn = 1;
        r.pre_obs_digest = 0x1234;
        r.post_obs_digest = 0x5678;
        r.terminal = TransitionTerminal::Unknown as u8;
        assert!(!r.is_verified());

        // Unknown action source -> not verified
        let mut r = TransitionRecord::default();
        r.action_source = ActionSource::Unknown as u8;
        r.executed_turn = 1;
        r.pre_obs_digest = 0x1234;
        r.post_obs_digest = 0x5678;
        r.terminal = TransitionTerminal::Terminal as u8;
        assert!(!r.is_verified());
    }

    #[test]
    fn checked_readers_bound_offsets_and_preserve_little_endian_bytes() {
        let mut record = TransitionRecord::default();
        record.capture_tick = 0x0102_0304_0506_0708;
        let bytes = record.encode();
        assert_eq!(&bytes[36..44], &0x0102_0304_0506_0708u64.to_le_bytes());
        assert_eq!(record.try_read_u64(36).unwrap(), 0x0102_0304_0506_0708);
        assert_eq!(record.try_read_u32(RECORD_SIZE - 4).unwrap(), 0);
        assert_eq!(record.try_read_u64(RECORD_SIZE - 8).unwrap(), 0);
        assert_eq!(record.try_read_i32(RECORD_SIZE - 4).unwrap(), 0);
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
        assert!(TransitionRecord::decode(&bytes[..RECORD_SIZE - 1]).is_err());
        assert!(TransitionRecord::decode(&[bytes.as_slice(), &[0]].concat()).is_err());
        let mut header = TransitionChunkHeader::new(0, 0, 0, false);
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
