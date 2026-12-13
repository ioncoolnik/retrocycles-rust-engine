//! Frame-level serialization for TRANSL01 chunks.
//!
//! Frame format:
//!   magic: u32 = 0x44535432 ("DS4V")
//!   version: u16 = 2
//!   flags: u16
//!   payload_len: u32 (<= MAX_PAYLOAD_LEN)
//!   payload: payload_len bytes

use crate::outcome_record::canonical_serialize_outcome_event;
use std::io;

/// Frame magic: "DS4V"
pub const FRAME_MAGIC: u32 = 0x44535432;

/// Frame schema version.
pub const FRAME_VERSION: u16 = 2;

/// Maximum payload length per frame (1 MiB).
pub const MAX_PAYLOAD_LEN: u32 = 1_048_576;

/// Size of the frame header in bytes.
pub const FRAME_HEADER_SIZE: usize = 16;

/// Frame header for TRANSL01 chunks.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameHeader {
    pub magic: u32,
    pub version: u16,
    pub flags: u16,
    pub payload_len: u32,
}

impl FrameHeader {
    pub fn new(flags: u16, payload_len: u32) -> Self {
        Self {
            magic: FRAME_MAGIC,
            version: FRAME_VERSION,
            flags,
            payload_len,
        }
    }

    pub fn encode(&self) -> [u8; FRAME_HEADER_SIZE] {
        let mut out = [0u8; FRAME_HEADER_SIZE];
        let mut offset = 0;
        out[offset..offset + 4].copy_from_slice(&self.magic.to_le_bytes());
        offset += 4;
        out[offset..offset + 2].copy_from_slice(&self.version.to_le_bytes());
        offset += 2;
        out[offset..offset + 2].copy_from_slice(&self.flags.to_le_bytes());
        offset += 2;
        out[offset..offset + 4].copy_from_slice(&self.payload_len.to_le_bytes());
        out
    }

    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() < FRAME_HEADER_SIZE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "frame header too short",
            ));
        }
        let magic = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
        let version = u16::from_le_bytes(bytes[4..6].try_into().unwrap());
        let flags = u16::from_le_bytes(bytes[6..8].try_into().unwrap());
        let payload_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap());

        if bytes[12..16] != [0; 4] {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "nonzero reserved frame header bytes",
            ));
        }

        if magic != FRAME_MAGIC {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid frame magic",
            ));
        }
        if version != FRAME_VERSION {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unsupported frame version",
            ));
        }
        if payload_len > MAX_PAYLOAD_LEN {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "payload length exceeds MAX_PAYLOAD_LEN",
            ));
        }

        Ok(Self {
            magic,
            version,
            flags,
            payload_len,
        })
    }
}

/// Encode a single OutcomeEvent into canonical bytes (92 bytes).
pub fn encode_outcome_event(event: &crate::outcome_record::OutcomeEvent) -> Vec<u8> {
    canonical_serialize_outcome_event(event).to_vec()
}

