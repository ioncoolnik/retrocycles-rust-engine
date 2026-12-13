//! Outcome event record (`outcome-v1`): a fixed-size, versioned record of an
//! authoritative game outcome (collision, elimination, round result, etc.).
//!
//! This is an additive, independently versioned format that does not alter
//! TRANSV01, ARNROU01, or ARNREP02. Outcome events are linked to executed-action
//! transition records via the `(session_id, episode_id, round_number,
//! capture_tick, player_id)` key.

use crate::route_provenance::CaptureStart;
use std::io::{self, Write};

/// Magic prefix for outcome chunk files: `OUTCOMV01`.
pub const MAGIC: &[u8; 9] = b"OUTCOMV01";
/// Schema version constant for outcome-v1 records.
pub const SCHEMA_VERSION: u32 = 1;
/// Exact byte size of [`OutcomeEvent`].
pub const RECORD_SIZE: usize = 92;
/// Maximum records per outcome chunk.
pub const MAX_RECORDS: usize = 256;

/// Outcome chunk file extension.
pub const CHUNK_EXTENSION: &str = ".outcomv01";
/// Outcome manifest file name.
pub const OUTCOME_MANIFEST_NAME: &str = "outcome-manifest-v1.csv";
/// Outcome provenance sidecar file name.
pub const OUTCOME_PROVENANCE_NAME: &str = "outcome-provenance-v1.txt";
/// Outcome write-errors sidecar file name.
pub const OUTCOME_WRITE_ERRORS_NAME: &str = "outcome-write-errors-v1.csv";

/// Type of outcome event.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum OutcomeEventType {
    /// Cycle collided with a wall/trail/rim.
    #[default]
    Collision = 0,
    /// Player was killed (alive flag cleared via Die/KillAt/Kill).
    Elimination = 1,
    /// Player's team won the round.
    RoundWon = 2,
    /// Player's team lost the round.
    RoundLost = 3,
    /// All players dead, no winner.
    RoundDraw = 4,
    /// Round ended but result unknown.
    RoundEndedUnknown = 5,
    /// Capture session ended abruptly.
    SessionInterrupted = 6,
    /// Event type unknown / unrecognized.
    Unknown = 255,
}

impl OutcomeEventType {
    pub const fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Collision,
            1 => Self::Elimination,
            2 => Self::RoundWon,
            3 => Self::RoundLost,
            4 => Self::RoundDraw,
            5 => Self::RoundEndedUnknown,
            6 => Self::SessionInterrupted,
            255 => Self::Unknown,
            _ => Self::Unknown,
        }
    }
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::Collision => 0,
            Self::Elimination => 1,
            Self::RoundWon => 2,
            Self::RoundLost => 3,
            Self::RoundDraw => 4,
            Self::RoundEndedUnknown => 5,
            Self::SessionInterrupted => 6,
            Self::Unknown => 255,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum OutcomeEventSource {
    /// Detected by alive flag clearing between s_t and s_{t+1} observations.
    #[default]
    ObservedAliveDelta = 0,
    /// Detected via native Die/KillAt/Kill call.
    ObservedDeathCall = 1,
    /// Derived from round_number increment / arena_capture_round.
    DerivedRoundEnd = 2,
    /// Source cannot be determined.
    Unknown = 3,
}

impl OutcomeEventSource {
    pub const fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::ObservedAliveDelta,
            1 => Self::ObservedDeathCall,
            2 => Self::DerivedRoundEnd,
            3 => Self::Unknown,
            _ => Self::Unknown,
        }
    }
    pub const fn as_u8(self) -> u8 {
        self as u8
    }
}

/// Wall type encountered in a collision.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum WallType {
    /// No wall involved.
    #[default]
    None = 0,
    /// Own wall.
    SelfWall = 1,
    /// Teammate wall.
    Teammate = 2,
    /// Enemy wall.
    Enemy = 3,
    /// Rim wall.
    Rim = 4,
    /// Wall type unknown.
    Unknown = 5,
}

impl WallType {
    pub const fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::None,
            1 => Self::SelfWall,
            2 => Self::Teammate,
            3 => Self::Enemy,
            4 => Self::Rim,
            5 => Self::Unknown,
            _ => Self::Unknown,
        }
    }
    pub const fn as_u8(self) -> u8 {
        self as u8
    }
}

/// Validity flag bits.
pub const VALID_POSITION: u8 = 0x01;
pub const VALID_OPPONENT: u8 = 0x02;
pub const VALID_TEAM: u8 = 0x04;

