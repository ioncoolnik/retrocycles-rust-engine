//! Command-line integration for dataset construction (Stage 8).
//!
//! Provides a `dataset build` subcommand using the project's existing
//! CLI conventions. The command supports input/output paths, deterministic
//! split seed, and validation options.
//!
//! Experimental `--allow-leaky-split` is only enabled with explicit user
//! selection and marks output as unsuitable for trustworthy evaluation.

use crate::dataset::chunk::ChunkHeader;
use crate::dataset::crash_safe::{CrashSafeOutput, DatasetStatus};
use crate::dataset::eligibility::evaluate_eligibility;
use crate::dataset::manifest::{
    ChunkIntegrity, compute_chunk_sha256, compute_manifest_digest, generate_manifest,
    serialize_manifest,
};
use crate::dataset::matching::{match_batch, match_result_to_sample};
use crate::dataset::record::RejectionReason;
use crate::dataset::splitter::{SplitConfig, split_by_session};
use crate::dataset::writer::DatasetWriter;
use crate::outcome_record::{self, OutcomeEvent};
use crate::transition_link_record::TransitionLinkRecord;
use sha2::Digest as _;
use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub const HELP: &str = "Usage: dataset <command> [arguments]

  build <input> <output> [--seed N] [--allow-leaky-split] [--validate]
  validate <directory> [--json [--min-class-samples N]]
  inspect <directory>
  migrate <source> <destination>
  help [command]

Use dataset <command> --help for details.
Exit codes: 0 success, 1 validation failure, 2 usage or command error.";

pub fn command_help(command: &str) -> Option<&'static str> {
    Some(match command {
        "build" => {
            "Usage: dataset build <input> <output> [--seed N] [--allow-leaky-split] [--validate]\nBuild from transition and outcome recordings. Default seed: 24229. The leaky split option is experimental."
        }
        "validate" => {
            "Usage: dataset validate <directory> [--json [--min-class-samples N]]\nCheck the existing dataset. JSON report version 1 reports coverage separately, with a default minimum of 101 per class."
        }
        "inspect" => {
            "Usage: dataset inspect <directory>\nPrint manifest identity and per-record verification states, including readable INVALID and UNVERIFIABLE records."
        }
        "migrate" => {
            "Usage: dataset migrate <source> <destination>\nPublish a validated schema-2 copy at a new destination with training eligibility withheld. Legacy promotion is unavailable."
        }
        _ => return None,
    })
}

/// CLI subcommands for dataset operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DatasetCommand {
    /// Build a DATASETv2 dataset from source recordings.
    Build {
        /// Input directory containing source recording chunks.
        input: PathBuf,
        /// Output directory for the generated dataset.
        output: PathBuf,
        /// Deterministic split seed.
        seed: u64,
        /// Enable experimental leaky split (marks output as untrustworthy).
        allow_leaky_split: bool,
        /// Validate output after construction.
        validate: bool,
    },
    /// Validate an existing dataset directory without rebuilding it.
    Validate { directory: PathBuf },
    /// Emit a versioned, machine-readable validation report.
    ValidateJson {
        directory: PathBuf,
        min_class_samples: u64,
    },
    /// Validate and display each sample's schema and verification state.
    Inspect { directory: PathBuf },
    /// Create a byte-preserving copy of an already verified schema-2 dataset.
    Migrate {
        source: PathBuf,
        destination: PathBuf,
    },
}

/// Parses command-line arguments into a DatasetCommand.
pub fn parse_args(args: &[String]) -> Result<DatasetCommand, String> {
    if args.len() < 2 {
        return Err(
            "Usage: dataset build <input> <output> [--seed N] [--allow-leaky-split] [--validate] | dataset validate <directory> [--json] [--min-class-samples N] | dataset inspect <directory> | dataset migrate <source> <destination>"
                .to_string(),
        );
    }
    if args[1].is_empty() || args[1].starts_with("--") {
        return Err(format!("{} requires a path as its first argument", args[0]));
    }

    match args[0].as_str() {
        "validate" => {
            if args.len() == 2 {
                return Ok(DatasetCommand::Validate {
                    directory: PathBuf::from(&args[1]),
                });
            }
            if args.len() != 3 && args.len() != 5 {
                return Err(
                    "Usage: dataset validate <directory> --json [--min-class-samples N]"
                        .to_string(),
                );
            }
            if args[2] != "--json" {
                return Err("dataset validate options must begin with --json".to_string());
            }
            let min_class_samples = if args.len() == 5 {
                if args[3] != "--min-class-samples" {
                    return Err("expected --min-class-samples N".to_string());
                }
                args[4]
                    .parse::<u64>()
                    .ok()
                    .filter(|value| *value > 0)
                    .ok_or_else(|| "minimum class samples must be a positive integer".to_string())?
            } else {
                crate::dataset::validation::DEFAULT_MIN_CLASS_SAMPLES
            };
            Ok(DatasetCommand::ValidateJson {
                directory: PathBuf::from(&args[1]),
                min_class_samples,
            })
        }
        "inspect" => {
            if args.len() != 2 {
                return Err("Usage: dataset inspect <directory>".to_string());
            }
            Ok(DatasetCommand::Inspect {
                directory: PathBuf::from(&args[1]),
            })
        }
        "migrate" => {
            if args.len() != 3 || args[2].is_empty() || args[2].starts_with("--") {
                return Err("Usage: dataset migrate <source> <destination>".to_string());
            }
            Ok(DatasetCommand::Migrate {
                source: PathBuf::from(&args[1]),
                destination: PathBuf::from(&args[2]),
            })
        }
        "build" => {
            if args.len() < 3 || args[2].is_empty() || args[2].starts_with("--") {
                return Err("Usage: dataset build <input> <output> [options]".to_string());
            }
            let input = PathBuf::from(&args[1]);
            let output = PathBuf::from(&args[2]);
            let mut seed = 24229u64;
            let mut allow_leaky_split = false;
            let mut validate = false;

            let mut i = 3;
            while i < args.len() {
                match args[i].as_str() {
                    "--seed" => {
                        i += 1;
                        if i >= args.len() {
                            return Err("--seed requires a value".to_string());
                        }
                        seed = args[i]
                            .parse()
                            .map_err(|e| format!("invalid seed: {}", e))?;
                    }
                    "--allow-leaky-split" => {
                        allow_leaky_split = true;
                    }
                    "--validate" => {
                        validate = true;
                    }
                    _ => {
                        return Err(format!("unknown option: {}", args[i]));
                    }
                }
                i += 1;
            }

            Ok(DatasetCommand::Build {
                input,
                output,
                seed,
                allow_leaky_split,
                validate,
            })
        }
        _ => Err(format!("unknown command: {}", args[0])),
    }
}

