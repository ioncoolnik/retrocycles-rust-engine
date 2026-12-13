//! Offline ABI v2 route-input integrity validator. Never invokes gameplay controls.
use retrocycles_arena_bridge::{
    route_input::{RouteEvidenceKey, RouteFrame, RouteInputError},
    route_reconcile::reconcile_capture_dir,
    route_sequence::read_sequence,
};
use std::{error::Error, fs::File, io::BufReader, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    let path = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("usage: route_sequence_check FILE")?,
    );
    if path.is_dir() {
        let report = reconcile_capture_dir(&path);
        println!(
            "capture_status={} recording_integrity_verified={} provenance_status={} manifest_rows={} complete_files={} recovered_records={}",
            if report.complete {
                "complete"
            } else {
                "incomplete"
            },
            report.recording_integrity_verified,
            if report.fully_verified {
                "verified"
            } else if report.complete {
                "legacy_or_unverified"
            } else {
                "incomplete"
            },
            report.manifest_rows,
            report.complete_files,
            report.recovered_records
        );
        for issue in &report.issues {
            println!("issue={issue:?}");
        }
        if !report.complete {
            return Err("capture reconciliation incomplete".into());
        }
        return Ok(());
    }
    let (records, checksum) = read_sequence(&mut BufReader::new(File::open(&path)?))?;
    println!(
        "# format=ARNROU01 records={} sequence_checksum={checksum:016x}",
        records.len()
    );
    println!(
        "generation,round,tick,simulation_time_bits,status,geometry_digest,observation_digest,grid_width,grid_height"
    );
    let mut previous: Option<RouteEvidenceKey> = None;
    for record in &records {
        let key = record.key();
        let obs = record.observation();
        // SAFETY: record owns both arrays until this validation returns.
        let frame =
            unsafe { RouteFrame::from_live(&obs, key.generation, key.capture_tick, previous) };
        match frame {
            Ok(frame) => {
                let id = frame.identity();
                if id.key != key {
                    return Err("replayed evidence key mismatch".into());
                }
                println!(
                    "{},{},{},{:016x},accepted,{:016x},{:016x},{},{}",
                    key.generation,
                    key.round_number,
                    key.capture_tick,
                    key.simulation_time_bits,
                    id.geometry_digest,
                    id.observation_digest,
                    id.grid_width,
                    id.grid_height
                );
            }
            Err(RouteInputError::IncompleteGeometry) => {
                println!(
                    "{},{},{},{:016x},partial_evidence,,,,",
                    key.generation, key.round_number, key.capture_tick, key.simulation_time_bits
                );
            }
            Err(RouteInputError::MissingLocal) => {
                println!(
                    "{},{},{},{:016x},missing_local,,,,",
                    key.generation, key.round_number, key.capture_tick, key.simulation_time_bits
                );
            }
            Err(error) => {
                return Err(format!(
                    "replayed route observation rejected at tick {}: {error:?}",
                    key.capture_tick
                )
                .into());
            }
        }
        previous = Some(key);
    }
    Ok(())
}