/// A single outcome event record.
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
/// | `event_type` | 48 | 1 |
/// | `event_source` | 49 | 1 |
/// | `opponent_id` | 50 | 4 |
/// | `opponent_team_id` | 54 | 4 |
/// | `killer_team_id` | 58 | 4 |
/// | `death_position_x` | 62 | 4 |
/// | `death_position_y` | 66 | 4 |
/// | `wall_type` | 70 | 1 |
/// | `validity_flags` | 71 | 1 |
/// | `reserved1` | 72 | 1 |
/// | `reserved2` | 73 | 3 |
/// | `reserved3` | 76 | 8 |
/// | `reserved4` | 84 | 8 |
#[repr(C, packed)]
#[derive(Clone, Copy, Debug)]
pub struct OutcomeEvent {
    pub schema_version: u32,
    pub record_size: u32,
    pub session_id: [u8; 16],
    pub episode_id: u64,
    pub round_number: u32,
    pub capture_tick: u64,
    pub player_id: u32,
    pub event_type: u8,
    pub event_source: u8,
    pub opponent_id: u32,
    pub opponent_team_id: u32,
    pub killer_team_id: u32,
    pub death_position_x: f32,
    pub death_position_y: f32,
    pub wall_type: u8,
    pub validity_flags: u8,
    pub reserved1: u8,
    pub reserved2: [u8; 3],
    pub reserved3: u64,
    pub reserved4: u64,
}

impl Default for OutcomeEvent {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            record_size: RECORD_SIZE as u32,
            session_id: [0; 16],
            episode_id: 0,
            round_number: 0,
            capture_tick: 0,
            player_id: 0,
            event_type: OutcomeEventType::Collision as u8,
            event_source: OutcomeEventSource::Unknown as u8,
            opponent_id: 0,
            opponent_team_id: 0,
            killer_team_id: 0,
            death_position_x: 0.0,
            death_position_y: 0.0,
            wall_type: WallType::Unknown as u8,
            validity_flags: 0,
            reserved1: 0,
            reserved2: [0; 3],
            reserved3: 0,
            reserved4: 0,
        }
    }
}

impl OutcomeEvent {
    /// Returns `true` if this outcome event is verified.
    ///
    /// An outcome event is verified only when: `event_source != unknown`,
    /// `event_type` is a recognized value, `capture_tick` is present and
    /// non-zero, and `player_id` is present and non-zero.
    pub fn is_verified(&self) -> bool {
        self.event_source != OutcomeEventSource::Unknown as u8
            && self.event_type != 255
            && self.capture_tick != 0
            && self.player_id != 0
    }

    /// Returns `true` if this outcome event is truncated (session interrupted).
    pub fn is_truncated(&self) -> bool {
        self.event_type == OutcomeEventType::SessionInterrupted as u8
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
    pub fn try_read_f32(&self, offset: usize) -> io::Result<f32> {
        let end = offset
            .checked_add(4)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "field offset overflow"))?;
        let bytes = self.encode();
        let field = bytes
            .get(offset..end)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "field outside record"))?;
        Ok(f32::from_bits(u32::from_le_bytes(
            field.try_into().expect("checked width"),
        )))
    }

    /// Compatibility reader; invalid offsets return the type's zero value.
    pub fn read_f32(&self, offset: usize) -> f32 {
        self.try_read_f32(offset).unwrap_or_default()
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
    /// Encodes this record into its fixed 92-byte binary representation.
    pub fn encode(&self) -> [u8; RECORD_SIZE] {
        let mut out = [0u8; RECORD_SIZE];
        let bytes = unsafe {
            std::slice::from_raw_parts(self as *const OutcomeEvent as *const u8, RECORD_SIZE)
        };
        out.copy_from_slice(bytes);
        out
    }

    /// Decodes a record from exactly `RECORD_SIZE` bytes.
    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() != RECORD_SIZE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "outcome record length is not exactly RECORD_SIZE",
            ));
        }
        let mut out = Self::default();
        unsafe {
            std::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                &mut out as *mut OutcomeEvent as *mut u8,
                RECORD_SIZE,
            );
        }
        Ok(out)
    }
}

