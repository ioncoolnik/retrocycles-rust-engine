//! Versioned, pointer-free ABI v2 observation sequence for offline route evaluation.
//! Integrity checks detect accidental corruption; recorded provenance must be established separately.
use crate::{
    observation::{
        ARENA_OBSERVATION_ABI_VERSION, ArenaBounds, ArenaCaptureSummary, ArenaCoord,
        ArenaGameState, ArenaObservation, ArenaPlayerState, ArenaWallSegment,
        MAX_OBSERVATION_PLAYERS, MAX_OBSERVATION_WALLS, arena_validate_and_construct,
    },
    route_input::{RouteEvidenceKey, RouteFrame, RouteInputError},
};
use std::io::{self, Read, Write};

const MAGIC: &[u8; 8] = b"ARNROU01";
const MAX_RECORDS: usize = 256;
pub(crate) const MAX_RECORD_BYTES: usize =
    256 + MAX_OBSERVATION_WALLS * 48 + MAX_OBSERVATION_PLAYERS * 80;
const PRIME: u64 = 0x100000001b3;

fn bad(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |state, byte| {
        (state ^ u64::from(*byte)).wrapping_mul(PRIME)
    })
}
fn u32le(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn u64le(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn coord(out: &mut Vec<u8>, v: ArenaCoord) {
    u32le(out, v.x.to_bits());
    u32le(out, v.y.to_bits());
}

#[derive(Clone, Debug)]
pub struct OwnedRecord {
    abi_version: u32,
    generation: u64,
    capture_tick: u64,
    bounds: ArenaBounds,
    game_state: ArenaGameState,
    walls: Vec<ArenaWallSegment>,
    players: Vec<ArenaPlayerState>,
    reserved: [u64; 4],
}

impl OwnedRecord {
    /// Copies the validated native arrays before their owner can release them.
    /// # Safety
    /// The caller guarantees that the ABI v2 arrays remain readable for this call.
    pub unsafe fn from_observation(obs: &ArenaObservation) -> io::Result<Self> {
        let mut summary = ArenaCaptureSummary::default();
        if obs.wall_count > MAX_OBSERVATION_WALLS
            || obs.player_count > MAX_OBSERVATION_PLAYERS
            || unsafe {
                arena_validate_and_construct(obs, obs.generation, obs.capture_tick, &mut summary)
            } != 0
        {
            return Err(bad("invalid ABI v2 observation"));
        }
        Ok(Self {
            abi_version: obs.abi_version,
            generation: obs.generation,
            capture_tick: obs.capture_tick,
            bounds: obs.bounds,
            game_state: obs.game_state,
            walls: unsafe { obs.walls() }.to_vec(),
            players: unsafe { obs.players() }.to_vec(),
            reserved: obs.reserved,
        })
    }

    pub fn observation(&self) -> ArenaObservation {
        ArenaObservation {
            abi_version: self.abi_version,
            generation: self.generation,
            capture_tick: self.capture_tick,
            bounds: self.bounds,
            game_state: self.game_state,
            walls: self.walls.as_ptr(),
            wall_count: self.walls.len(),
            players: self.players.as_ptr(),
            player_count: self.players.len(),
            reserved: self.reserved,
        }
    }
    pub fn player_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.players.iter().map(|player| player.player_id)
    }
    pub fn key(&self) -> RouteEvidenceKey {
        RouteEvidenceKey {
            abi_version: self.abi_version,
            generation: self.generation,
            round_number: self.game_state.round_number,
            capture_tick: self.capture_tick,
            simulation_time_bits: self.reserved[0],
        }
    }
    /// Digest of the exact canonical ARNROU01 observation payload. This is
    /// independently reproducible from a validated recorded sequence.
    pub fn payload_digest(&self) -> u64 {
        hash(&self.encode())
    }
    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(256 + self.walls.len() * 48 + self.players.len() * 80);
        u32le(&mut out, self.abi_version);
        u64le(&mut out, self.generation);
        u64le(&mut out, self.capture_tick);
        coord(&mut out, self.bounds.min);
        coord(&mut out, self.bounds.max);
        u32le(&mut out, self.game_state.round_number);
        u64le(&mut out, self.game_state.round_tick);
        u32le(&mut out, self.game_state.game_mode);
        u32le(&mut out, self.game_state.alive_players);
        u32le(&mut out, self.game_state.total_players);
        u32le(&mut out, self.game_state.arena_area.to_bits());
        for value in self.game_state.reserved {
            u64le(&mut out, value);
        }
        for value in self.reserved {
            u64le(&mut out, value);
        }
        u32le(&mut out, self.walls.len() as u32);
        u32le(&mut out, self.players.len() as u32);
        for wall in &self.walls {
            coord(&mut out, wall.start);
            coord(&mut out, wall.end);
            u32le(&mut out, wall.height.to_bits());
            u32le(&mut out, wall.obstacle);
            u32le(&mut out, wall.owner_id);
            u32le(&mut out, wall.team_id);
            u64le(&mut out, wall.creation_tick);
            u64le(&mut out, wall.segment_id);
        }
        for player in &self.players {
            u32le(&mut out, player.player_id);
            u32le(&mut out, player.team_id);
            coord(&mut out, player.position);
            coord(&mut out, player.direction);
            u32le(&mut out, player.speed.to_bits());
            u32le(&mut out, player.face_index);
            u32le(&mut out, player.flags);
            u32le(&mut out, player.round_number);
            u64le(&mut out, player.last_turn_tick);
            for value in player.reserved {
                u64le(&mut out, value);
            }
        }
        out
    }
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}
impl Cursor<'_> {
    fn take<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let end = self
            .pos
            .checked_add(N)
            .ok_or_else(|| bad("record overflow"))?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or_else(|| bad("truncated record"))?;
        self.pos = end;
        Ok(slice.try_into().expect("fixed-size slice"))
    }
    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.take()?))
    }
    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.take()?))
    }
    fn coord(&mut self) -> io::Result<ArenaCoord> {
        Ok(ArenaCoord {
            x: f32::from_bits(self.u32()?),
            y: f32::from_bits(self.u32()?),
        })
    }
}

