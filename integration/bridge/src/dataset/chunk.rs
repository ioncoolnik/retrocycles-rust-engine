//! Chunked storage for TRANSL01 datasets.
//!
//! Chunk format:
//!   chunk_header: 40 bytes (magic, version, record_count, first_tick, last_tick, gap_before, reserved)
//!   records: concatenated framed records
//!       Each record: frame_header (16 bytes) + payload (payload_len bytes)

use crate::dataset::serialize::FrameHeader;
pub use crate::transition_link_record::MAGIC as TRANSLINK_MAGIC;
use crate::transition_link_record::RECORD_SIZE;
use crate::transition_link_record::TransitionLinkRecord;
use std::io;

/// Chunk header for TRANSL01 chunk files.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkHeader {
    pub magic: [u8; 8], // b"DSV2CHNK"
    pub version: u32,   // Schema version = 2
    pub record_count: u32,
    pub first_tick: u64,
    pub last_tick: u64,
    pub gap_before: u8,
    pub reserved: [u8; 7],
}

impl ChunkHeader {
    pub const CHUNK_HEADER_SIZE: usize = 40;

    pub fn new(record_count: u32, first_tick: u64, last_tick: u64, gap_before: bool) -> Self {
        Self {
            magic: *TRANSLINK_MAGIC,
            version: 2,
            record_count,
            first_tick,
            last_tick,
            gap_before: if gap_before { 1 } else { 0 },
            reserved: [0; 7],
        }
    }

    pub fn encode(&self) -> [u8; Self::CHUNK_HEADER_SIZE] {
        let mut out = [0u8; Self::CHUNK_HEADER_SIZE];
        let mut offset = 0;
        out[offset..offset + 8].copy_from_slice(&self.magic);
        offset += 8;
        out[offset..offset + 4].copy_from_slice(&self.version.to_le_bytes());
        offset += 4;
        out[offset..offset + 4].copy_from_slice(&self.record_count.to_le_bytes());
        offset += 4;
        out[offset..offset + 8].copy_from_slice(&self.first_tick.to_le_bytes());
        offset += 8;
        out[offset..offset + 8].copy_from_slice(&self.last_tick.to_le_bytes());
        offset += 8;
        out[offset] = self.gap_before;
        offset += 1;
        out[offset..offset + 7].copy_from_slice(&self.reserved);
        out
    }

    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() < Self::CHUNK_HEADER_SIZE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "transition-link chunk header too short",
            ));
        }
        let mut magic = [0u8; 8];
        magic.copy_from_slice(&bytes[0..8]);
        let version = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        let record_count = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
        let first_tick = u64::from_le_bytes(bytes[16..24].try_into().unwrap());
        let last_tick = u64::from_le_bytes(bytes[24..32].try_into().unwrap());
        let gap_before = bytes[32];
        let mut reserved = [0u8; 7];
        reserved.copy_from_slice(&bytes[33..40]);

        if magic != *TRANSLINK_MAGIC {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "transition-link chunk magic mismatch",
            ));
        }
        if version != 2 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unsupported chunk version",
            ));
        }

        Ok(ChunkHeader {
            magic,
            version,
            record_count,
            first_tick,
            last_tick,
            gap_before,
            reserved,
        })
    }
}

/// Encode a list of transition-link records into a single chunk.
pub fn encode_chunk(
    header: &ChunkHeader,
    records: &[crate::transition_link_record::TransitionLinkRecord],
) -> io::Result<Vec<u8>> {
    if records.len() > 256 as usize {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "transition-link chunk record count exceeds MAX_RECORDS",
        ));
    }

    let mut out = Vec::with_capacity(ChunkHeader::CHUNK_HEADER_SIZE);
    out.extend_from_slice(&header.encode());

    for record in records {
        let record_bytes = record.encode();
        out.extend_from_slice(&record_bytes);
    }

    Ok(out)
}

/// Decode a chunk buffer into header and records.
pub fn decode_chunk(
    bytes: &[u8],
) -> io::Result<(
    ChunkHeader,
    Vec<crate::transition_link_record::TransitionLinkRecord>,
)> {
    if bytes.len() < ChunkHeader::CHUNK_HEADER_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "transition-link chunk too short for header",
        ));
    }
    let header = ChunkHeader::decode(&bytes[..ChunkHeader::CHUNK_HEADER_SIZE])?;
    if header.magic != *TRANSLINK_MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "transition-link chunk magic mismatch",
        ));
    }
    if header.version != 2 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unsupported chunk version",
        ));
    }
    let record_count = header.record_count as usize;
    let expected = ChunkHeader::CHUNK_HEADER_SIZE + record_count * RECORD_SIZE;
    if bytes.len() < expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "transition-link chunk truncated",
        ));
    }
    let mut records = Vec::with_capacity(record_count);
    let mut offset = ChunkHeader::CHUNK_HEADER_SIZE;
    for _ in 0..record_count {
        let record =
            TransitionLinkRecord::decode(&bytes[offset..offset + RECORD_SIZE], header.version)?;
        records.push(record);
        offset += RECORD_SIZE;
    }
    Ok((header, records))
}

