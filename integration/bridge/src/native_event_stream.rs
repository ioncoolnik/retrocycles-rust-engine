//! Additive bounded native action/event sidecar (`ARNEVT01`).
//!
//! The stream records native callback order, not physical ordering or causal
//! ownership. Existing TRANSV01, OUTCOMV01 and TRANSL01 files are untouched.

use crate::event_identity::{AllocationError, ScopedId, SessionId, SessionSequence};
use sha2::{Digest, Sha256};
use std::{fs, io, path::PathBuf};

pub const MAGIC: &[u8; 8] = b"ARNEVT01";
pub const VERSION: u32 = 1;
pub const HEADER_SIZE: usize = 48;
pub const RECORD_SIZE: usize = 88;
pub const MAX_RECORDS: usize = 8192;
pub const FILE_NAME: &str = "native-events-v1.arnevt01";
const _: () = assert!(std::mem::size_of::<NativeEventInput>() == 88);

pub const KIND_ACTION: u32 = 1;
pub const KIND_COLLISION: u32 = 2;
pub const KIND_DEATH_CONFIRMED: u32 = 3;
pub const KIND_ROUND_AGGREGATE: u32 = 4;
pub const KIND_DEATH_FROM_COLLISION: u32 = 5;
pub const KIND_SESSION_INTERRUPTED: u32 = 6;
pub const KIND_UNCLASSIFIED_OUTCOME: u32 = 7;
pub const RELATION_NONE: u32 = 0;
pub const RELATION_RESULT_OF_EVENT: u32 = 1;
pub const RELATION_AGGREGATE: u32 = 2;
pub const ATTRIBUTION_UNAVAILABLE: u32 = 0;
pub const ATTRIBUTION_DIRECT: u32 = 1;
pub const ATTRIBUTION_MULTIPLE: u32 = 2;
pub const ATTRIBUTION_AGGREGATE: u32 = 3;
pub const ATTRIBUTION_AMBIGUOUS: u32 = 4;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NativeEventInput {
    pub kind: u32,
    pub relation: u32,
    pub generation: u64,
    pub round: u32,
    pub player_id: u32,
    pub other_player_id: u32,
    pub callback_tick: u64,
    pub action_sequence: u64,
    pub related_event_sequence: u64,
    pub source_observation_tick: u64,
    pub source_observation_generation: u64,
    pub value: i32,
    pub action_source: u32,
    /// Attribution of this record, validated against its kind and relation.
    pub attribution_state: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct NativeEventStats {
    pub version: u32,
    pub size: u32,
    pub accepted: u64,
    pub persisted: u64,
    pub dropped: u64,
    pub write_errors: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeEventRecord {
    pub sequence: u64,
    pub input: NativeEventInput,
}

impl NativeEventRecord {
    pub fn encode(self) -> [u8; RECORD_SIZE] {
        let mut b = [0u8; RECORD_SIZE];
        b[0..8].copy_from_slice(&self.sequence.to_le_bytes());
        b[8..16].copy_from_slice(&self.input.related_event_sequence.to_le_bytes());
        b[16..24].copy_from_slice(&self.input.action_sequence.to_le_bytes());
        b[24..32].copy_from_slice(&self.input.generation.to_le_bytes());
        b[32..40].copy_from_slice(&self.input.callback_tick.to_le_bytes());
        b[40..48].copy_from_slice(&self.input.source_observation_tick.to_le_bytes());
        b[48..56].copy_from_slice(&self.input.source_observation_generation.to_le_bytes());
        b[56..60].copy_from_slice(&self.input.kind.to_le_bytes());
        b[60..64].copy_from_slice(&self.input.relation.to_le_bytes());
        b[64..68].copy_from_slice(&self.input.round.to_le_bytes());
        b[68..72].copy_from_slice(&self.input.player_id.to_le_bytes());
        b[72..76].copy_from_slice(&self.input.other_player_id.to_le_bytes());
        b[76..80].copy_from_slice(&self.input.value.to_le_bytes());
        b[80..84].copy_from_slice(&self.input.action_source.to_le_bytes());
        b[84..88].copy_from_slice(&self.input.attribution_state.to_le_bytes());
        b
    }
}

pub struct NativeEventRecorder {
    path: PathBuf,
    session_id: [u8; 16],
    ids: SessionSequence,
    records: Vec<NativeEventRecord>,
    dropped: u64,
    finished: Option<NativeEventStats>,
}

impl NativeEventRecorder {
    pub fn start(directory: PathBuf, session_id: [u8; 16]) -> io::Result<Self> {
        if session_id.iter().all(|byte| *byte == 0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "zero native event session identity",
            ));
        }
        fs::create_dir_all(&directory)?;
        Ok(Self {
            path: directory.join(FILE_NAME),
            session_id,
            ids: SessionSequence::new(SessionId(session_id)),
            records: Vec::with_capacity(MAX_RECORDS),
            dropped: 0,
            finished: None,
        })
    }

    pub fn emit(&mut self, input: NativeEventInput) -> u64 {
        if self.finished.is_some() || self.records.len() >= MAX_RECORDS {
            self.dropped = self.dropped.saturating_add(1);
            return 0;
        }
        if !matches!(
            input.kind,
            KIND_ACTION
                | KIND_COLLISION
                | KIND_DEATH_CONFIRMED
                | KIND_ROUND_AGGREGATE
                | KIND_DEATH_FROM_COLLISION
                | KIND_SESSION_INTERRUPTED
                | KIND_UNCLASSIFIED_OUTCOME
        ) || !matches!(
            input.relation,
            RELATION_NONE | RELATION_RESULT_OF_EVENT | RELATION_AGGREGATE
        ) {
            self.dropped = self.dropped.saturating_add(1);
            return 0;
        }
        if input.generation == 0
            || input.callback_tick == 0
            || (input.kind == KIND_ACTION
                && ((input.source_observation_generation == 0)
                    != (input.source_observation_tick == 0)
                    || (input.source_observation_generation != 0
                        && (input.source_observation_generation != input.generation
                            || input.source_observation_tick > input.callback_tick))
                    || !(-1..=1).contains(&input.value)))
            || (input.kind != KIND_ACTION
                && (input.source_observation_generation != 0
                    || input.source_observation_tick != 0
                    || input.action_source != 0))
        {
            self.dropped = self.dropped.saturating_add(1);
            return 0;
        }
        if input.relation == RELATION_RESULT_OF_EVENT && input.related_event_sequence == 0 {
            self.dropped = self.dropped.saturating_add(1);
            return 0;
        }
        if (input.kind == KIND_DEATH_FROM_COLLISION) != (input.relation == RELATION_RESULT_OF_EVENT)
        {
            self.dropped = self.dropped.saturating_add(1);
            return 0;
        }
        if input.relation == RELATION_RESULT_OF_EVENT
            && !self.records.iter().any(|record| {
                record.sequence == input.related_event_sequence
                    && record.input.kind == KIND_COLLISION
                    && record.input.player_id == input.player_id
                    && record.input.generation == input.generation
                    && record.input.round == input.round
                    && record.input.callback_tick <= input.callback_tick
            })
        {
            self.dropped = self.dropped.saturating_add(1);
            return 0;
        }
        if input.relation == RELATION_RESULT_OF_EVENT
            && self.records.iter().any(|record| {
                record.input.kind == KIND_DEATH_FROM_COLLISION
                    && record.input.related_event_sequence == input.related_event_sequence
            })
        {
            self.dropped = self.dropped.saturating_add(1);
            return 0;
        }
        if input.relation == RELATION_NONE && input.related_event_sequence != 0 {
            self.dropped = self.dropped.saturating_add(1);
            return 0;
        }
        if input.relation == RELATION_AGGREGATE && input.kind != KIND_ROUND_AGGREGATE {
            self.dropped = self.dropped.saturating_add(1);
            return 0;
        }
        if !attribution_is_consistent(input) {
            self.dropped = self.dropped.saturating_add(1);
            return 0;
        }
        if input.kind == KIND_ACTION && !matches!(input.action_source, 0..=3 | 255) {
            self.dropped = self.dropped.saturating_add(1);
            return 0;
        }
        // The public input is callback data only. Identity is allocated here,
        // never supplied by C++; action rows carry their allocated sequence
        // in both the envelope sequence and action_sequence field.
        if input.action_sequence != 0 {
            self.dropped = self.dropped.saturating_add(1);
            return 0;
        }
        let id = match self.ids.allocate() {
            Ok(ScopedId { sequence, .. }) => sequence,
            Err(AllocationError::Exhausted) => {
                self.dropped = self.dropped.saturating_add(1);
                return 0;
            }
        };
        let mut input = input;
        if input.kind == KIND_ACTION {
            input.action_sequence = id;
        }
        self.records.push(NativeEventRecord {
            sequence: id,
            input,
        });
        id
    }

    pub fn finish(&mut self) -> NativeEventStats {
        if let Some(stats) = self.finished {
            return stats;
        }
        let mut bytes = Vec::with_capacity(HEADER_SIZE + RECORD_SIZE * self.records.len() + 32);
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&VERSION.to_le_bytes());
        bytes.extend_from_slice(&(HEADER_SIZE as u32).to_le_bytes());
        bytes.extend_from_slice(&(RECORD_SIZE as u32).to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&self.session_id);
        bytes.extend_from_slice(&(self.records.len() as u64).to_le_bytes());
        for record in &self.records {
            bytes.extend_from_slice(&record.encode());
        }
        let digest = Sha256::digest(&bytes);
        bytes.extend_from_slice(&digest);
        let partial = self.path.with_extension("arnevt01.partial");
        let write = (|| -> io::Result<()> {
            use std::io::Write;
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&partial)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            if self.path.exists() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "native event stream exists",
                ));
            }
            fs::rename(&partial, &self.path)?;
            if fs::read(&self.path)? != bytes {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "native event readback mismatch",
                ));
            }
            Ok(())
        })();
        let stats = NativeEventStats {
            version: 1,
            size: std::mem::size_of::<NativeEventStats>() as u32,
            accepted: self.records.len() as u64 + self.dropped,
            persisted: if write.is_ok() {
                self.records.len() as u64
            } else {
                0
            },
            dropped: self.dropped
                + if write.is_err() {
                    self.records.len() as u64
                } else {
                    0
                },
            write_errors: u64::from(write.is_err()),
        };
        self.finished = Some(stats);
        stats
    }
}