fn decode(bytes: &[u8]) -> io::Result<OwnedRecord> {
    let mut r = Cursor { bytes, pos: 0 };
    let abi_version = r.u32()?;
    let generation = r.u64()?;
    let capture_tick = r.u64()?;
    let bounds = ArenaBounds {
        min: r.coord()?,
        max: r.coord()?,
    };
    let game_state = ArenaGameState {
        round_number: r.u32()?,
        round_tick: r.u64()?,
        game_mode: r.u32()?,
        alive_players: r.u32()?,
        total_players: r.u32()?,
        arena_area: f32::from_bits(r.u32()?),
        reserved: [r.u64()?, r.u64()?, r.u64()?, r.u64()?],
    };
    let reserved = [r.u64()?, r.u64()?, r.u64()?, r.u64()?];
    let wall_count = r.u32()? as usize;
    let player_count = r.u32()? as usize;
    if wall_count > MAX_OBSERVATION_WALLS || player_count > MAX_OBSERVATION_PLAYERS {
        return Err(bad("record capacity exceeded"));
    }
    let mut walls = Vec::with_capacity(wall_count);
    for _ in 0..wall_count {
        walls.push(ArenaWallSegment {
            start: r.coord()?,
            end: r.coord()?,
            height: f32::from_bits(r.u32()?),
            obstacle: r.u32()?,
            owner_id: r.u32()?,
            team_id: r.u32()?,
            creation_tick: r.u64()?,
            segment_id: r.u64()?,
        });
    }
    let mut players = Vec::with_capacity(player_count);
    for _ in 0..player_count {
        players.push(ArenaPlayerState {
            player_id: r.u32()?,
            team_id: r.u32()?,
            position: r.coord()?,
            direction: r.coord()?,
            speed: f32::from_bits(r.u32()?),
            face_index: r.u32()?,
            flags: r.u32()?,
            round_number: r.u32()?,
            last_turn_tick: r.u64()?,
            reserved: [r.u64()?, r.u64()?, r.u64()?],
        });
    }
    if r.pos != bytes.len() {
        return Err(bad("trailing record data"));
    }
    let record = OwnedRecord {
        abi_version,
        generation,
        capture_tick,
        bounds,
        game_state,
        walls,
        players,
        reserved,
    };
    let obs = record.observation();
    // SAFETY: both arrays belong to `record` and remain live during validation.
    let mut summary = ArenaCaptureSummary::default();
    if unsafe { arena_validate_and_construct(&obs, generation, capture_tick, &mut summary) } != 0 {
        return Err(bad("malformed ABI v2 observation"));
    }
    Ok(record)
}