/// Decode a single frame from bytes.
pub fn decode_frame(bytes: &[u8]) -> io::Result<(FrameHeader, Vec<u8>)> {
    if bytes.len() < crate::dataset::serialize::FRAME_HEADER_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame header too short",
        ));
    }
    let header = crate::dataset::serialize::FrameHeader::decode(
        &bytes[..crate::dataset::serialize::FRAME_HEADER_SIZE],
    )?;
    if bytes.len() < crate::dataset::serialize::FRAME_HEADER_SIZE + header.payload_len as usize {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame payload truncated",
        ));
    }
    let payload = bytes[crate::dataset::serialize::FRAME_HEADER_SIZE
        ..crate::dataset::serialize::FRAME_HEADER_SIZE + header.payload_len as usize]
        .to_vec();
    Ok((header, payload))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_header_encode_decode_roundtrip() {
        let header = ChunkHeader {
            magic: *TRANSLINK_MAGIC,
            version: 2,
            record_count: 5,
            first_tick: 100,
            last_tick: 200,
            gap_before: 0,
            reserved: [0; 7],
        };
        let encoded = header.encode();
        let decoded = ChunkHeader::decode(&encoded).unwrap();
        assert_eq!(decoded.magic, *TRANSLINK_MAGIC);
        assert_eq!(decoded.version, 2);
        assert_eq!(decoded.record_count, 5);
        assert_eq!(decoded.first_tick, 100);
        assert_eq!(decoded.last_tick, 200);
        assert_eq!(decoded.gap_before, 0);
        assert_eq!(decoded.reserved, [0; 7]);
    }

    #[test]
    fn chunk_header_rejects_bad_magic() {
        let mut bytes = [0u8; ChunkHeader::CHUNK_HEADER_SIZE];
        bytes[0..8].copy_from_slice(&*TRANSLINK_MAGIC);
        bytes[0] = 0xFF; // corrupt magic
        let result = ChunkHeader::decode(&bytes);
        assert!(result.is_err());
    }

    #[test]
    fn chunk_header_rejects_bad_version() {
        let mut bytes = [0u8; ChunkHeader::CHUNK_HEADER_SIZE];
        bytes[0..8].copy_from_slice(&*TRANSLINK_MAGIC);
        bytes[8..12].copy_from_slice(&999u32.to_le_bytes()); // wrong version
        let result = ChunkHeader::decode(&bytes);
        assert!(result.is_err());
    }

    #[test]
    fn chunk_encode_decode_roundtrip() {
        let header = ChunkHeader {
            magic: *TRANSLINK_MAGIC,
            version: 2,
            record_count: 3,
            first_tick: 100,
            last_tick: 200,
            gap_before: 0,
            reserved: [0; 7],
        };
        let mut records = Vec::new();
        for i in 0..3 {
            let mut record = crate::transition_link_record::TransitionLinkRecord::default();
            record.capture_tick = 100 + i as u64;
            record.player_id = 1;
            record.executed_turn = 1;
            records.push(record);
        }
        let encoded = encode_chunk(&header, &records).unwrap();
        let (decoded_header, decoded_records) = decode_chunk(&encoded).unwrap();
        assert_eq!(decoded_header.record_count, 3);
        assert_eq!(decoded_header.first_tick, 100);
        assert_eq!(decoded_header.last_tick, 200);
        assert_eq!(decoded_records.len(), 3);
        assert_eq!(decoded_records[0].read_u64(36), 100);
        assert_eq!(decoded_records[1].read_u64(36), 101);
        assert_eq!(decoded_records[2].read_u64(36), 102);
    }

    #[test]
    fn decode_frame_rejects_truncated_payload() {
        // Header says payload_len = 1000 but only 10 bytes follow header
        let mut header_bytes = [0u8; crate::dataset::serialize::FRAME_HEADER_SIZE];
        header_bytes[0..4].copy_from_slice(&0x44535432u32.to_le_bytes()); // DS4V
        header_bytes[4..6].copy_from_slice(&2u16.to_le_bytes()); // version 2
        header_bytes[6..8].copy_from_slice(&0u16.to_le_bytes()); // flags 0
        header_bytes[8..12].copy_from_slice(&1000u32.to_le_bytes()); // payload_len = 1000

        // Only header + 10 bytes available (not enough for 1000-byte payload)
        let mut buf = Vec::new();
        buf.extend_from_slice(&header_bytes);
        buf.extend_from_slice(&[0u8; 10]);

        let result = decode_frame(&buf);
        assert!(result.is_err());
    }

    #[test]
    fn decode_frame_validates_length_before_allocation() {
        // Header claims u32::MAX payload but buffer is tiny; must reject before allocation
        let mut header_bytes = [0u8; crate::dataset::serialize::FRAME_HEADER_SIZE];
        header_bytes[0..4].copy_from_slice(&0x44535432u32.to_le_bytes());
        header_bytes[4..6].copy_from_slice(&2u16.to_le_bytes());
        header_bytes[6..8].copy_from_slice(&0u16.to_le_bytes());
        header_bytes[8..12].copy_from_slice(&u32::MAX.to_le_bytes());

        let result = decode_frame(&header_bytes);
        assert!(result.is_err());
    }
}