/// Executes a dataset construction command.
pub fn execute_command(command: &DatasetCommand) -> io::Result<()> {
    match command {
        DatasetCommand::Build {
            input,
            output,
            seed,
            allow_leaky_split,
            validate,
        } => build_dataset(input, output, *seed, *allow_leaky_split, *validate),
        DatasetCommand::Validate { directory } => {
            let report = crate::dataset::validation::ValidationReport::inspect(
                directory,
                crate::dataset::validation::DEFAULT_MIN_CLASS_SAMPLES,
            );
            require_valid_report(&report)?;
            println!(
                "Dataset structural validation passed: {}",
                directory.display()
            );
            println!(
                "Training eligibility: NOT_ESTABLISHED (independent causal evidence and data-origin policy required)"
            );
            Ok(())
        }
        DatasetCommand::ValidateJson {
            directory,
            min_class_samples,
        } => {
            let report = crate::dataset::validation::ValidationReport::inspect(
                directory,
                *min_class_samples,
            );
            println!("{}", report.to_json());
            require_valid_report(&report)
        }
        DatasetCommand::Inspect { directory } => {
            let inspection = crate::dataset::crash_safe::inspect_dataset(directory)?;
            let invalid_count = inspection
                .samples
                .iter()
                .filter(|sample| {
                    sample.verification == crate::dataset::record::VerificationState::Invalid
                })
                .count();
            println!(
                "Dataset inspection completed: frame_format_version={} sample_schema_version={} samples={} invalid_samples={}",
                inspection.frame_format_version,
                inspection.sample_schema_version,
                inspection.samples.len(),
                invalid_count
            );
            println!(
                "manifest_digest={} chunks={} bytes={} rejected_source_records={} leaky_split={}",
                inspection.manifest_digest,
                inspection.total_chunks,
                inspection.total_bytes,
                inspection.rejected_source_records,
                inspection.is_leaky,
            );
            println!("training_eligibility=NOT_ESTABLISHED");
            for sample in inspection.samples {
                let verification = match sample.verification {
                    crate::dataset::record::VerificationState::Verified => "VERIFIED",
                    crate::dataset::record::VerificationState::Unverifiable => "UNVERIFIABLE",
                    crate::dataset::record::VerificationState::Invalid => "INVALID",
                };
                println!(
                    "record={} chunk={} session={} episode={} round={} transition_tick={} player={} source_transition_schema={} verification={} issue={}",
                    sample.ordinal,
                    sample.chunk_file,
                    sample
                        .session_id
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>(),
                    sample.episode_id,
                    sample.round_number,
                    sample.transition_capture_tick,
                    sample.player_id,
                    sample.source_transition_schema_version,
                    verification,
                    sample.verification_issue.as_deref().unwrap_or("none"),
                );
            }
            Ok(())
        }
        DatasetCommand::Migrate {
            source,
            destination,
        } => migrate_dataset(source, destination),
    }
}

fn require_valid_report(report: &crate::dataset::validation::ValidationReport) -> io::Result<()> {
    if report.passes_file_validation() {
        return Ok(());
    }
    let reason = report.issues.first().map_or_else(
        || {
            format!(
                "dataset is empty or uses a leaky split (samples={}, leaky_split={})",
                report.samples, report.leaky_split
            )
        },
        |issue| format!("{}: {issue}", report.status),
    );
    Err(io::Error::new(
        report.read_error_kind.unwrap_or(io::ErrorKind::InvalidData),
        reason,
    ))
}

/// Performs the only currently supportable migration: an exact, validated copy of a
/// schema-2 dataset into a new directory. Schema 1 cannot be promoted because its
/// original outcome event tick is unavailable and no trusted recovery interface exists.
fn migrate_dataset(source: &Path, destination: &Path) -> io::Result<()> {
    migrate_dataset_with_io(source, destination, &MigrationIo::default())
}

/// Test injection is compiled only into the bridge's unit-test build. Normal
/// binaries always use the real filesystem and have no failure configuration.
#[derive(Default)]
struct MigrationIo {
    #[cfg(test)]
    fail_operations: HashSet<&'static str>,
}

impl MigrationIo {
    #[cfg(test)]
    fn with_failures(failures: &[&'static str]) -> Self {
        Self {
            fail_operations: failures.iter().copied().collect(),
        }
    }

    fn injected_failure(&self, operation: &'static str) -> io::Result<()> {
        #[cfg(test)]
        if self.fail_operations.contains(operation) {
            return Err(io::Error::other(format!(
                "injected migration {operation} failure"
            )));
        }
        #[cfg(not(test))]
        let _ = operation;
        Ok(())
    }

    fn create_staging_dir(&self, path: &Path) -> io::Result<()> {
        self.injected_failure("staging creation")?;
        fs::create_dir(path)
    }

    fn write_staging_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        use std::io::Write as _;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        #[cfg(test)]
        if self.fail_operations.contains("file write") {
            let partial_len = bytes.len() / 2;
            file.write_all(&bytes[..partial_len])?;
            return Err(io::Error::other("injected migration file write failure"));
        }
        file.write_all(bytes)?;
        self.injected_failure("flush")?;
        file.flush()?;
        self.injected_failure("synchronization")?;
        file.sync_all()
    }

    fn publish(&self, staging: &Path, destination: &Path) -> io::Result<()> {
        self.injected_failure("final publication")?;
        match fs::symlink_metadata(destination) {
            Ok(_) => Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "migration destination appeared before publication; refusing to overwrite",
            )),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                #[cfg(test)]
                if self.fail_operations.contains("destination race") {
                    // Simulate another process creating an empty destination after the
                    // preflight check. The atomic no-replace operation must preserve it.
                    fs::create_dir(destination)?;
                }
                rename_directory_no_replace(staging, destination)
            }
            Err(error) => Err(error),
        }
    }

    fn cleanup(&self, staging: &Path) -> io::Result<()> {
        self.injected_failure("staging cleanup")?;
        fs::remove_dir_all(staging)
    }
}

/// Atomically publish a staged directory without replacing a destination that appears
/// after the caller's preflight check. On unsupported platforms fail closed.
fn rename_directory_no_replace(staging: &Path, destination: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt as _;
        let source: Vec<u16> = staging
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let target: Vec<u16> = destination
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // With no MOVEFILE_REPLACE_EXISTING flag, MoveFileExW atomically rejects an
        // existing target instead of replacing it.
        let result = unsafe {
            windows_sys::Win32::Storage::FileSystem::MoveFileExW(
                source.as_ptr(),
                target.as_ptr(),
                0,
            )
        };
        if result == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
    #[cfg(target_os = "linux")]
    {
        rustix::fs::renameat_with(
            rustix::fs::CWD,
            staging,
            rustix::fs::CWD,
            destination,
            rustix::fs::RenameFlags::NOREPLACE,
        )
        .map_err(io::Error::from)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (staging, destination);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "atomic no-replace directory publication is unsupported on this platform",
        ))
    }
}