pub(crate) fn validate_next(
    previous: Option<RouteEvidenceKey>,
    key: RouteEvidenceKey,
) -> io::Result<()> {
    if key.abi_version != ARENA_OBSERVATION_ABI_VERSION
        || key.generation == 0
        || key.capture_tick == 0
        || !f64::from_bits(key.simulation_time_bits).is_finite()
    {
        return Err(bad("invalid observation key"));
    }
    if let Some(last) = previous
        && (key.generation < last.generation
            || (key.generation == last.generation
                && (key.round_number != last.round_number
                    || key.capture_tick <= last.capture_tick
                    || f64::from_bits(key.simulation_time_bits)
                        <= f64::from_bits(last.simulation_time_bits)))
            || (key.generation > last.generation && key.round_number == last.round_number))
    {
        return Err(bad("duplicate, reordered, stale or mismatched observation"));
    }
    Ok(())
}

fn validate_order(records: &[OwnedRecord]) -> io::Result<()> {
    if records.is_empty() || records.len() > MAX_RECORDS {
        return Err(bad("invalid record count"));
    }
    let mut previous: Option<RouteEvidenceKey> = None;
    for (index, record) in records.iter().enumerate() {
        let key = record.key();
        validate_next(previous, key).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!(
                    "record {index}, generation {}, round {}, tick {}: {error}",
                    key.generation, key.round_number, key.capture_tick
                ),
            )
        })?;
        let obs = record.observation();
        // SAFETY: records own their arrays for the duration of validation.
        match unsafe { RouteFrame::from_live(&obs, key.generation, key.capture_tick, previous) } {
            Ok(frame) if frame.identity().key == key => {}
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "record {index}, generation {}, round {}, tick {}, player_ids {:?} ({} total): route evidence key mismatch",
                        key.generation,
                        key.round_number,
                        key.capture_tick,
                        record
                            .players
                            .iter()
                            .take(8)
                            .map(|player| player.player_id)
                            .collect::<Vec<_>>(),
                        record.players.len()
                    ),
                ));
            }
            // A native observation may outlive the local cycle (for example,
            // after elimination). It remains valid capture evidence, although
            // no route can be generated or verified as training input from it.
            Err(RouteInputError::IncompleteGeometry | RouteInputError::MissingLocal) => {}
            Err(error) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "record {index}, generation {}, round {}, tick {}, player_ids {:?} ({} total): route input {error:?}",
                        key.generation,
                        key.round_number,
                        key.capture_tick,
                        record
                            .players
                            .iter()
                            .take(8)
                            .map(|player| player.player_id)
                            .collect::<Vec<_>>(),
                        record.players.len()
                    ),
                ));
            }
        }
        previous = Some(key);
    }
    Ok(())
}

/// Writes at most 256 complete ABI v2 observations. Each record and the whole
/// sequence carry an FNV-1a integrity check; hashes are not cryptographic.
pub fn write_sequence(out: &mut impl Write, records: &[OwnedRecord]) -> io::Result<u64> {
    validate_order(records)?;
    out.write_all(MAGIC)?;
    out.write_all(&(records.len() as u32).to_le_bytes())?;
    let mut sequence_hash = 0xcbf29ce484222325_u64;
    for record in records {
        let bytes = record.encode();
        if bytes.len() > MAX_RECORD_BYTES {
            return Err(bad("record too large"));
        }
        let digest = hash(&bytes);
        out.write_all(&(bytes.len() as u32).to_le_bytes())?;
        out.write_all(&bytes)?;
        out.write_all(&digest.to_le_bytes())?;
        sequence_hash = (sequence_hash ^ digest).wrapping_mul(PRIME);
    }
    out.write_all(&sequence_hash.to_le_bytes())?;
    Ok(sequence_hash)
}

