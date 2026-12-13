//! Recover verified, manifest-backed route chunks into a new incomplete output.
use retrocycles_arena_bridge::route_recovery::recover_verified_chunks;
use std::{error::Error, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args_os().skip(1);
    let source = PathBuf::from(
        arguments
            .next()
            .ok_or("usage: route_recover SOURCE_CAPTURE_DIR NEW_RECOVERY_DIR")?,
    );
    let destination = PathBuf::from(
        arguments
            .next()
            .ok_or("usage: route_recover SOURCE_CAPTURE_DIR NEW_RECOVERY_DIR")?,
    );
    if arguments.next().is_some() {
        return Err("usage: route_recover SOURCE_CAPTURE_DIR NEW_RECOVERY_DIR".into());
    }
    let report = recover_verified_chunks(&source, &destination)?;
    println!(
        "recovery_status=incomplete verified_chunks={} verified_records={} output={}",
        report.recovered_chunks,
        report.recovered_records,
        report.destination.display()
    );
    for warning in report.warnings {
        println!(
            "warning file={:?} reason={:?}",
            warning.file, warning.reason
        );
    }
    for issue in report.reconciliation.issues {
        println!("reconciliation_issue={issue:?}");
    }
    Ok(())
}