fn migrate_dataset_with_io(
    source: &Path,
    destination: &Path,
    io_ops: &MigrationIo,
) -> io::Result<()> {
    let inspection = crate::dataset::crash_safe::inspect_dataset(source)?;
    if inspection.sample_schema_version == crate::dataset::record::LEGACY_SAMPLE_SCHEMA_VERSION {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "migration rejected: schema-1 records lack authoritatively recovered outcome event ticks and remain UNVERIFIABLE",
        ));
    }
    if inspection.sample_schema_version != crate::dataset::record::CURRENT_SAMPLE_SCHEMA_VERSION {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "migration rejected: unsupported source sample schema",
        ));
    }
    crate::dataset::crash_safe::validate_dataset(source)?;

    let source = source.canonicalize()?;
    let destination_parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let destination_parent = destination_parent.canonicalize()?;
    let destination_name = destination.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "destination must name a directory",
        )
    })?;
    let destination = destination_parent.join(destination_name);
    if source == destination || source.starts_with(&destination) || destination.starts_with(&source)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "source and destination must be distinct, non-nested directories",
        ));
    }
    match fs::symlink_metadata(&destination) {
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "migration destination already exists; refusing to overwrite",
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let mut staging = None;
    for attempt in 0..16u8 {
        let name = format!(
            ".{}.migrating-{}-{}-{}.partial",
            destination_name.to_string_lossy(),
            std::process::id(),
            stamp,
            attempt
        );
        let candidate = destination_parent.join(name);
        match io_ops.create_staging_dir(&candidate) {
            Ok(()) => {
                staging = Some(candidate);
                break;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    let staging = staging.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            "unable to reserve migration staging directory",
        )
    })?;
    let result = (|| {
        let mut entries = fs::read_dir(&source)?.collect::<io::Result<Vec<_>>>()?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let kind = entry.file_type()?;
            if !kind.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "migration source contains a non-file entry",
                ));
            }
            let bytes = fs::read(entry.path())?;
            let target = staging.join(entry.file_name());
            if entry.file_name() == "dataset-manifest-v2.txt" {
                let normalized = withhold_manifest_training_eligibility(&bytes)?;
                io_ops.write_staging_file(&target, &normalized)?;
            } else {
                io_ops.write_staging_file(&target, &bytes)?;
            }
        }
        crate::dataset::crash_safe::validate_dataset(&staging)?;
        io_ops.publish(&staging, &destination)
    })();
    if let Err(primary) = result {
        if let Err(cleanup_error) = io_ops.cleanup(&staging) {
            let leftover = staging.canonicalize().unwrap_or_else(|_| staging.clone());
            return Err(io::Error::new(
                primary.kind(),
                format!(
                    "migration failed: {primary}; staging cleanup failed: {cleanup_error}; leftover staging data: {}",
                    leftover.display()
                ),
            ));
        }
        return Err(primary);
    }
    println!(
        "Validated schema-2 dataset copied with training eligibility withheld to {}",
        destination.display()
    );
    Ok(())
}

/// Legacy manifests may claim every sample is eligible based on file contents.
/// Migration preserves the schema and chunk bytes but clears that claim and
/// recomputes the manifest digest before publishing the copy.
fn withhold_manifest_training_eligibility(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "manifest is not UTF-8"))?;
    let mut found = false;
    let mut lines = text
        .lines()
        .map(|line| {
            if line.starts_with("eligible_count=") {
                found = true;
                "eligible_count=0".to_string()
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>();
    if !found {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "manifest eligible_count is missing",
        ));
    }
    let canonical = lines
        .iter()
        .map(|line| {
            if line.starts_with("timestamp=") {
                "timestamp=".to_string()
            } else if line.starts_with("manifest_digest=") {
                format!("manifest_digest={}", "0".repeat(64))
            } else {
                line.clone()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let digest = sha2::Sha256::digest(canonical.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let mut digest_found = false;
    for line in &mut lines {
        if line.starts_with("manifest_digest=") {
            *line = format!("manifest_digest={digest}");
            digest_found = true;
        }
    }
    if !digest_found {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "manifest digest is missing",
        ));
    }
    Ok((lines.join("\n") + "\n").into_bytes())
}

/// Builds a DATASETv2 dataset from source recordings.
fn build_dataset(
    input: &Path,
    output: &Path,
    seed: u64,
    allow_leaky_split: bool,
    validate: bool,
) -> io::Result<()> {
    // Check output status first
    let status = CrashSafeOutput::check_status(output)?;
    if status != DatasetStatus::Missing {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "output path already contains dataset or partial files; refusing to overwrite",
        ));
    }

    // Load source transition-link records
    let mut transition_records = Vec::new();
    let mut outcome_events = Vec::new();

    load_source_records(input, &mut transition_records, &mut outcome_events)?;
    if transition_records.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "input must contain transition records",
        ));
    }

    // Match transitions to outcomes
    let matches = match_batch(&transition_records, &outcome_events);

    // Construct training samples
    let mut eligible = Vec::new();
    let mut rejections = Vec::new();
    for (record, match_result) in &matches {
        let sample = match match_result {
            crate::dataset::matching::MatchResult::NoMatch => {
                rejections.push(RejectionReason::MissingOutcomeEvent);
                continue;
            }
            crate::dataset::matching::MatchResult::Ambiguous { .. } => {
                rejections.push(RejectionReason::AmbiguousOutcome);
                continue;
            }
            crate::dataset::matching::MatchResult::ExactUnverified { .. } => {
                rejections.push(RejectionReason::NoVerifiedOutcome);
                continue;
            }
            crate::dataset::matching::MatchResult::Round { event }
                if !crate::dataset::record::valid_training_outcome(event) =>
            {
                rejections.push(RejectionReason::NoVerifiedOutcome);
                continue;
            }
            _ => match_result_to_sample(record, match_result),
        };
        if let Some(sample) = sample {
            let result = evaluate_eligibility(&sample);
            if result.eligible {
                eligible.push(sample);
            } else {
                rejections.push(result.rejection_reason);
            }
        } else {
            rejections.push(RejectionReason::InvalidOutcomeEventType);
        }
    }
    if eligible.len().checked_add(rejections.len()) != Some(transition_records.len()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "accepted/rejected transition accounting mismatch",
        ));
    }

    // Compute rejection counts per reason
    let mut rejection_counts = [0u64; crate::dataset::record::REJECTION_REASON_COUNT];
    for reason in &rejections {
        rejection_counts[*reason as usize] += 1;
    }

    // Split by session
    let config = SplitConfig {
        seed,
        allow_leaky_split,
        ..SplitConfig::default()
    };

    let split_result = if eligible.is_empty() {
        crate::dataset::splitter::SplitResult {
            train_samples: Vec::new(),
            validation_samples: Vec::new(),
            test_samples: Vec::new(),
            session_memberships: Vec::new(),
            config: config.clone(),
            is_leaky: allow_leaky_split,
        }
    } else {
        split_by_session(&eligible, &config)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?
    };
    if !crate::dataset::splitter::validate_no_session_leakage(&split_result) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "session split membership or sample identity is inconsistent",
        ));
    }

    // Write dataset using streaming writer
    let mut writer = DatasetWriter::new(output.to_path_buf())?;
    for sample in &split_result.train_samples {
        writer.write_sample(sample)?;
    }
    for sample in &split_result.validation_samples {
        writer.write_sample(sample)?;
    }
    for sample in &split_result.test_samples {
        writer.write_sample(sample)?;
    }

    let writer_stats = writer.finalize()?;

    // Generate chunk integrity information
    let mut chunk_integrity = Vec::new();
    for i in 0..writer_stats.total_chunks {
        let chunk_name = format!("chunk-{:04}.ds4v", i);
        let chunk_path = output.join(&chunk_name);
        if chunk_name.ends_with(".ds4v") {
            let data = fs::read(&chunk_path).map_err(|e| io::Error::other(e.to_string()))?;
            let digest = compute_chunk_sha256(&data);
            // Read chunk header to get actual record count and tick range
            let header = ChunkHeader::decode(&data[..ChunkHeader::CHUNK_HEADER_SIZE])
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
            chunk_integrity.push(ChunkIntegrity {
                file_name: chunk_name,
                record_count: header.record_count as u64,
                first_tick: header.first_tick,
                last_tick: header.last_tick,
                sha256: digest,
            });
        }
    }
    let actual_total_bytes = chunk_integrity.iter().try_fold(0u64, |total, chunk| {
        let len = fs::metadata(output.join(&chunk.file_name))?.len();
        total.checked_add(len).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "dataset byte count overflow")
        })
    })?;
    let mut writer_stats = writer_stats;
    writer_stats.total_bytes = actual_total_bytes;

    // Generate manifest
    let mut manifest = generate_manifest(
        &split_result,
        input.to_str().unwrap_or(""),
        output.to_str().unwrap_or(""),
        chunk_integrity,
        Some(&writer_stats),
    );

    manifest.eligible_count = 0;
    manifest.rejected_count = rejections.len() as u64;
    manifest.total_source_records = transition_records.len() as u64;
    manifest.rejection_reasons = rejections
        .iter()
        .fold(
            std::collections::BTreeMap::<String, u64>::new(),
            |mut m, r| {
                *m.entry(format!("{:?}", r)).or_default() += 1;
                m
            },
        )
        .into_iter()
        .collect();
    manifest.total_bytes = actual_total_bytes;
    let manifest_digest = compute_manifest_digest(&manifest);

    // Store manifest digest in manifest for serialization
    let mut manifest_with_digest = manifest.clone();
    manifest_with_digest.manifest_digest = manifest_digest;

    // Write manifest
    let manifest_text = serialize_manifest(&manifest_with_digest);
    let manifest_path = output.join("dataset-manifest-v2.txt");
    let manifest_partial = output.join("dataset-manifest-v2.txt.partial");

    {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&manifest_partial)?;
        file.write_all(manifest_text.as_bytes())?;
        file.sync_all()?;
    }

    std::fs::rename(&manifest_partial, &manifest_path)?;

    // Validate if requested
    if validate {
        crate::dataset::crash_safe::validate_dataset(output)?;
    }

    println!("Dataset construction complete:");
    println!("  Total source records: {}", transition_records.len());
    println!("  Training-authorized samples: {}", eligible.len());
    println!(
        "  Training eligibility: NOT_ESTABLISHED (independent causal evidence and data-origin policy required)"
    );
    println!("  Rejected samples: {}", rejections.len());
    for (i, count) in rejection_counts.iter().enumerate() {
        if *count > 0 {
            println!("    {:?}: {}", RejectionReason::from_u8(i as u8), count);
        }
    }
    println!("  Train samples: {}", split_result.train_samples.len());
    println!(
        "  Validation samples: {}",
        split_result.validation_samples.len()
    );
    println!("  Test samples: {}", split_result.test_samples.len());
    println!("  Total chunks: {}", writer_stats.total_chunks);
    println!("  Total bytes: {}", writer_stats.total_bytes);
    println!("  Manifest digest: {:02x?}", manifest_digest);
    if allow_leaky_split {
        println!(
            "  WARNING: Output uses experimental leaky split - not suitable for trustworthy evaluation"
        );
    }

    Ok(())
}