pub fn decode_file(bytes: &[u8]) -> io::Result<([u8; 16], Vec<NativeEventRecord>)> {
    if bytes.len() < HEADER_SIZE + 32 || &bytes[..8] != MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "native event header missing",
        ));
    }
    let u32_at = |at| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let u64_at = |at| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
    if u32_at(8) != VERSION
        || u32_at(12) as usize != HEADER_SIZE
        || u32_at(16) as usize != RECORD_SIZE
        || u32_at(20) != 0
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unsupported native event header",
        ));
    }
    let count = usize::try_from(u64_at(40))
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "record count overflow"))?;
    if count > MAX_RECORDS || bytes.len() != HEADER_SIZE + count * RECORD_SIZE + 32 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "native event length/count mismatch",
        ));
    }
    let digest_at = bytes.len() - 32;
    if Sha256::digest(&bytes[..digest_at]).as_slice() != &bytes[digest_at..] {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "native event digest mismatch",
        ));
    }
    let session: [u8; 16] = bytes[24..40].try_into().unwrap();
    if session.iter().all(|byte| *byte == 0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "zero session identity",
        ));
    }
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        let b = &bytes[HEADER_SIZE + index * RECORD_SIZE..HEADER_SIZE + (index + 1) * RECORD_SIZE];
        let read64 = |at| u64::from_le_bytes(b[at..at + 8].try_into().unwrap());
        let read32 = |at| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        let input = NativeEventInput {
            kind: read32(56),
            relation: read32(60),
            generation: read64(24),
            round: read32(64),
            player_id: read32(68),
            other_player_id: read32(72),
            callback_tick: read64(32),
            action_sequence: read64(16),
            related_event_sequence: read64(8),
            source_observation_tick: read64(40),
            source_observation_generation: read64(48),
            value: i32::from_le_bytes(b[76..80].try_into().unwrap()),
            action_source: read32(80),
            attribution_state: read32(84),
        };
        if read64(0) != index as u64 + 1
            || !matches!(
                input.kind,
                KIND_ACTION
                    | KIND_COLLISION
                    | KIND_DEATH_CONFIRMED
                    | KIND_ROUND_AGGREGATE
                    | KIND_DEATH_FROM_COLLISION
                    | KIND_SESSION_INTERRUPTED
                    | KIND_UNCLASSIFIED_OUTCOME
            )
            || !matches!(
                input.relation,
                RELATION_NONE | RELATION_RESULT_OF_EVENT | RELATION_AGGREGATE
            )
            || (input.relation == RELATION_RESULT_OF_EVENT && input.related_event_sequence == 0)
            || ((input.kind == KIND_DEATH_FROM_COLLISION)
                != (input.relation == RELATION_RESULT_OF_EVENT))
            || (input.relation == RELATION_NONE && input.related_event_sequence != 0)
            || (input.relation == RELATION_AGGREGATE && input.kind != KIND_ROUND_AGGREGATE)
            || input.generation == 0
            || input.callback_tick == 0
            || (input.kind == KIND_ACTION
                && ((input.source_observation_generation == 0)
                    != (input.source_observation_tick == 0)
                    || (input.source_observation_generation != 0
                        && (input.source_observation_generation != input.generation
                            || input.source_observation_tick > input.callback_tick))
                    || !(-1..=1).contains(&input.value)))
            || (input.kind != KIND_ACTION
                && (input.source_observation_generation != 0
                    || input.source_observation_tick != 0
                    || input.action_source != 0))
            || (input.kind == KIND_ACTION && !matches!(input.action_source, 0..=3 | 255))
            || (input.kind == KIND_ACTION && input.action_sequence != read64(0))
            || (input.kind != KIND_ACTION && input.action_sequence != 0)
            || !attribution_is_consistent(input)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid native event record",
            ));
        }
        let record = NativeEventRecord {
            sequence: read64(0),
            input,
        };
        if input.relation == RELATION_RESULT_OF_EVENT
            && !out.iter().any(|prior: &NativeEventRecord| {
                prior.sequence == input.related_event_sequence
                    && prior.input.kind == KIND_COLLISION
                    && prior.input.player_id == input.player_id
                    && prior.input.generation == input.generation
                    && prior.input.round == input.round
                    && prior.input.callback_tick <= input.callback_tick
            })
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "dangling or inconsistent native event reference",
            ));
        }
        if input.relation == RELATION_RESULT_OF_EVENT
            && out.iter().any(|prior| {
                prior.input.kind == KIND_DEATH_FROM_COLLISION
                    && prior.input.related_event_sequence == input.related_event_sequence
            })
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate native event reference",
            ));
        }
        out.push(record);
    }
    Ok((session, out))
}