/// Layout assertion: OutcomeEvent must be exactly 92 bytes.
const _: () = assert!(std::mem::size_of::<OutcomeEvent>() == RECORD_SIZE);
const _: () = assert!(std::mem::align_of::<OutcomeEvent>() == 1);
const _: () = assert!(std::mem::offset_of!(OutcomeEvent, capture_tick) == 36);
const _: () = assert!(std::mem::offset_of!(OutcomeEvent, player_id) == 44);
const _: () = assert!(std::mem::offset_of!(OutcomeEvent, opponent_id) == 50);
const _: () = assert!(std::mem::offset_of!(OutcomeEvent, death_position_x) == 62);
const _: () = assert!(std::mem::offset_of!(OutcomeEvent, reserved3) == 76);

/// Canonical serialization of an OutcomeEvent for digest computation.
/// This provides an architecture-independent serialization that is byte-identical
/// across Rust and C++ implementations.
/// - All integers are serialized as little-endian
/// - f32 fields are serialized as their IEEE-754 binary32 bit pattern (little-endian)
/// - No padding bytes are included
/// - Reserved fields are serialized as explicit zeros
/// Returns exactly 92 bytes (the logical size of OutcomeEvent without padding).
pub fn canonical_serialize_outcome_event(event: &OutcomeEvent) -> [u8; 92] {
    let mut out = [0u8; 92];
    let mut offset = 0;
    macro_rules! write_le {
        ($val:expr, $bytes:expr) => {{
            let bytes = $val.to_le_bytes();
            out[offset..offset + $bytes].copy_from_slice(&bytes);
            offset += $bytes;
        }};
    }
    write_le!(event.schema_version, 4);
    write_le!(event.record_size, 4);
    out[offset..offset + 16].copy_from_slice(&event.session_id);
    offset += 16;
    write_le!(event.episode_id, 8);
    write_le!(event.round_number, 4);
    write_le!(event.capture_tick, 8);
    write_le!(event.player_id, 4);
    out[offset] = event.event_type;
    offset += 1;
    out[offset] = event.event_source;
    offset += 1;
    write_le!(event.opponent_id, 4);
    write_le!(event.opponent_team_id, 4);
    write_le!(event.killer_team_id, 4);
    write_le!(event.death_position_x.to_bits(), 4);
    write_le!(event.death_position_y.to_bits(), 4);
    out[offset] = event.wall_type;
    offset += 1;
    out[offset] = event.validity_flags;
    offset += 1;
    // reserved1 (1), reserved2 (3), reserved3 (8), reserved4 (8) = 20 bytes of zeros
    offset += 20; // reserved fields are always zero
    debug_assert_eq!(offset, 92);
    out
}

/// Chunk header for OUTCOMV01 outcome files.
#[repr(C, packed)]
#[derive(Clone, Copy, Debug)]
pub struct OutcomeChunkHeader {
    pub magic: [u8; 9], // b"OUTCOMV01"
    pub version: u32,   // SCHEMA_VERSION
    pub record_count: u32,
    pub first_tick: u64,
    pub last_tick: u64,
    pub gap_before: u8,
    pub reserved: [u8; 7],
}

impl OutcomeChunkHeader {
    pub const CHUNK_HEADER_SIZE: usize = 41;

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
                self as *const OutcomeChunkHeader as *const u8,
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
                "outcome chunk header length is not exact",
            ));
        }
        let mut out = Self {
            magic: [0; 9],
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
                &mut out as *mut OutcomeChunkHeader as *mut u8,
                Self::CHUNK_HEADER_SIZE,
            );
        }
        Ok(out)
    }
}

const _: () =
    assert!(std::mem::size_of::<OutcomeChunkHeader>() == OutcomeChunkHeader::CHUNK_HEADER_SIZE);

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
pub fn encode_chunk(header: &OutcomeChunkHeader, records: &[OutcomeEvent]) -> io::Result<Vec<u8>> {
    if records.len() > MAX_RECORDS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "outcome chunk record count exceeds MAX_RECORDS",
        ));
    }
    let mut out =
        Vec::with_capacity(OutcomeChunkHeader::CHUNK_HEADER_SIZE + records.len() * RECORD_SIZE);
    out.extend_from_slice(&header.encode());
    for record in records {
        out.extend_from_slice(&record.encode());
    }
    Ok(out)
}