/// Decode a single OutcomeEvent from canonical bytes.
pub fn decode_outcome_event(bytes: &[u8]) -> io::Result<crate::outcome_record::OutcomeEvent> {
    if bytes.len() < crate::outcome_record::RECORD_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "outcome event too short",
        ));
    }
    let mut event = crate::outcome_record::OutcomeEvent::default();
    unsafe {
        std::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            &mut event as *mut crate::outcome_record::OutcomeEvent as *mut u8,
            crate::outcome_record::RECORD_SIZE,
        );
    }
    Ok(event)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_header_encode_decode_roundtrip() {
        let header = FrameHeader {
            magic: FRAME_MAGIC,
            version: FRAME_VERSION,
            flags: 0,
            payload_len: 100,
        };
        let encoded = header.encode();
        let decoded = FrameHeader::decode(&encoded).unwrap();
        assert_eq!(decoded.magic, FRAME_MAGIC);
        assert_eq!(decoded.version, FRAME_VERSION);
        assert_eq!(decoded.flags, 0);
        assert_eq!(decoded.payload_len, 100);
    }

    #[test]
    fn frame_header_rejects_bad_magic() {
        let mut bytes = [0u8; FRAME_HEADER_SIZE];
        bytes[0..4].copy_from_slice(&FRAME_MAGIC.to_le_bytes());
        bytes[0] = 0xFF; // corrupt magic
        let result = FrameHeader::decode(&bytes);
        assert!(result.is_err());
    }

    #[test]
    fn frame_header_rejects_bad_version() {
        let mut bytes = [0u8; FRAME_HEADER_SIZE];
        bytes[0..4].copy_from_slice(&FRAME_MAGIC.to_le_bytes());
        bytes[4..6].copy_from_slice(&999u16.to_le_bytes()); // wrong version
        let result = FrameHeader::decode(&bytes);
        assert!(result.is_err());
    }

    #[test]
    fn frame_header_rejects_payload_too_large() {
        let mut bytes = [0u8; FRAME_HEADER_SIZE];
        bytes[0..4].copy_from_slice(&FRAME_MAGIC.to_le_bytes());
        bytes[4..6].copy_from_slice(&FRAME_VERSION.to_le_bytes());
        bytes[8..12].copy_from_slice(&(MAX_PAYLOAD_LEN + 1).to_le_bytes());
        let result = FrameHeader::decode(&bytes);
        assert!(result.is_err());
    }

    #[test]
    fn frame_header_accepts_exact_max_payload() {
        let mut bytes = [0u8; FRAME_HEADER_SIZE];
        bytes[0..4].copy_from_slice(&FRAME_MAGIC.to_le_bytes());
        bytes[4..6].copy_from_slice(&FRAME_VERSION.to_le_bytes());
        bytes[8..12].copy_from_slice(&MAX_PAYLOAD_LEN.to_le_bytes());
        let header = FrameHeader::decode(&bytes).unwrap();
        assert_eq!(header.payload_len, MAX_PAYLOAD_LEN);

        // Simulate a frame with payload data at max length: header + payload bytes.
        // Do not allocate the full payload; just verify validation order.
        let frame_len = FRAME_HEADER_SIZE + MAX_PAYLOAD_LEN as usize;
        assert!(bytes.len() < frame_len); // header alone is smaller than full frame
        assert_eq!(header.payload_len, MAX_PAYLOAD_LEN);
    }

    #[test]
    fn frame_header_accepts_zero_reserved_bytes() {
        let bytes = FrameHeader::new(0, 0).encode();
        assert_eq!(&bytes[12..16], &[0; 4]);
        assert!(FrameHeader::decode(&bytes).is_ok());
    }

    fn assert_reserved_byte_is_rejected(offset: usize) {
        let valid = FrameHeader::new(0, 0).encode();
        let mut bytes = valid;
        bytes[offset] = 1;
        let error = FrameHeader::decode(&bytes).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("reserved"));
    }

    #[test]
    fn frame_header_rejects_reserved_byte_12() {
        assert_reserved_byte_is_rejected(12);
    }

    #[test]
    fn frame_header_rejects_reserved_byte_13() {
        assert_reserved_byte_is_rejected(13);
    }

    #[test]
    fn frame_header_rejects_reserved_byte_14() {
        assert_reserved_byte_is_rejected(14);
    }

    #[test]
    fn frame_header_rejects_reserved_byte_15() {
        assert_reserved_byte_is_rejected(15);
    }

    #[test]
    fn encode_decode_outcome_event_roundtrip() {
        use crate::outcome_record::{OutcomeEvent, OutcomeEventSource, OutcomeEventType};
        let event = OutcomeEvent {
            session_id: [1u8; 16],
            episode_id: 42,
            round_number: 7,
            capture_tick: 1000,
            player_id: 3,
            event_type: OutcomeEventType::Elimination as u8,
            event_source: OutcomeEventSource::ObservedDeathCall as u8,
            opponent_id: 5,
            opponent_team_id: 2,
            killer_team_id: 2,
            death_position_x: 10.0,
            death_position_y: 20.0,
            wall_type: crate::outcome_record::WallType::Enemy as u8,
            validity_flags: 0x07,
            ..OutcomeEvent::default()
        };

        let encoded = encode_outcome_event(&event);
        assert_eq!(encoded.len(), crate::outcome_record::RECORD_SIZE);

        let decoded = decode_outcome_event(&encoded).unwrap();
        assert_eq!(decoded.encode(), event.encode());
    }
}
