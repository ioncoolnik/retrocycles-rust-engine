//! Fixed-size planner input log. All payload structs have asserted, padding-free ABI layouts.
use super::*;
use std::io::{self, Read};

const MAGIC: &[u8; 8] = b"ARNREP02";
const RECORD: &[u8; 8] = b"RECORD02";

fn bytes<T>(value: &T) -> &[u8] {
    // The two ABI structs consist solely of initialized fixed-width fields; their
    // compile-time layout assertions account for every byte.
    unsafe { std::slice::from_raw_parts((value as *const T).cast(), size_of::<T>()) }
}

pub(super) fn write_header(out: &mut impl Write, count: usize) -> io::Result<()> {
    if count == 0 || count > LOG_LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid record count",
        ));
    }
    out.write_all(MAGIC)?;
    out.write_all(&(count as u32).to_le_bytes())
}

pub(super) fn write_record(
    out: &mut impl Write,
    job: &Job,
    status: &str,
    turn: Option<i32>,
    margin: f64,
) -> io::Result<()> {
    let status = match status {
        "ok" => 0_u32,
        "stale" => 1,
        "timeout" => 2,
        "invalid_action" => 3,
        "decline" => 4,
        "error" => 5,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unknown status",
            ));
        }
    };
    out.write_all(RECORD)?;
    out.write_all(&job.tick.to_le_bytes())?;
    out.write_all(bytes(&job.obs))?;
    out.write_all(bytes(&job.look))?;
    out.write_all(&status.to_le_bytes())?;
    out.write_all(&turn.unwrap_or(i32::MIN).to_le_bytes())?;
    out.write_all(&margin.to_bits().to_le_bytes())
}

fn read_struct<T: Copy>(input: &mut impl Read) -> io::Result<T> {
    let mut value = std::mem::MaybeUninit::<T>::uninit();
    // Both call sites are initialized by a complete read before assume_init.
    let bytes =
        unsafe { std::slice::from_raw_parts_mut(value.as_mut_ptr().cast::<u8>(), size_of::<T>()) };
    input.read_exact(bytes)?;
    Ok(unsafe { value.assume_init() })
}

/// Replay the exact captured planner values, rejecting truncation, duplicate or
/// reordered ticks and decisions that differ from the original live evaluation.
pub fn verify(path: &std::path::Path) -> io::Result<(usize, u64)> {
    let mut input = std::io::BufReader::new(std::fs::File::open(path)?);
    if read_struct::<[u8; 8]>(&mut input)? != *MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unknown replay version",
        ));
    }
    let count = u32::from_le_bytes(read_struct::<[u8; 4]>(&mut input)?) as usize;
    if count == 0 || count > LOG_LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid record count",
        ));
    }
    let mut last = 0;
    let mut generation = 0;
    let mut checksum = 0_u64;
    for _ in 0..count {
        if read_struct::<[u8; 8]>(&mut input)? != *RECORD {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "bad replay magic",
            ));
        }
        let tick = u64::from_le_bytes(read_struct::<[u8; 8]>(&mut input)?);
        let obs: ArenaAiObservation = read_struct(&mut input)?;
        let look: ArenaAiLookahead = read_struct(&mut input)?;
        let status = u32::from_le_bytes(read_struct::<[u8; 4]>(&mut input)?);
        let expected = i32::from_le_bytes(read_struct::<[u8; 4]>(&mut input)?);
        let margin = u64::from_le_bytes(read_struct::<[u8; 8]>(&mut input)?);
        if tick <= last
            || obs.cycle_generation < generation
            || obs.cycle_generation == 0
            || validate(&obs).is_err()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid replay order or observation",
            ));
        }
        let actual = planner::plan_scored(&obs, &look);
        if status > 5
            || (status == 0
                && !matches!(actual, Ok((turn, score)) if turn == expected && score.to_bits() == margin && valid_turn(turn, obs.legal_turns)))
            || (status != 0 && expected != i32::MIN)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("decision mismatch at tick {tick}"),
            ));
        }
        last = tick;
        generation = obs.cycle_generation;
        checksum = checksum.wrapping_mul(0x100000001b3).wrapping_add(
            tick ^ u64::from(generation) ^ u64::from(status) ^ expected as u64 ^ margin,
        );
    }
    if input.read(&mut [0])? != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "trailing replay data",
        ));
    }
    Ok((count, checksum))
}