/// Decodes a chunk buffer into header and records.
pub fn decode_chunk(bytes: &[u8]) -> io::Result<(OutcomeChunkHeader, Vec<OutcomeEvent>)> {
    if bytes.len() < OutcomeChunkHeader::CHUNK_HEADER_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "outcome chunk too short for header",
        ));
    }
    let header = OutcomeChunkHeader::decode(&bytes[..OutcomeChunkHeader::CHUNK_HEADER_SIZE])?;
    if header.magic != *MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "outcome chunk magic mismatch",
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
    let expected = OutcomeChunkHeader::CHUNK_HEADER_SIZE
        .checked_add(payload_len)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "chunk length overflow"))?;
    if bytes.len() != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "outcome chunk truncated",
        ));
    }
    let mut records = Vec::with_capacity(record_count);
    let mut offset = OutcomeChunkHeader::CHUNK_HEADER_SIZE;
    for _ in 0..record_count {
        let record = OutcomeEvent::decode(&bytes[offset..offset + RECORD_SIZE])?;
        records.push(record);
        offset += RECORD_SIZE;
    }
    Ok((header, records))
}

/// Provenance binding for an outcome capture directory.
#[derive(Clone, Debug)]
pub struct OutcomeBinding {
    pub session_id: String,
    pub sidecar_sha256: Option<String>,
    pub rows_sha256: String,
    pub record_count: u64,
    pub first_key: Option<crate::route_input::RouteEvidenceKey>,
    pub last_key: Option<crate::route_input::RouteEvidenceKey>,
}