/// Loads source transition-link records and outcome events from input directory.
fn load_source_records(
    input: &Path,
    transition_records: &mut Vec<TransitionLinkRecord>,
    outcome_events: &mut Vec<OutcomeEvent>,
) -> io::Result<()> {
    if !input.exists() {
        return Ok(()); // Empty input is valid
    }

    if !input.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "input path is not a directory",
        ));
    }

    let mut paths = fs::read_dir(input)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?;
    paths.sort();
    let mut seen_transition_keys = HashSet::new();
    let mut seen_transition_bytes = HashSet::new();
    let mut seen_outcome_bytes = HashSet::new();

    for path in paths {
        if path.extension().is_some_and(|ext| ext == "partial")
            && path.file_stem().is_some_and(|stem| {
                matches!(
                    Path::new(stem).extension().and_then(|ext| ext.to_str()),
                    Some("transl01" | "outcomv01")
                )
            })
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("incomplete recording chunk: {}", path.display()),
            ));
        }
        if path.extension().is_some_and(|ext| ext == "transl01") {
            let max_size = ChunkHeader::CHUNK_HEADER_SIZE
                + crate::transition_link_record::MAX_RECORDS
                    * crate::transition_link_record::RECORD_SIZE;
            if fs::metadata(&path)?.len() > max_size as u64 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "transition chunk exceeds record limit",
                ));
            }
            let data = fs::read(&path).map_err(|e| io::Error::other(e.to_string()))?;
            if data.len() < ChunkHeader::CHUNK_HEADER_SIZE {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "transition chunk header truncated",
                ));
            }
            let header = crate::transition_link_record::TransitionLinkChunkHeader::decode(
                &data[..ChunkHeader::CHUNK_HEADER_SIZE],
            )?;
            if header.magic != *crate::transition_link_record::MAGIC {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "transition chunk magic mismatch",
                ));
            }
            if !matches!(header.version, 1 | 2) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unsupported transition chunk version",
                ));
            }
            if header.record_count == 0
                || header.record_count as usize > crate::transition_link_record::MAX_RECORDS
                || header.gap_before > 1
                || header.reserved != [0; 7]
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid transition chunk header fields",
                ));
            }
            let record_count = header.record_count as usize;
            let expected = ChunkHeader::CHUNK_HEADER_SIZE
                .checked_add(
                    record_count
                        .checked_mul(crate::transition_link_record::RECORD_SIZE)
                        .ok_or_else(|| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                "transition chunk size overflow",
                            )
                        })?,
                )
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "transition chunk size overflow")
                })?;
            if data.len() != expected {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "transition chunk size mismatch",
                ));
            }
            let mut ticks = Vec::with_capacity(record_count);
            let mut offset = ChunkHeader::CHUNK_HEADER_SIZE;
            for _ in 0..record_count {
                let record = TransitionLinkRecord::decode(
                    &data[offset..offset + crate::transition_link_record::RECORD_SIZE],
                    header.version,
                )?;
                let encoded = record.encode();
                let key = (
                    record.session_id,
                    record.episode_id,
                    record.round_number,
                    record.capture_tick,
                    record.player_id,
                );
                if !seen_transition_bytes.insert(encoded.to_vec())
                    || !seen_transition_keys.insert(key)
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "duplicate transition record or identity key",
                    ));
                }
                ticks.push(record.capture_tick);
                transition_records.push(record);
                offset += crate::transition_link_record::RECORD_SIZE;
            }
            let min_tick = *ticks.iter().min().expect("non-empty chunk");
            let max_tick = *ticks.iter().max().expect("non-empty chunk");
            if (header.first_tick, header.last_tick) != (min_tick, max_tick) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "transition chunk tick range mismatch",
                ));
            }
        } else if path.extension().is_some_and(|ext| ext == "outcomv01") {
            let max_size = outcome_record::OutcomeChunkHeader::CHUNK_HEADER_SIZE
                + outcome_record::MAX_RECORDS * outcome_record::RECORD_SIZE;
            if fs::metadata(&path)?.len() > max_size as u64 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "outcome chunk exceeds record limit",
                ));
            }
            let data = fs::read(&path)?;
            if data.len() < outcome_record::OutcomeChunkHeader::CHUNK_HEADER_SIZE {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "outcome chunk header truncated",
                ));
            }
            let header = outcome_record::OutcomeChunkHeader::decode(
                &data[..outcome_record::OutcomeChunkHeader::CHUNK_HEADER_SIZE],
            )?;
            let event_count = header.record_count as usize;
            let expected_len = outcome_record::OutcomeChunkHeader::CHUNK_HEADER_SIZE
                .checked_add(
                    event_count
                        .checked_mul(outcome_record::RECORD_SIZE)
                        .ok_or_else(|| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                "outcome chunk size overflow",
                            )
                        })?,
                )
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "outcome chunk size overflow")
                })?;
            if header.magic != *outcome_record::MAGIC
                || data.len() != expected_len
                || header.version != outcome_record::SCHEMA_VERSION
                || event_count == 0
                || event_count > outcome_record::MAX_RECORDS
                || header.gap_before > 1
                || header.reserved != [0; 7]
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid outcome chunk",
                ));
            }
            let (_, events) = outcome_record::decode_chunk(&data)?;
            let mut ticks = Vec::with_capacity(events.len());
            for event in events {
                if !event.is_verified()
                    || event.schema_version != outcome_record::SCHEMA_VERSION
                    || event.record_size as usize != outcome_record::RECORD_SIZE
                    || event.session_id == [0; 16]
                    || event.event_type > 6
                    || event.event_source
                        > crate::outcome_record::OutcomeEventSource::DerivedRoundEnd as u8
                    || event.wall_type > crate::outcome_record::WallType::Unknown as u8
                    || event.validity_flags & !0x07 != 0
                    || !event.death_position_x.is_finite()
                    || !event.death_position_y.is_finite()
                    || event.reserved1 != 0
                    || event.reserved2 != [0; 3]
                    || event.reserved3 != 0
                    || event.reserved4 != 0
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "invalid or unverified outcome event",
                    ));
                }
                let canonical = outcome_record::canonical_serialize_outcome_event(&event);
                if !seen_outcome_bytes.insert(canonical.to_vec()) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "duplicate outcome event",
                    ));
                }
                ticks.push(event.capture_tick);
                outcome_events.push(event);
            }
            let min_tick = *ticks.iter().min().expect("non-empty chunk");
            let max_tick = *ticks.iter().max().expect("non-empty chunk");
            if (header.read_u64(17), header.read_u64(25)) != (min_tick, max_tick) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "outcome chunk tick range mismatch",
                ));
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::record::TrainingSample;
    use crate::outcome_record::{OutcomeChunkHeader, OutcomeEventSource, OutcomeEventType};
    use sha2::Digest;
    use std::fs;
    use tempfile::TempDir;

    fn build_single_sample_dataset(input: &Path, output: &Path) {
        let mut link = TransitionLinkRecord {
            schema_version: 2,
            session_id: [4; 16],
            episode_id: 12,
            round_number: 2,
            capture_tick: 100,
            player_id: 3,
            executed_turn: 1,
            pre_action_tick: 99,
            post_action_tick: 101,
            pre_obs_digest: 111,
            post_obs_digest: 222,
            terminal: crate::transition_link_record::TransitionLinkTerminal::Terminal as u8,
            verified: 1,
            has_outcome: 1,
            ..TransitionLinkRecord::default()
        };
        let event = OutcomeEvent {
            session_id: link.session_id,
            episode_id: link.episode_id,
            round_number: link.round_number,
            capture_tick: link.capture_tick,
            player_id: link.player_id,
            event_type: OutcomeEventType::Elimination as u8,
            event_source: OutcomeEventSource::ObservedDeathCall as u8,
            validity_flags: 1,
            ..OutcomeEvent::default()
        };
        link.outcome_digest = crate::transition_link_record::digest(
            &outcome_record::canonical_serialize_outcome_event(&event),
        );
        let transition = [
            ChunkHeader::new(1, 100, 100, false).encode().as_slice(),
            link.encode().as_slice(),
        ]
        .concat();
        fs::write(input.join("transition.transl01"), transition).unwrap();
        fs::write(
            input.join("outcome.outcomv01"),
            outcome_record::encode_chunk(&OutcomeChunkHeader::new(1, 100, 100, false), &[event])
                .unwrap(),
        )
        .unwrap();
        // This is a synthetic file-format/migration fixture. It deliberately
        // does not claim that the input streams establish native causality.
        let sample = TrainingSample::from_link_record(&link, Some(&event)).unwrap();
        let mut writer = crate::dataset::writer::DatasetWriter::new(output.to_path_buf()).unwrap();
        writer.write_sample(&sample).unwrap();
        let stats = writer.finalize().unwrap();
        let chunk_name = "chunk-0000.ds4v";
        let chunk_bytes = fs::read(output.join(chunk_name)).unwrap();
        let chunk_header = ChunkHeader::decode(&chunk_bytes).unwrap();
        let session_hex = link
            .session_id
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let config = crate::dataset::splitter::SplitConfig {
            allow_leaky_split: true,
            ..Default::default()
        };
        let split = crate::dataset::splitter::SplitResult {
            train_samples: vec![sample],
            validation_samples: Vec::new(),
            test_samples: Vec::new(),
            session_memberships: vec![crate::dataset::splitter::SessionMembership {
                session_id: session_hex.clone(),
                session_hex: link.session_id,
                sample_count: 1,
                split: crate::dataset::splitter::SplitAssignment::Train,
            }],
            config,
            is_leaky: true,
        };
        let mut manifest = crate::dataset::manifest::generate_manifest(
            &split,
            input.to_str().unwrap_or(""),
            output.to_str().unwrap_or(""),
            vec![crate::dataset::manifest::ChunkIntegrity {
                file_name: chunk_name.to_string(),
                record_count: u64::from(chunk_header.record_count),
                first_tick: chunk_header.first_tick,
                last_tick: chunk_header.last_tick,
                sha256: crate::dataset::manifest::compute_chunk_sha256(&chunk_bytes),
            }],
            Some(&stats),
        );
        manifest.eligible_count = 1;
        manifest.rejected_count = 0;
        manifest.total_source_records = 1;
        manifest.total_bytes = chunk_bytes.len() as u64;
        manifest.manifest_digest = crate::dataset::manifest::compute_manifest_digest(&manifest);
        fs::write(
            output.join("dataset-manifest-v2.txt"),
            crate::dataset::manifest::serialize_manifest(&manifest),
        )
        .unwrap();
    }

    fn convert_fixture_to_schema_one(directory: &Path) {
        let chunk_path = directory.join("chunk-0000.ds4v");
        let bytes = fs::read(&chunk_path).unwrap();
        let payload_start =
            ChunkHeader::CHUNK_HEADER_SIZE + crate::dataset::serialize::FRAME_HEADER_SIZE;
        let mut legacy = bytes
            [payload_start..payload_start + crate::dataset::record::LEGACY_TRAINING_SAMPLE_SIZE]
            .to_vec();
        legacy[4..8].copy_from_slice(
            &(crate::dataset::record::LEGACY_TRAINING_SAMPLE_SIZE as u32).to_le_bytes(),
        );
        legacy[120..152].fill(0);
        let mut hasher = sha2::Sha256::new();
        hasher.update(crate::dataset::record::LINK_DIGEST_DOMAIN_TAG);
        hasher.update(&legacy);
        legacy[120..152].copy_from_slice(&hasher.finalize());
        let mut chunk = bytes[..ChunkHeader::CHUNK_HEADER_SIZE].to_vec();
        chunk.extend_from_slice(
            &crate::dataset::serialize::FrameHeader::new(0, legacy.len() as u32).encode(),
        );
        chunk.extend_from_slice(&legacy);
        fs::write(&chunk_path, &chunk).unwrap();

        let manifest_path = directory.join("dataset-manifest-v2.txt");
        let original = fs::read_to_string(&manifest_path).unwrap();
        let chunk_hash = crate::dataset::manifest::compute_chunk_sha256(&chunk)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let mut updated = original
            .lines()
            .map(|line| {
                if line.starts_with("sample_schema_version=") {
                    "sample_schema_version=1".to_string()
                } else if line.starts_with("total_bytes=") {
                    format!("total_bytes={}", chunk.len())
                } else if line.starts_with("chunk:") {
                    let mut parts = line.split(':').map(str::to_owned).collect::<Vec<_>>();
                    *parts.last_mut().unwrap() = chunk_hash.clone();
                    parts.join(":")
                } else {
                    line.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let canonical = updated
            .lines()
            .map(|line| {
                if line.starts_with("timestamp=") {
                    "timestamp=".to_string()
                } else if line.starts_with("manifest_digest=") {
                    format!("manifest_digest={}", "0".repeat(64))
                } else {
                    line.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let digest = sha2::Sha256::digest(canonical.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        updated = updated
            .lines()
            .map(|line| {
                if line.starts_with("manifest_digest=") {
                    format!("manifest_digest={digest}")
                } else {
                    line.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        fs::write(manifest_path, updated).unwrap();
    }

    fn refresh_single_chunk_manifest(directory: &Path) {
        let chunk_path = directory.join("chunk-0000.ds4v");
        let chunk_hash =
            crate::dataset::manifest::compute_chunk_sha256(&fs::read(&chunk_path).unwrap())
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
        let manifest_path = directory.join("dataset-manifest-v2.txt");
        let mut lines = fs::read_to_string(&manifest_path)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        for line in &mut lines {
            if line.starts_with("chunk:chunk-0000.ds4v:") {
                let mut fields = line.split(':').map(str::to_owned).collect::<Vec<_>>();
                fields[5] = chunk_hash.clone();
                *line = fields.join(":");
            }
        }
        let canonical = lines
            .iter()
            .map(|line| {
                if line.starts_with("timestamp=") {
                    "timestamp=".to_string()
                } else if line.starts_with("manifest_digest=") {
                    format!("manifest_digest={}", "0".repeat(64))
                } else {
                    line.clone()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let digest = sha2::Sha256::digest(canonical.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        for line in &mut lines {
            if line.starts_with("manifest_digest=") {
                *line = format!("manifest_digest={digest}");
            }
        }
        fs::write(manifest_path, lines.join("\n") + "\n").unwrap();
    }

    #[test]
    fn parse_args_build() {
        let args = vec![
            "build".to_string(),
            "/input".to_string(),
            "/output".to_string(),
        ];
        let cmd = parse_args(&args).unwrap();
        match cmd {
            DatasetCommand::Build { input, output, .. } => {
                assert_eq!(input, PathBuf::from("/input"));
                assert_eq!(output, PathBuf::from("/output"));
            }
            _ => panic!("expected build command"),
        }
    }

    #[test]
    fn parse_json_validation_requires_explicit_positive_coverage_threshold() {
        let args = [
            "validate",
            "dataset",
            "--json",
            "--min-class-samples",
            "120",
        ]
        .map(str::to_string);
        assert_eq!(
            parse_args(&args).unwrap(),
            DatasetCommand::ValidateJson {
                directory: PathBuf::from("dataset"),
                min_class_samples: 120,
            }
        );
        for bad in ["0", "-1", "n/a"] {
            let mut bad_args = args.clone();
            bad_args[4] = bad.to_string();
            assert!(parse_args(&bad_args).is_err());
        }
        assert!(
            parse_args(&["validate", "dataset", "--min-class-samples", "3"].map(str::to_string))
                .is_err()
        );
    }

    #[test]
    fn parse_args_build_with_options() {
        let args = vec![
            "build".to_string(),
            "/input".to_string(),
            "/output".to_string(),
            "--seed".to_string(),
            "42".to_string(),
            "--allow-leaky-split".to_string(),
            "--validate".to_string(),
        ];
        let cmd = parse_args(&args).unwrap();
        let DatasetCommand::Build {
            seed,
            allow_leaky_split,
            validate,
            ..
        } = cmd
        else {
            panic!("expected build command");
        };
        assert_eq!(seed, 42);
        assert!(allow_leaky_split);
        assert!(validate);
    }

    #[test]
    fn parse_args_validate_existing_dataset() {
        let args = vec!["validate".to_string(), "existing-dataset".to_string()];
        assert_eq!(
            parse_args(&args).unwrap(),
            DatasetCommand::Validate {
                directory: PathBuf::from("existing-dataset")
            }
        );
        assert!(parse_args(&["validate".to_string()]).is_err());
    }

    #[test]
    fn parse_args_inspect_and_migrate() {
        assert_eq!(
            parse_args(&["inspect".into(), "data".into()]).unwrap(),
            DatasetCommand::Inspect {
                directory: PathBuf::from("data")
            }
        );
        assert_eq!(
            parse_args(&["migrate".into(), "source".into(), "destination".into()]).unwrap(),
            DatasetCommand::Migrate {
                source: PathBuf::from("source"),
                destination: PathBuf::from("destination")
            }
        );
        assert!(parse_args(&["migrate".into(), "source".into()]).is_err());
    }

    #[test]
    fn inspect_command_reports_current_schema_records() {
        let input = TempDir::new().unwrap();
        let output = TempDir::new().unwrap();
        build_single_sample_dataset(input.path(), output.path());
        let result = crate::dataset::crash_safe::inspect_dataset(output.path()).unwrap();
        assert_eq!(result.sample_schema_version, 2);
        assert_eq!(result.samples.len(), 1);
        assert_eq!(
            result.samples[0].verification,
            crate::dataset::record::VerificationState::Verified
        );
        execute_command(&DatasetCommand::Inspect {
            directory: output.path().to_path_buf(),
        })
        .unwrap();
    }

    #[test]
    fn migrate_copies_valid_current_dataset_without_changing_source() {
        let input = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();
        let source = root.path().join("source");
        fs::create_dir(&source).unwrap();
        build_single_sample_dataset(input.path(), &source);
        let before = fs::read(source.join("chunk-0000.ds4v")).unwrap();
        let before_manifest = fs::read(source.join("dataset-manifest-v2.txt")).unwrap();
        let destination = root.path().join("destination");
        migrate_dataset(&source, &destination).unwrap();
        assert_eq!(fs::read(source.join("chunk-0000.ds4v")).unwrap(), before);
        assert_eq!(
            fs::read(source.join("dataset-manifest-v2.txt")).unwrap(),
            before_manifest
        );
        assert_eq!(
            fs::read(destination.join("chunk-0000.ds4v")).unwrap(),
            fs::read(source.join("chunk-0000.ds4v")).unwrap()
        );
        let migrated_manifest =
            fs::read_to_string(destination.join("dataset-manifest-v2.txt")).unwrap();
        assert!(migrated_manifest.contains("eligible_count=0\n"));
        crate::dataset::crash_safe::validate_dataset(&destination).unwrap();
    }

    #[test]
    fn migrate_rejects_legacy_without_source_mutation_or_partial_output() {
        let input = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();
        let source = root.path().join("legacy");
        fs::create_dir(&source).unwrap();
        build_single_sample_dataset(input.path(), &source);
        convert_fixture_to_schema_one(&source);
        let before_chunk = fs::read(source.join("chunk-0000.ds4v")).unwrap();
        let before_manifest = fs::read(source.join("dataset-manifest-v2.txt")).unwrap();
        let destination = root.path().join("legacy-copy");
        let error = migrate_dataset(&source, &destination).unwrap_err();
        assert!(error.to_string().contains("event ticks"));
        assert!(!destination.exists());
        assert_eq!(
            fs::read(source.join("chunk-0000.ds4v")).unwrap(),
            before_chunk
        );
        assert_eq!(
            fs::read(source.join("dataset-manifest-v2.txt")).unwrap(),
            before_manifest
        );
        assert!(!fs::read_dir(root.path()).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains("migrating")
        }));
    }

    #[test]
    fn migrate_refuses_existing_destination_without_modification() {
        let input = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();
        let source = root.path().join("source");
        let destination = root.path().join("destination");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("owner-data.txt"), b"keep").unwrap();
        build_single_sample_dataset(input.path(), &source);
        let error = migrate_dataset(&source, &destination).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(
            fs::read(destination.join("owner-data.txt")).unwrap(),
            b"keep"
        );
    }

    #[test]
    fn migrate_rejects_decodable_invalid_sample_before_staging() {
        let input = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();
        let source = root.path().join("source");
        let destination = root.path().join("destination");
        fs::create_dir(&source).unwrap();
        build_single_sample_dataset(input.path(), &source);

        let chunk_path = source.join("chunk-0000.ds4v");
        let mut chunk = fs::read(&chunk_path).unwrap();
        let payload_start =
            ChunkHeader::CHUNK_HEADER_SIZE + crate::dataset::serialize::FRAME_HEADER_SIZE;
        let payload_end = payload_start + crate::dataset::record::TRAINING_SAMPLE_SIZE;
        let mut sample =
            TrainingSample::canonical_deserialize(&chunk[payload_start..payload_end]).unwrap();
        sample.outcome_capture_tick = sample.outcome_capture_tick.wrapping_add(1);
        sample.link_digest = TrainingSample::compute_link_digest(&sample);
        chunk[payload_start..payload_end].copy_from_slice(&sample.canonical_serialize());
        fs::write(&chunk_path, chunk).unwrap();
        refresh_single_chunk_manifest(&source);

        let inspection = crate::dataset::crash_safe::inspect_dataset(&source).unwrap();
        assert_eq!(
            inspection.samples[0].verification,
            crate::dataset::record::VerificationState::Invalid
        );
        let source_chunk_before = fs::read(&chunk_path).unwrap();
        let source_manifest_before = fs::read(source.join("dataset-manifest-v2.txt")).unwrap();
        let error = migrate_dataset(&source, &destination).unwrap_err();
        assert!(error.to_string().contains("outcome"));
        assert!(!destination.exists());
        assert_eq!(fs::read(&chunk_path).unwrap(), source_chunk_before);
        assert_eq!(
            fs::read(source.join("dataset-manifest-v2.txt")).unwrap(),
            source_manifest_before
        );
        assert!(!fs::read_dir(&root).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains("migrating")
        }));
    }

    fn assert_injected_migration_failure_cleans_staging(operation: &'static str) {
        let input = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();
        let source = root.path().join("source");
        let destination = root.path().join("destination");
        fs::create_dir(&source).unwrap();
        build_single_sample_dataset(input.path(), &source);
        let source_chunk_before = fs::read(source.join("chunk-0000.ds4v")).unwrap();
        let source_manifest_before = fs::read(source.join("dataset-manifest-v2.txt")).unwrap();

        let error = migrate_dataset_with_io(
            &source,
            &destination,
            &MigrationIo::with_failures(&[operation]),
        )
        .unwrap_err();
        assert!(error.to_string().contains(operation), "{error}");
        assert!(!destination.exists());
        assert!(!fs::read_dir(root.path()).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains("migrating")
        }));
        assert_eq!(
            fs::read(source.join("chunk-0000.ds4v")).unwrap(),
            source_chunk_before
        );
        assert_eq!(
            fs::read(source.join("dataset-manifest-v2.txt")).unwrap(),
            source_manifest_before
        );
    }

    #[test]
    fn migration_staging_creation_failure_does_not_publish_or_leave_staging() {
        assert_injected_migration_failure_cleans_staging("staging creation");
    }

    #[test]
    fn migration_file_write_failure_cleans_partial_staging() {
        assert_injected_migration_failure_cleans_staging("file write");
    }

    #[test]
    fn migration_flush_failure_cleans_staging() {
        assert_injected_migration_failure_cleans_staging("flush");
    }

    #[test]
    fn migration_synchronization_failure_cleans_staging() {
        assert_injected_migration_failure_cleans_staging("synchronization");
    }

    #[test]
    fn migration_publication_race_does_not_replace_new_empty_destination() {
        let input = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();
        let source = root.path().join("source");
        let destination = root.path().join("destination");
        fs::create_dir(&source).unwrap();
        build_single_sample_dataset(input.path(), &source);
        let source_chunk = fs::read(source.join("chunk-0000.ds4v")).unwrap();

        let error = migrate_dataset_with_io(
            &source,
            &destination,
            &MigrationIo::with_failures(&["destination race"]),
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert!(destination.is_dir());
        assert!(fs::read_dir(&destination).unwrap().next().is_none());
        assert_eq!(
            fs::read(source.join("chunk-0000.ds4v")).unwrap(),
            source_chunk
        );
        assert!(!fs::read_dir(root.path()).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains("migrating")
        }));
    }

    #[test]
    fn migration_publication_failure_cleans_staging() {
        assert_injected_migration_failure_cleans_staging("final publication");
    }

    #[test]
    fn migration_reports_exact_leftover_path_when_cleanup_fails() {
        let input = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();
        let source = root.path().join("source");
        let destination = root.path().join("destination");
        fs::create_dir(&source).unwrap();
        build_single_sample_dataset(input.path(), &source);

        let error = migrate_dataset_with_io(
            &source,
            &destination,
            &MigrationIo::with_failures(&["file write", "staging cleanup"]),
        )
        .unwrap_err();
        let message = error.to_string();
        assert!(message.contains("injected migration file write failure"));
        assert!(message.contains("staging cleanup failed"));
        let leftover_text = message
            .split_once("leftover staging data: ")
            .expect("cleanup error must report the staging path")
            .1;
        let leftover = PathBuf::from(leftover_text);
        assert!(leftover.is_absolute());
        assert!(leftover.exists());
        assert!(!destination.exists());
        assert!(fs::read_dir(&leftover).unwrap().next().is_some());
    }

    #[test]
    fn parse_args_unknown_command() {
        let args = vec!["dataset".to_string(), "unknown".to_string()];
        let result = parse_args(&args);
        assert!(result.is_err());
    }

    #[test]
    fn build_dataset_creates_output() {
        let input = TempDir::new().unwrap();
        let output = TempDir::new().unwrap();

        // Write a valid chunk to input
        let header = ChunkHeader::new(1, 100, 200, false);
        let chunk_bytes = header.encode();
        fs::write(input.path().join("chunk-0000.transl01"), chunk_bytes).unwrap();

        let result = build_dataset(input.path(), output.path(), 24229, false, false);
        assert!(result.is_err());
    }

    #[test]
    fn transitions_with_outcome_digests_but_no_causal_references_are_rejected() {
        let input = TempDir::new().unwrap();
        let output = TempDir::new().unwrap();
        for i in 0..3u8 {
            let mut link = TransitionLinkRecord {
                schema_version: 2,
                session_id: [i + 1; 16],
                episode_id: 42,
                round_number: 7,
                capture_tick: 1000,
                player_id: 3,
                executed_turn: 1,
                pre_action_tick: 999,
                post_action_tick: 1001,
                pre_obs_digest: 11,
                post_obs_digest: 12,
                outcome_digest: 13,
                terminal: crate::transition_link_record::TransitionLinkTerminal::Terminal as u8,
                truncated: 0,
                verified: 1,
                has_outcome: 1,
                ..TransitionLinkRecord::default()
            };
            let event = OutcomeEvent {
                session_id: [i + 1; 16],
                episode_id: 42,
                round_number: 7,
                capture_tick: 1000,
                player_id: 3,
                event_type: OutcomeEventType::Elimination as u8,
                event_source: OutcomeEventSource::ObservedDeathCall as u8,
                opponent_id: 77 + i as u32,
                opponent_team_id: 8,
                killer_team_id: 9,
                death_position_x: 12.5 + i as f32,
                death_position_y: 4.25,
                wall_type: crate::outcome_record::WallType::Enemy as u8,
                validity_flags: 7,
                ..OutcomeEvent::default()
            };
            link.outcome_digest = crate::transition_link_record::digest(
                &outcome_record::canonical_serialize_outcome_event(&event),
            );
            let mut bytes = ChunkHeader::new(1, 1000, 1000, false).encode().to_vec();
            bytes.extend_from_slice(&link.encode());
            fs::write(input.path().join(format!("t{i}.transl01")), bytes).unwrap();
            let ob = outcome_record::encode_chunk(
                &OutcomeChunkHeader::new(1, 1000, 1000, false),
                &[event],
            )
            .unwrap();
            fs::write(input.path().join(format!("o{i}.outcomv01")), ob).unwrap();
        }
        build_dataset(input.path(), output.path(), 24229, false, true).unwrap();
        crate::dataset::crash_safe::validate_dataset(output.path()).unwrap();
        let manifest = fs::read_to_string(output.path().join("dataset-manifest-v2.txt")).unwrap();
        assert!(manifest.contains("eligible_count=0\n"));
        assert!(manifest.contains("rejected_count=3\n"));
        assert!(manifest.contains("total_source_records=3\n"));
        assert!(manifest.contains("rejection_reasons=MissingOutcomeEvent:3,\n"));
        assert!(manifest.contains("total_chunks=0\n"));
        assert!(!output.path().join("chunk-0000.ds4v").exists());
    }

    #[test]
    fn missing_outcome_is_rejected_and_manifest_counts_reconcile() {
        let input = TempDir::new().unwrap();
        let output = TempDir::new().unwrap();
        let link = TransitionLinkRecord {
            schema_version: 2,
            session_id: [9; 16],
            episode_id: 42,
            round_number: 7,
            capture_tick: 1000,
            player_id: 3,
            executed_turn: 1,
            pre_action_tick: 999,
            post_action_tick: 1001,
            pre_obs_digest: 11,
            post_obs_digest: 12,
            verified: 1,
            has_outcome: 1,
            ..TransitionLinkRecord::default()
        };
        let mut bytes = ChunkHeader::new(1, 1000, 1000, false).encode().to_vec();
        bytes.extend_from_slice(&link.encode());
        fs::write(input.path().join("t.transl01"), bytes).unwrap();

        build_dataset(input.path(), output.path(), 42, false, true).unwrap();
        let manifest = fs::read_to_string(output.path().join("dataset-manifest-v2.txt")).unwrap();
        assert!(manifest.contains("eligible_count=0\n"));
        assert!(manifest.contains("rejected_count=1\n"));
        assert!(manifest.contains("total_source_records=1\n"));
        assert!(manifest.contains("rejection_reasons=MissingOutcomeEvent:1,\n"));
        assert!(manifest.contains("total_chunks=0\n"));
        crate::dataset::crash_safe::validate_dataset(output.path()).unwrap();
    }

    #[test]
    fn apparently_matching_events_are_rejected_without_causal_references() {
        let input = TempDir::new().unwrap();
        let output = TempDir::new().unwrap();
        let mut link = TransitionLinkRecord {
            schema_version: 2,
            session_id: [4; 16],
            episode_id: 42,
            round_number: 7,
            capture_tick: 1000,
            player_id: 3,
            executed_turn: 1,
            pre_action_tick: 999,
            post_action_tick: 1001,
            pre_obs_digest: 11,
            post_obs_digest: 12,
            verified: 1,
            has_outcome: 1,
            ..TransitionLinkRecord::default()
        };
        let mut events = Vec::new();
        for opponent in [10, 11] {
            let event = OutcomeEvent {
                session_id: link.session_id,
                episode_id: link.episode_id,
                round_number: link.round_number,
                capture_tick: link.capture_tick,
                player_id: link.player_id,
                event_type: OutcomeEventType::Elimination as u8,
                event_source: OutcomeEventSource::ObservedDeathCall as u8,
                opponent_id: opponent,
                validity_flags: 1,
                ..OutcomeEvent::default()
            };
            events.push(event);
        }
        let mut digest_events = events.clone();
        digest_events.sort_by(|a, b| {
            a.read_u8(48)
                .cmp(&b.read_u8(48))
                .then(a.read_u64(36).cmp(&b.read_u64(36)))
                .then(a.read_u32(44).cmp(&b.read_u32(44)))
                .then(a.read_u32(50).cmp(&b.read_u32(50)))
        });
        let mut digest_bytes = Vec::new();
        digest_bytes.extend_from_slice(b"TRANSLIN");
        digest_bytes.push(1);
        digest_bytes.extend_from_slice(&(digest_events.len() as u16).to_be_bytes());
        for event in &digest_events {
            digest_bytes
                .extend_from_slice(&outcome_record::canonical_serialize_outcome_event(event));
        }
        link.outcome_digest = crate::transition_link_record::digest(&digest_bytes);
        let transition = ChunkHeader::new(1, 1000, 1000, false)
            .encode()
            .into_iter()
            .chain(link.encode())
            .collect::<Vec<_>>();
        fs::write(input.path().join("t.transl01"), transition).unwrap();
        let outcome =
            outcome_record::encode_chunk(&OutcomeChunkHeader::new(2, 1000, 1000, false), &events)
                .unwrap();
        fs::write(input.path().join("o.outcomv01"), outcome).unwrap();

        build_dataset(input.path(), output.path(), 42, false, true).unwrap();
        let manifest = fs::read_to_string(output.path().join("dataset-manifest-v2.txt")).unwrap();
        assert!(manifest.contains("eligible_count=0\n"));
        assert!(manifest.contains("rejected_count=1\n"));
        assert!(manifest.contains("rejection_reasons=MissingOutcomeEvent:1,\n"));
        crate::dataset::crash_safe::validate_dataset(output.path()).unwrap();
    }

    #[test]
    fn duplicate_and_truncated_outcome_chunks_are_rejected() {
        let input = TempDir::new().unwrap();
        let event = OutcomeEvent {
            session_id: [1; 16],
            episode_id: 1,
            round_number: 1,
            capture_tick: 1,
            player_id: 1,
            event_type: OutcomeEventType::Elimination as u8,
            event_source: OutcomeEventSource::ObservedDeathCall as u8,
            validity_flags: 1,
            ..OutcomeEvent::default()
        };
        let duplicate =
            outcome_record::encode_chunk(&OutcomeChunkHeader::new(2, 1, 1, false), &[event, event])
                .unwrap();
        let duplicate_path = input.path().join("duplicate.outcomv01");
        fs::write(&duplicate_path, duplicate).unwrap();
        assert!(load_source_records(input.path(), &mut Vec::new(), &mut Vec::new()).is_err());

        fs::remove_file(&duplicate_path).unwrap();
        fs::write(input.path().join("truncated.outcomv01"), [0u8; 12]).unwrap();
        assert!(load_source_records(input.path(), &mut Vec::new(), &mut Vec::new()).is_err());
    }

    #[test]
    fn build_dataset_prevents_overwrite() {
        let input = TempDir::new().unwrap();
        let output = TempDir::new().unwrap();

        // Pre-create a valid dataset at output
        let header = ChunkHeader::new(1, 100, 200, false);
        let chunk_bytes = header.encode();
        fs::write(output.path().join("chunk-0000.ds4v"), chunk_bytes).unwrap();

        let result = build_dataset(input.path(), output.path(), 24229, false, false);
        assert!(result.is_err());
    }
}