/// Repeated CPU-only planner work on the canonical captured inputs. File I/O
/// and native sensors are deliberately outside the timed region.
pub fn benchmark(path: &std::path::Path, repeats: usize) -> io::Result<(f64, f64, usize)> {
    verify(path)?;
    if repeats == 0 || repeats > 10000 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid repeat count",
        ));
    }
    let mut input = std::io::BufReader::new(std::fs::File::open(path)?);
    let _ = read_struct::<[u8; 8]>(&mut input)?;
    let count = u32::from_le_bytes(read_struct::<[u8; 4]>(&mut input)?) as usize;
    let mut jobs = Vec::with_capacity(count);
    for _ in 0..count {
        let _ = read_struct::<[u8; 16]>(&mut input)?;
        let obs = read_struct::<ArenaAiObservation>(&mut input)?;
        let look = read_struct::<ArenaAiLookahead>(&mut input)?;
        let _ = read_struct::<[u8; 16]>(&mut input)?;
        jobs.push((obs, look));
    }
    let baseline = Instant::now();
    for _ in 0..repeats {
        for pair in &jobs {
            std::hint::black_box(pair);
        }
    }
    let baseline_us = baseline.elapsed().as_secs_f64() * 1e6;
    let planned = Instant::now();
    for _ in 0..repeats {
        for (obs, look) in &jobs {
            let _ = std::hint::black_box(planner::plan_scored(obs, look));
        }
    }
    let planned_us = planned.elapsed().as_secs_f64() * 1e6;
    Ok((baseline_us, planned_us, count * repeats))
}

pub(super) fn load_jobs(path: &std::path::Path) -> io::Result<Vec<Job>> {
    verify(path)?;
    let mut input = std::io::BufReader::new(std::fs::File::open(path)?);
    let _ = read_struct::<[u8; 8]>(&mut input)?;
    let count = u32::from_le_bytes(read_struct::<[u8; 4]>(&mut input)?) as usize;
    let mut jobs = Vec::with_capacity(count);
    for _ in 0..count {
        let _ = read_struct::<[u8; 8]>(&mut input)?;
        let tick = u64::from_le_bytes(read_struct::<[u8; 8]>(&mut input)?);
        let obs = read_struct::<ArenaAiObservation>(&mut input)?;
        let look = read_struct::<ArenaAiLookahead>(&mut input)?;
        let _ = read_struct::<[u8; 16]>(&mut input)?;
        jobs.push(Job {
            obs,
            look,
            tick,
            ready: Instant::now(),
            conversion: Duration::ZERO,
            replay: true,
        });
    }
    Ok(jobs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_rejects_duplicate_and_truncated_records() {
        let obs = crate::ai::tests::observation();
        let look = ArenaAiLookahead {
            version: VERSION,
            size: 72,
            horizon_seconds: 0.35,
            headings: [
                ArenaCoord { x: 1., y: 0. },
                ArenaCoord { x: 0., y: 1. },
                ArenaCoord { x: 0., y: -1. },
            ],
            exits: [[20.; 3]; 3],
        };
        let job = Job {
            obs,
            look,
            tick: 4,
            ready: Instant::now(),
            conversion: Duration::ZERO,
            replay: false,
        };
        let (turn, margin) = planner::plan_scored(&job.obs, &job.look).unwrap();
        let mut data = Vec::new();
        write_header(&mut data, 1).unwrap();
        write_record(&mut data, &job, "ok", Some(turn), margin).unwrap();
        let path = std::env::temp_dir().join(format!("arena-replay-{}.bin", std::process::id()));
        std::fs::write(&path, &data).unwrap();
        assert_eq!(verify(&path).unwrap().0, 1);
        assert_eq!(benchmark(&path, 2).unwrap().2, 2);
        assert!(benchmark(&path, 0).is_err());
        assert_eq!(verify(&path).unwrap(), verify(&path).unwrap());
        let mut bad_score = data.clone();
        *bad_score.last_mut().unwrap() ^= 1;
        std::fs::write(&path, &bad_score).unwrap();
        assert!(verify(&path).is_err());
        let mut bad_status = data.clone();
        bad_status[12 + 8 + 8 + 344 + 72] = 255;
        std::fs::write(&path, &bad_status).unwrap();
        assert!(verify(&path).is_err());
        let mut duplicate = data.clone();
        duplicate.extend_from_slice(&data[12..]);
        std::fs::write(&path, &duplicate).unwrap();
        assert!(verify(&path).is_err());
        data.pop();
        std::fs::write(&path, &data).unwrap();
        assert!(verify(&path).is_err());
        let mut invalid = data.clone();
        invalid[8..12].copy_from_slice(&5000_u32.to_le_bytes());
        std::fs::write(&path, &invalid).unwrap();
        assert!(verify(&path).is_err());
        invalid = data.clone();
        invalid[7] = b'1';
        std::fs::write(&path, &invalid).unwrap();
        assert!(verify(&path).is_err());
        std::fs::remove_file(path).unwrap();
    }
}