/// Rejects truncation, altered payloads, trailing data and invalid chronology.
pub fn read_sequence(input: &mut impl Read) -> io::Result<(Vec<OwnedRecord>, u64)> {
    let mut magic = [0; 8];
    input.read_exact(&mut magic)?;
    if &magic != MAGIC {
        return Err(bad("unknown route sequence version"));
    }
    let mut number = [0; 4];
    input.read_exact(&mut number)?;
    let count = u32::from_le_bytes(number) as usize;
    if count == 0 || count > MAX_RECORDS {
        return Err(bad("invalid record count"));
    }
    let mut records = Vec::with_capacity(count);
    let mut sequence_hash = 0xcbf29ce484222325_u64;
    for _ in 0..count {
        input.read_exact(&mut number)?;
        let len = u32::from_le_bytes(number) as usize;
        if !(128..=MAX_RECORD_BYTES).contains(&len) {
            return Err(bad("invalid record length"));
        }
        let mut bytes = vec![0; len];
        input.read_exact(&mut bytes)?;
        let mut digest = [0; 8];
        input.read_exact(&mut digest)?;
        let digest = u64::from_le_bytes(digest);
        if hash(&bytes) != digest {
            return Err(bad("record checksum mismatch"));
        }
        records.push(decode(&bytes)?);
        sequence_hash = (sequence_hash ^ digest).wrapping_mul(PRIME);
    }
    let mut digest = [0; 8];
    input.read_exact(&mut digest)?;
    if u64::from_le_bytes(digest) != sequence_hash {
        return Err(bad("sequence checksum mismatch"));
    }
    if input.read(&mut [0])? != 0 {
        return Err(bad("trailing sequence data"));
    }
    validate_order(&records)?;
    Ok((records, sequence_hash))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(tick: u64) -> OwnedRecord {
        let corners = [(0., 0.), (64., 0.), (64., 64.), (0., 64.)];
        let walls = (0..4)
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
        let players = vec![ArenaPlayerState {
            player_id: 7,
            team_id: 1,
            position: ArenaCoord { x: 24., y: 24. },
            direction: ArenaCoord { x: 1., y: 0. },
            speed: 10.,
            face_index: 0,
            flags: 0xb,
            round_number: 1,
            last_turn_tick: 0,
            reserved: [(tick as f64 * 0.1).to_bits(), 0, 0],
        }];
        OwnedRecord {
            abi_version: ARENA_OBSERVATION_ABI_VERSION,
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
            walls,
            players,
            reserved: [(tick as f64 * 0.1).to_bits(), 0, 0, 0],
        }
    }

    #[test]
    fn exact_round_trip_and_integrity_failures() {
        let records = [fixture(1), fixture(2)];
        let mut file = Vec::new();
        let checksum = write_sequence(&mut file, &records).unwrap();
        let (restored, second) = read_sequence(&mut file.as_slice()).unwrap();
        assert_eq!(checksum, second);
        assert_eq!(restored[0].encode(), records[0].encode());
        assert_eq!(restored[1].key(), records[1].key());
        for len in [0, 7, 12, 13, file.len() - 1] {
            assert!(read_sequence(&mut &file[..len]).is_err());
        }
        let mut changed = file.clone();
        changed[30] ^= 1;
        assert!(read_sequence(&mut changed.as_slice()).is_err());
        let mut changed = file.clone();
        changed.extend_from_slice(b"extra");
        assert!(read_sequence(&mut changed.as_slice()).is_err());
        let mut changed = file.clone();
        changed[7] = b'2';
        assert!(read_sequence(&mut changed.as_slice()).is_err());
        let mut changed = file.clone();
        changed[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(read_sequence(&mut changed.as_slice()).is_err());
    }

    #[test]
    fn chronology_identity_and_malformed_input_are_rejected() {
        let a = fixture(1);
        let b = fixture(2);
        for records in [vec![a.clone(), a.clone()], vec![b.clone(), a.clone()]] {
            assert!(write_sequence(&mut Vec::new(), &records).is_err());
        }
        let mut stale = b.clone();
        stale.reserved[0] = a.reserved[0];
        assert!(write_sequence(&mut Vec::new(), &[a.clone(), stale]).is_err());
        let mut mismatch = b.clone();
        mismatch.generation = 2;
        assert!(write_sequence(&mut Vec::new(), &[a.clone(), mismatch]).is_err());
        let mut duplicate = a.clone();
        duplicate.players.push(duplicate.players[0]);
        assert!(write_sequence(&mut Vec::new(), &[duplicate]).is_err());
        let mut invalid = a.clone();
        invalid.players[0].speed = f32::NAN;
        assert!(write_sequence(&mut Vec::new(), &[invalid]).is_err());
        let mut too_many = Vec::new();
        for tick in 1..=257 {
            too_many.push(fixture(tick));
        }
        assert!(write_sequence(&mut Vec::new(), &too_many).is_err());
        let mut reset = b.clone();
        reset.generation = 2;
        reset.game_state.round_number = 2;
        reset.players[0].round_number = 2;
        reset.capture_tick = 1;
        reset.game_state.round_tick = 1;
        reset.reserved[0] = 0.1_f64.to_bits();
        reset.players[0].reserved[0] = reset.reserved[0];
        let mut encoded = Vec::new();
        write_sequence(&mut encoded, &[a.clone(), reset]).unwrap();
        assert_eq!(read_sequence(&mut encoded.as_slice()).unwrap().0.len(), 2);
        let mut incomplete = a.clone();
        incomplete.walls.pop();
        let mut file = Vec::new();
        write_sequence(&mut file, &[incomplete]).unwrap();
        assert_eq!(read_sequence(&mut file.as_slice()).unwrap().0.len(), 1);
    }

    #[test]
    fn sequence_write_reports_failing_record_and_underlying_route_error() {
        let mut invalid = fixture(7);
        invalid.players[0].speed = f32::NAN;
        let error = write_sequence(&mut Vec::new(), &[invalid]).unwrap_err();
        let message = error.to_string();
        assert!(message.contains("record 0, generation 1, round 1, tick 7"));
        assert!(message.contains("route input"));
        assert!(!message.contains("route evidence mismatch or invalid observation"));
    }

    #[test]
    fn missing_local_is_preserved_as_observation_but_ambiguous_local_is_rejected() {
        let mut missing = fixture(1);
        missing.players[0].flags &= !8;
        let mut bytes = Vec::new();
        write_sequence(&mut bytes, &[missing.clone()]).unwrap();
        let (decoded, _) = read_sequence(&mut bytes.as_slice()).unwrap();
        assert_eq!(decoded[0].encode(), missing.encode());
        assert_eq!(
            unsafe { RouteFrame::from_live(&decoded[0].observation(), 1, 1, None) }.unwrap_err(),
            RouteInputError::MissingLocal
        );

        let mut ambiguous = fixture(2);
        let mut second = ambiguous.players[0];
        second.player_id = 8;
        ambiguous.players.push(second);
        ambiguous.game_state.total_players = 2;
        ambiguous.game_state.alive_players = 2;
        assert!(write_sequence(&mut Vec::new(), &[ambiguous]).is_err());
    }

    #[test]
    fn replay_identity_matches_source_and_rejects_changed_geometry_fingerprint() {
        let source = fixture(1);
        let key = source.key();
        let original = unsafe {
            RouteFrame::from_live(
                &source.observation(),
                key.generation,
                key.capture_tick,
                None,
            )
        }
        .unwrap();
        let mut file = Vec::new();
        write_sequence(&mut file, std::slice::from_ref(&source)).unwrap();
        let decoded = read_sequence(&mut file.as_slice()).unwrap().0.remove(0);
        let replayed = unsafe {
            RouteFrame::from_live(
                &decoded.observation(),
                key.generation,
                key.capture_tick,
                None,
            )
        }
        .unwrap();
        assert_eq!(original.identity(), replayed.identity());
        let mut changed = source;
        changed.walls[0].height = 2.;
        let changed = unsafe {
            RouteFrame::from_live(
                &changed.observation(),
                key.generation,
                key.capture_tick,
                None,
            )
        }
        .unwrap();
        assert!(changed.verify_evidence(original.identity()).is_err());
    }
}