impl OutcomeBinding {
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

/// Writes the outcome provenance sidecar following the Phase 6 pattern.
pub fn write_outcome_provenance(
    directory: &std::path::Path,
    binding: &OutcomeBinding,
    capture_start: &CaptureStart,
) -> io::Result<()> {
    use std::fmt::Write as _;

    let mut text = String::new();
    let _ = writeln!(text, "capture-provenance-v1");
    let _ = writeln!(text, "session_id={}", binding.session_id);
    let _ = writeln!(text, "record_count={}", binding.record_count);
    let _ = writeln!(
        text,
        "outcome_magic={}",
        std::str::from_utf8(MAGIC).unwrap_or("OUTCOMV01")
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

    let partial = directory.join(format!("{OUTCOME_PROVENANCE_NAME}.partial"));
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

    let final_path = directory.join(OUTCOME_PROVENANCE_NAME);
    if final_path.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "outcome provenance final name already exists",
        ));
    }
    std::fs::rename(&partial, &final_path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcome_event_is_92_bytes() {
        assert_eq!(std::mem::size_of::<OutcomeEvent>(), 92);
    }

    #[test]
    fn outcome_event_encode_decode_roundtrip() {
        let mut record = OutcomeEvent::default();
        record.schema_version = 1;
        record.record_size = 92;
        record.session_id = [1u8; 16];
        record.episode_id = 42;
        record.round_number = 7;
        record.capture_tick = 1000;
        record.player_id = 3;
        record.event_type = OutcomeEventType::Elimination as u8;
        record.event_source = OutcomeEventSource::ObservedDeathCall as u8;
        record.opponent_id = 5;
        record.opponent_team_id = 2;
        record.killer_team_id = 2;
        record.death_position_x = 12.5;
        record.death_position_y = -7.3;
        record.wall_type = WallType::Enemy as u8;
        record.validity_flags = VALID_POSITION | VALID_OPPONENT | VALID_TEAM;
        record.reserved1 = 0;
        record.reserved2 = [0; 3];
        record.reserved3 = 0;
        record.reserved4 = 0;

        let bytes = record.encode();
        assert_eq!(bytes.len(), 92);

        let decoded = OutcomeEvent::decode(&bytes).unwrap();
        assert_eq!(decoded.read_u32(0), 1);
        assert_eq!(decoded.read_u32(4), 92);
        assert_eq!(&decoded.session_id, &[1u8; 16]);
        assert_eq!(decoded.read_u64(24), 42);
        assert_eq!(decoded.read_u32(32), 7);
        assert_eq!(decoded.read_u64(36), 1000);
        assert_eq!(decoded.read_u32(44), 3);
        assert_eq!(decoded.read_u8(48), OutcomeEventType::Elimination as u8);
        assert_eq!(
            decoded.read_u8(49),
            OutcomeEventSource::ObservedDeathCall as u8
        );
        assert_eq!(decoded.read_u32(50), 5);
        assert_eq!(decoded.read_u32(54), 2);
        assert_eq!(decoded.read_u32(58), 2);
        assert_eq!(decoded.read_f32(62), 12.5);
        assert_eq!(decoded.read_f32(66), -7.3);
        assert_eq!(decoded.read_u8(70), WallType::Enemy as u8);
        assert_eq!(
            decoded.read_u8(71),
            VALID_POSITION | VALID_OPPONENT | VALID_TEAM
        );
        assert_eq!(decoded.read_u64(76), 0);
        assert_eq!(decoded.read_u64(84), 0);
        assert!(decoded.is_verified());
    }

    #[test]
    fn unknown_outcome_event_is_not_verified() {
        let record = OutcomeEvent::default();
        assert!(!record.is_verified());
        assert_eq!(
            decoded_event_source(&record),
            OutcomeEventSource::Unknown as u8
        );
    }

    fn decoded_event_source(record: &OutcomeEvent) -> u8 {
        record.read_u8(49)
    }

    #[test]
    fn outcome_chunk_roundtrip() {
        let header = OutcomeChunkHeader::new(3, 100, 102, false);
        let mut records = Vec::new();
        for i in 0..3 {
            let mut r = OutcomeEvent::default();
            r.capture_tick = 100 + i as u64;
            r.player_id = 1;
            r.event_type = OutcomeEventType::Collision as u8;
            r.event_source = OutcomeEventSource::ObservedAliveDelta as u8;
            records.push(r);
        }

        let encoded = encode_chunk(&header, &records).unwrap();
        let (decoded_header, decoded_records) = decode_chunk(&encoded).unwrap();
        assert_eq!(decoded_header.read_u32(13), 3);
        assert_eq!(decoded_header.read_u64(17), 100);
        assert_eq!(decoded_header.read_u64(25), 102);
        assert_eq!(decoded_records.len(), 3);
        assert_eq!(decoded_records[0].read_u64(36), 100);
        assert_eq!(decoded_records[1].read_u64(36), 101);
        assert_eq!(decoded_records[2].read_u64(36), 102);
    }

    #[test]
    fn chunk_magic_mismatch_is_rejected() {
        let header = OutcomeChunkHeader::new(1, 0, 0, false);
        let record = OutcomeEvent::default();
        let encoded = encode_chunk(&header, std::slice::from_ref(&record)).unwrap();
        let mut bad = encoded.clone();
        bad[0] = b'X';
        let result = decode_chunk(&bad);
        assert!(result.is_err());
    }

    #[test]
    fn outcome_event_type_from_u8() {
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
    fn outcome_event_source_from_u8() {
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
    fn wall_type_from_u8() {
        assert_eq!(WallType::from_u8(0), WallType::None);
        assert_eq!(WallType::from_u8(1), WallType::SelfWall);
        assert_eq!(WallType::from_u8(2), WallType::Teammate);
        assert_eq!(WallType::from_u8(3), WallType::Enemy);
        assert_eq!(WallType::from_u8(4), WallType::Rim);
        assert_eq!(WallType::from_u8(5), WallType::Unknown);
    }

    #[test]
    fn digest_is_deterministic() {
        let a = digest(b"hello");
        let b = digest(b"hello");
        assert_eq!(a, b);
        assert_ne!(digest(b"hello"), digest(b"world"));
    }

    #[test]
    fn session_interrupted_is_truncated() {
        let mut record = OutcomeEvent::default();
        record.event_type = OutcomeEventType::SessionInterrupted as u8;
        record.event_source = OutcomeEventSource::Unknown as u8;
        assert!(record.is_truncated());
        assert!(!record.is_verified());
    }

    #[test]
    fn elimination_with_killer_attribution() {
        let mut record = OutcomeEvent::default();
        record.event_type = OutcomeEventType::Elimination as u8;
        record.event_source = OutcomeEventSource::ObservedDeathCall as u8;
        record.capture_tick = 1000;
        record.player_id = 5;
        record.opponent_id = 7;
        record.opponent_team_id = 2;
        record.killer_team_id = 2;
        record.death_position_x = 10.0;
        record.death_position_y = 20.0;
        record.wall_type = WallType::Enemy as u8;
        record.validity_flags = VALID_POSITION | VALID_OPPONENT | VALID_TEAM;

        assert!(record.is_verified());
        assert_eq!(record.read_u32(50), 7);
        assert_eq!(record.read_u32(54), 2);
        assert_eq!(record.read_u32(58), 2);
    }

    #[test]
    fn elimination_without_killer() {
        let mut record = OutcomeEvent::default();
        record.event_type = OutcomeEventType::Elimination as u8;
        record.event_source = OutcomeEventSource::ObservedDeathCall as u8;
        record.capture_tick = 1000;
        record.player_id = 5;
        // No killer - suicide or environmental death
        record.opponent_id = 0;
        record.opponent_team_id = 0;
        record.killer_team_id = 0;

        assert!(record.is_verified());
        assert_eq!(record.read_u32(50), 0);
        assert_eq!(record.read_u32(54), 0);
        assert_eq!(record.read_u32(58), 0);
    }

    #[test]
    fn round_won_event() {
        let mut record = OutcomeEvent::default();
        record.event_type = OutcomeEventType::RoundWon as u8;
        record.event_source = OutcomeEventSource::DerivedRoundEnd as u8;
        record.capture_tick = 5000;
        record.player_id = 3;

        assert!(record.is_verified());
        assert_eq!(record.event_type, OutcomeEventType::RoundWon as u8);
    }

    #[test]
    fn round_lost_event() {
        let mut record = OutcomeEvent::default();
        record.event_type = OutcomeEventType::RoundLost as u8;
        record.event_source = OutcomeEventSource::DerivedRoundEnd as u8;
        record.capture_tick = 5000;
        record.player_id = 4;

        assert!(record.is_verified());
        assert_eq!(record.event_type, OutcomeEventType::RoundLost as u8);
    }

    #[test]
    fn round_draw_event() {
        let mut record = OutcomeEvent::default();
        record.event_type = OutcomeEventType::RoundDraw as u8;
        record.event_source = OutcomeEventSource::DerivedRoundEnd as u8;
        record.capture_tick = 5000;
        record.player_id = 1;

        assert!(record.is_verified());
        assert_eq!(record.event_type, OutcomeEventType::RoundDraw as u8);
    }

    #[test]
    fn round_ended_unknown_event() {
        let mut record = OutcomeEvent::default();
        record.event_type = OutcomeEventType::RoundEndedUnknown as u8;
        record.event_source = OutcomeEventSource::DerivedRoundEnd as u8;
        record.capture_tick = 5000;
        record.player_id = 1;

        assert!(record.is_verified());
        assert_eq!(record.event_type, OutcomeEventType::RoundEndedUnknown as u8);
    }

    #[test]
    fn checked_readers_bound_offsets_and_preserve_little_endian_bytes() {
        let mut record = OutcomeEvent::default();
        record.capture_tick = 0x0102_0304_0506_0708;
        record.death_position_x = f32::from_bits(0x3f80_1234);
        record.opponent_id = 0x1234_5678;
        let bytes = record.encode();
        assert_eq!(&bytes[36..44], &0x0102_0304_0506_0708u64.to_le_bytes());
        assert_eq!(record.try_read_u64(36).unwrap(), 0x0102_0304_0506_0708);
        assert_eq!(record.try_read_f32(62).unwrap().to_bits(), 0x3f80_1234);
        assert_eq!(record.try_read_u32(50).unwrap(), 0x1234_5678);
        assert_eq!(record.try_read_u32(RECORD_SIZE - 4).unwrap(), 0);
        assert_eq!(record.try_read_u64(RECORD_SIZE - 8).unwrap(), 0);
        assert_eq!(record.try_read_f32(RECORD_SIZE - 4).unwrap().to_bits(), 0);
        assert_eq!(record.try_read_u8(RECORD_SIZE - 1).unwrap(), 0);
        assert!(record.try_read_u32(RECORD_SIZE - 3).is_err());
        assert!(record.try_read_u64(RECORD_SIZE - 7).is_err());
        assert!(record.try_read_f32(RECORD_SIZE - 3).is_err());
        assert!(record.try_read_u8(RECORD_SIZE).is_err());
        assert!(record.try_read_u32(usize::MAX).is_err());
        assert!(record.try_read_u64(usize::MAX).is_err());
        assert!(record.try_read_f32(usize::MAX).is_err());
        assert!(record.try_read_u8(usize::MAX).is_err());
        assert_eq!(record.read_u64(usize::MAX), 0);
        assert!(OutcomeEvent::decode(&bytes[..RECORD_SIZE - 1]).is_err());
        assert!(OutcomeEvent::decode(&[bytes.as_slice(), &[0]].concat()).is_err());
        let mut header = OutcomeChunkHeader::new(0, 0, 0, false);
        assert_eq!(header.try_read_u64(33).unwrap(), 0);
        assert_eq!(header.try_read_u32(37).unwrap(), 0);
        assert!(header.try_read_u64(34).is_err());
        assert!(header.try_read_u32(38).is_err());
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