fn attribution_is_consistent(input: NativeEventInput) -> bool {
    match (input.kind, input.relation, input.attribution_state) {
        (KIND_ACTION, RELATION_NONE, ATTRIBUTION_DIRECT) => input.related_event_sequence == 0,
        (_, RELATION_RESULT_OF_EVENT, ATTRIBUTION_DIRECT) => true,
        (KIND_ROUND_AGGREGATE, RELATION_AGGREGATE, ATTRIBUTION_AGGREGATE) => true,
        (
            _,
            RELATION_NONE,
            ATTRIBUTION_UNAVAILABLE | ATTRIBUTION_AMBIGUOUS | ATTRIBUTION_MULTIPLE,
        ) if !matches!(input.kind, KIND_ACTION | KIND_ROUND_AGGREGATE) => {
            input.related_event_sequence == 0
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn fixed_envelope_round_trips_and_rejects_corruption() {
        let dir = tempdir().unwrap();
        let mut recorder = NativeEventRecorder::start(dir.path().to_path_buf(), [7; 16]).unwrap();
        let id = recorder.emit(NativeEventInput {
            kind: KIND_ACTION,
            generation: 2,
            round: 3,
            player_id: 4,
            callback_tick: 11,
            source_observation_tick: 9,
            source_observation_generation: 2,
            value: -1,
            action_source: 2,
            attribution_state: ATTRIBUTION_DIRECT,
            ..Default::default()
        });
        assert_eq!(id, 1);
        let stats = recorder.finish();
        assert_eq!(
            (stats.persisted, stats.dropped, stats.write_errors),
            (1, 0, 0)
        );
        let bytes = fs::read(dir.path().join(FILE_NAME)).unwrap();
        let (session, rows) = decode_file(&bytes).unwrap();
        assert_eq!(session, [7; 16]);
        assert_eq!(rows[0].sequence, id);
        assert_eq!(rows[0].input.action_sequence, id);
        assert_eq!(rows[0].input.source_observation_tick, 9);
        assert_eq!(rows[0].input.source_observation_generation, 2);
        assert_eq!(rows[0].input.action_source, 2);
        let mut bad = bytes.clone();
        bad[HEADER_SIZE] ^= 1;
        assert!(decode_file(&bad).is_err());
        let mut bad_state = bytes;
        bad_state[HEADER_SIZE + 84..HEADER_SIZE + 88].copy_from_slice(&u32::MAX.to_le_bytes());
        let digest_at = bad_state.len() - 32;
        let digest = Sha256::digest(&bad_state[..digest_at]);
        bad_state[digest_at..].copy_from_slice(&digest);
        assert!(decode_file(&bad_state).is_err());
    }

    #[test]
    fn zero_session_identity_is_rejected_before_startup() {
        let dir = tempdir().unwrap();
        let result = NativeEventRecorder::start(dir.path().join("zero"), [0; 16]);
        assert!(matches!(result, Err(error) if error.kind() == io::ErrorKind::InvalidInput));
        assert!(!dir.path().join("zero").exists());
    }

    #[test]
    fn action_identity_is_allocated_by_rust_and_cannot_be_forged_by_input() {
        let dir = tempdir().unwrap();
        let mut recorder = NativeEventRecorder::start(dir.path().to_path_buf(), [9; 16]).unwrap();
        let mut forged = NativeEventInput {
            kind: KIND_ACTION,
            generation: 1,
            player_id: 3,
            callback_tick: 5,
            action_sequence: 91,
            attribution_state: ATTRIBUTION_DIRECT,
            ..Default::default()
        };
        assert_eq!(recorder.emit(forged), 0);
        forged.action_sequence = 0;
        let action = recorder.emit(forged);
        assert_eq!(action, 1);
        recorder.finish();
        let (_, rows) = decode_file(&fs::read(dir.path().join(FILE_NAME)).unwrap()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].sequence, action);
        assert_eq!(rows[0].input.action_sequence, action);
    }

    #[test]
    fn bounded_capacity_and_reference_rules_are_explicit() {
        let dir = tempdir().unwrap();
        let mut recorder = NativeEventRecorder::start(dir.path().to_path_buf(), [1; 16]).unwrap();
        assert_eq!(
            recorder.emit(NativeEventInput {
                kind: KIND_DEATH_FROM_COLLISION,
                relation: RELATION_RESULT_OF_EVENT,
                related_event_sequence: 999,
                generation: 1,
                round: 1,
                player_id: 1,
                callback_tick: 1,
                ..Default::default()
            }),
            0
        );
        for index in 0..MAX_RECORDS {
            assert_ne!(
                recorder.emit(NativeEventInput {
                    kind: KIND_ACTION,
                    generation: 1,
                    player_id: 1,
                    callback_tick: index as u64 + 1,
                    attribution_state: ATTRIBUTION_DIRECT,
                    ..Default::default()
                }),
                0
            );
        }
        assert_eq!(
            recorder.emit(NativeEventInput {
                kind: KIND_ACTION,
                generation: 1,
                player_id: 1,
                callback_tick: MAX_RECORDS as u64 + 1,
                attribution_state: ATTRIBUTION_DIRECT,
                ..Default::default()
            }),
            0
        );
        assert_eq!(recorder.finish().dropped, 2);
    }

    #[test]
    fn delayed_event_reference_is_explicit_and_session_resets_are_scoped() {
        let dir = tempdir().unwrap();
        let mut first = NativeEventRecorder::start(dir.path().join("one"), [1; 16]).unwrap();
        let collision = first.emit(NativeEventInput {
            kind: KIND_COLLISION,
            generation: 4,
            round: 2,
            player_id: 8,
            callback_tick: 90,
            attribution_state: ATTRIBUTION_UNAVAILABLE,
            ..Default::default()
        });
        let death = first.emit(NativeEventInput {
            kind: KIND_DEATH_FROM_COLLISION,
            relation: RELATION_RESULT_OF_EVENT,
            related_event_sequence: collision,
            generation: 4,
            round: 2,
            player_id: 8,
            callback_tick: 93,
            attribution_state: ATTRIBUTION_DIRECT,
            ..Default::default()
        });
        assert_eq!((collision, death), (1, 2));
        first.finish();
        let (_, rows) =
            decode_file(&fs::read(dir.path().join("one").join(FILE_NAME)).unwrap()).unwrap();
        assert_eq!(rows[1].input.related_event_sequence, rows[0].sequence);
        let mut second = NativeEventRecorder::start(dir.path().join("two"), [2; 16]).unwrap();
        assert_eq!(
            second.emit(NativeEventInput {
                kind: KIND_ACTION,
                generation: 1,
                player_id: 1,
                callback_tick: 1,
                attribution_state: ATTRIBUTION_DIRECT,
                ..Default::default()
            }),
            1
        );
        second.finish();
        let (session, _) =
            decode_file(&fs::read(dir.path().join("two").join(FILE_NAME)).unwrap()).unwrap();
        assert_eq!(session, [2; 16]);
    }

    #[test]
    fn event_reference_requires_matching_collision_identity() {
        let dir = tempdir().unwrap();
        let mut recorder = NativeEventRecorder::start(dir.path().to_path_buf(), [3; 16]).unwrap();
        let collision = recorder.emit(NativeEventInput {
            kind: KIND_COLLISION,
            generation: 1,
            round: 7,
            player_id: 42,
            callback_tick: 50,
            attribution_state: ATTRIBUTION_UNAVAILABLE,
            ..Default::default()
        });
        assert_eq!(
            recorder.emit(NativeEventInput {
                kind: KIND_DEATH_FROM_COLLISION,
                relation: RELATION_RESULT_OF_EVENT,
                related_event_sequence: collision,
                generation: 1,
                round: 7,
                player_id: 99,
                callback_tick: 51,
                attribution_state: ATTRIBUTION_DIRECT,
                ..Default::default()
            }),
            0
        );
        assert_eq!(recorder.finish().dropped, 1);
    }

    #[test]
    fn attribution_states_are_explicit_and_round_aggregate_stays_aggregate() {
        let dir = tempdir().unwrap();
        let mut recorder = NativeEventRecorder::start(dir.path().to_path_buf(), [4; 16]).unwrap();
        assert_eq!(
            recorder.emit(NativeEventInput {
                kind: KIND_ACTION,
                generation: 1,
                player_id: 7,
                callback_tick: 9,
                attribution_state: ATTRIBUTION_AMBIGUOUS,
                ..Default::default()
            }),
            0
        );
        assert_eq!(
            recorder.emit(NativeEventInput {
                kind: KIND_ROUND_AGGREGATE,
                relation: RELATION_AGGREGATE,
                generation: 1,
                round: 1,
                player_id: 7,
                callback_tick: 9,
                attribution_state: ATTRIBUTION_UNAVAILABLE,
                ..Default::default()
            }),
            0
        );
        for (kind, relation, attribution_state) in [
            (KIND_COLLISION, RELATION_NONE, ATTRIBUTION_UNAVAILABLE),
            (KIND_COLLISION, RELATION_NONE, ATTRIBUTION_AMBIGUOUS),
            (KIND_COLLISION, RELATION_NONE, ATTRIBUTION_MULTIPLE),
            (
                KIND_SESSION_INTERRUPTED,
                RELATION_NONE,
                ATTRIBUTION_UNAVAILABLE,
            ),
            (
                KIND_UNCLASSIFIED_OUTCOME,
                RELATION_NONE,
                ATTRIBUTION_UNAVAILABLE,
            ),
            (
                KIND_ROUND_AGGREGATE,
                RELATION_AGGREGATE,
                ATTRIBUTION_AGGREGATE,
            ),
        ] {
            assert_ne!(
                recorder.emit(NativeEventInput {
                    kind,
                    relation,
                    generation: 1,
                    round: 1,
                    player_id: 7,
                    callback_tick: 10,
                    attribution_state,
                    ..Default::default()
                }),
                0
            );
        }
        assert_eq!(recorder.finish().dropped, 2);
        let (_, rows) = decode_file(&fs::read(dir.path().join(FILE_NAME)).unwrap()).unwrap();
        assert_eq!(
            rows.iter()
                .map(|row| row.input.attribution_state)
                .collect::<Vec<_>>(),
            vec![
                ATTRIBUTION_UNAVAILABLE,
                ATTRIBUTION_AMBIGUOUS,
                ATTRIBUTION_MULTIPLE,
                ATTRIBUTION_UNAVAILABLE,
                ATTRIBUTION_UNAVAILABLE,
                ATTRIBUTION_AGGREGATE,
            ]
        );
    }

    #[test]
    fn persistence_failure_does_not_claim_success_or_overwrite_existing_stream() {
        let dir = tempdir().unwrap();
        let final_path = dir.path().join(FILE_NAME);
        fs::write(&final_path, b"preexisting").unwrap();
        let mut recorder = NativeEventRecorder::start(dir.path().to_path_buf(), [5; 16]).unwrap();
        assert_eq!(
            recorder.emit(NativeEventInput {
                kind: KIND_ACTION,
                generation: 1,
                player_id: 1,
                callback_tick: 1,
                attribution_state: ATTRIBUTION_DIRECT,
                ..Default::default()
            }),
            1
        );
        let stats = recorder.finish();
        assert_eq!(stats.accepted, 1);
        assert_eq!(stats.persisted, 0);
        assert_eq!(stats.dropped, 1);
        assert_eq!(stats.write_errors, 1);
        assert_eq!(fs::read(final_path).unwrap(), b"preexisting");
        assert!(
            dir.path()
                .join("native-events-v1.arnevt01.partial")
                .exists()
        );
    }
}
