use retrocycles_arena_bridge::dataset::chunk::ChunkHeader;
use retrocycles_arena_bridge::dataset::record::TrainingSample;
use retrocycles_arena_bridge::outcome_record::{
    self, OutcomeChunkHeader, OutcomeEvent, OutcomeEventSource, OutcomeEventType,
};
use retrocycles_arena_bridge::transition_link_record::{
    TransitionLinkRecord, TransitionLinkTerminal,
};
use sha2::{Digest, Sha256};
use std::fs;
use std::process::Command;

#[test]
fn command_help_and_failure_exit_codes() {
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_dataset"))
            .args(args)
            .output()
            .unwrap()
    };
    let help = run(&["--help"]);
    assert_eq!(help.status.code(), Some(0));
    for command in ["build", "inspect", "validate", "migrate"] {
        let help = run(&[command, "--help"]);
        assert_eq!(help.status.code(), Some(0));
        assert!(String::from_utf8_lossy(&help.stdout).contains(&format!("dataset {command}")));
        let missing = run(&[command]);
        assert_eq!(missing.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&missing.stderr).contains("usage"));
    }
    for args in [
        &["unknown", "path"][..],
        &["build", "path", "--validate"][..],
        &["inspect", "path", "--json"][..],
        &["validate", "path", "--json", "--min-class-samples", "0"][..],
    ] {
        assert_eq!(run(args).status.code(), Some(2));
    }
    let empty = tempfile::tempdir().unwrap();
    let path = empty.path().to_str().unwrap();
    assert_eq!(run(&["inspect", path]).status.code(), Some(2));
    let validation = run(&["validate", path, "--json"]);
    assert_eq!(validation.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&validation.stdout).contains("\"counts_complete\":false"));
    assert_eq!(fs::read_dir(path).unwrap().count(), 0);
}

fn validate_cli(directory: &std::path::Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_dataset"))
        .args(["validate", directory.to_str().unwrap()])
        .output()
        .unwrap()
}

fn validate_json_cli(directory: &std::path::Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_dataset"))
        .args(["validate", directory.to_str().unwrap(), "--json"])
        .output()
        .unwrap()
}

fn inspect_cli(directory: &std::path::Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_dataset"))
        .args(["inspect", directory.to_str().unwrap()])
        .output()
        .unwrap()
}

fn write_synthetic_verified_dataset(directory: &std::path::Path, count: u8) -> Vec<TrainingSample> {
    use retrocycles_arena_bridge::dataset::{
        manifest::{
            ChunkIntegrity, compute_chunk_sha256, compute_manifest_digest, generate_manifest,
            serialize_manifest,
        },
        splitter::{SessionMembership, SplitAssignment, SplitConfig, SplitResult},
        writer::DatasetWriter,
    };

    let mut samples = Vec::new();
    for index in 0..count {
        let mut link = TransitionLinkRecord {
            schema_version: 2,
            session_id: [index + 1; 16],
            episode_id: 15,
            round_number: 2,
            capture_tick: 500 + u64::from(index),
            player_id: 4,
            executed_turn: 1,
            pre_action_tick: 499 + u64::from(index),
            post_action_tick: 501 + u64::from(index),
            pre_obs_digest: 10,
            post_obs_digest: 11,
            terminal: TransitionLinkTerminal::Terminal as u8,
            verified: 1,
            has_outcome: 1,
            ..TransitionLinkRecord::default()
        };
        let event = OutcomeEvent {
            session_id: link.session_id,
            episode_id: link.episode_id,
            round_number: link.round_number,
            capture_tick: link.capture_tick + 7000,
            player_id: link.player_id,
            event_type: OutcomeEventType::RoundWon as u8,
            event_source: OutcomeEventSource::ObservedDeathCall as u8,
            opponent_id: 20 + u32::from(index),
            death_position_x: 12.0 + f32::from(index),
            validity_flags: 0x01,
            ..OutcomeEvent::default()
        };
        link.outcome_digest = retrocycles_arena_bridge::transition_link_record::digest(
            &outcome_record::canonical_serialize_outcome_event(&event),
        );
        samples.push(TrainingSample::from_link_record(&link, Some(&event)).unwrap());
    }

    let mut writer = DatasetWriter::new(directory.to_path_buf()).unwrap();
    for sample in &samples {
        writer.write_sample(sample).unwrap();
    }
    let stats = writer.finalize().unwrap();
    let chunks = (0..stats.total_chunks)
        .map(|index| {
            let file_name = format!("chunk-{index:04}.ds4v");
            let bytes = fs::read(directory.join(&file_name)).unwrap();
            let header = ChunkHeader::decode(&bytes[..ChunkHeader::CHUNK_HEADER_SIZE]).unwrap();
            ChunkIntegrity {
                file_name,
                record_count: u64::from(header.record_count),
                first_tick: header.first_tick,
                last_tick: header.last_tick,
                sha256: compute_chunk_sha256(&bytes),
            }
        })
        .collect();
    let split = SplitResult {
        train_samples: samples.clone(),
        validation_samples: Vec::new(),
        test_samples: Vec::new(),
        session_memberships: samples
            .iter()
            .map(|sample| SessionMembership {
                session_id: sample
                    .session_id
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect(),
                session_hex: sample.session_id,
                sample_count: 1,
                split: SplitAssignment::Train,
            })
            .collect(),
        config: SplitConfig::default(),
        is_leaky: false,
    };
    let mut manifest = generate_manifest(
        &split,
        "synthetic-test",
        "synthetic-test",
        chunks,
        Some(&stats),
    );
    manifest.eligible_count = 0;
    manifest.rejected_count = 0;
    manifest.total_source_records = u64::from(count);
    manifest.total_bytes = fs::read_dir(directory)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "ds4v"))
        .map(|entry| entry.metadata().unwrap().len())
        .sum();
    manifest.manifest_digest = compute_manifest_digest(&manifest);
    fs::write(
        directory.join("dataset-manifest-v2.txt"),
        serialize_manifest(&manifest),
    )
    .unwrap();
    samples
}

fn refresh_chunk_and_manifest(output: &std::path::Path, chunk: &[u8]) {
    fs::write(output.join("chunk-0000.ds4v"), chunk).unwrap();
    let chunk_hash = Sha256::digest(chunk)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let manifest_path = output.join("dataset-manifest-v2.txt");
    let manifest = fs::read_to_string(&manifest_path).unwrap();
    let mut lines: Vec<String> = manifest.lines().map(str::to_owned).collect();
    for line in &mut lines {
        if line.starts_with("chunk:") {
            let mut fields: Vec<&str> = line.split(':').collect();
            *fields.last_mut().unwrap() = &chunk_hash;
            *line = fields.join(":");
        }
    }
    let mut canonical = lines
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
        .join("\n");
    canonical.push('\n');
    let digest = Sha256::digest(canonical.as_bytes())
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

fn convert_temporary_fixture_to_legacy(output: &std::path::Path) {
    let chunk_path = output.join("chunk-0000.ds4v");
    let original = fs::read(&chunk_path).unwrap();
    let chunk_header = &original[..ChunkHeader::CHUNK_HEADER_SIZE];
    let header = ChunkHeader::decode(chunk_header).unwrap();
    let mut converted = chunk_header.to_vec();
    let mut offset = ChunkHeader::CHUNK_HEADER_SIZE;
    for _ in 0..header.record_count {
        let frame = retrocycles_arena_bridge::dataset::serialize::FrameHeader::decode(
            &original[offset..offset + 16],
        )
        .unwrap();
        let payload_start = offset + 16;
        let payload_end = payload_start + frame.payload_len as usize;
        let mut sample = original[payload_start..payload_start + 156].to_vec();
        sample[4..8].copy_from_slice(&156u32.to_le_bytes());
        sample[120..152].fill(0);
        let mut link_hasher = Sha256::new();
        link_hasher.update(b"retrocycles-dataset-link-v1");
        link_hasher.update(&sample);
        sample[120..152].copy_from_slice(&link_hasher.finalize());
        converted.extend_from_slice(
            &retrocycles_arena_bridge::dataset::serialize::FrameHeader::new(0, 156).encode(),
        );
        converted.extend_from_slice(&sample);
        offset = payload_end;
    }
    fs::write(&chunk_path, &converted).unwrap();

    let chunk_hash = Sha256::digest(&converted)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let manifest_path = output.join("dataset-manifest-v2.txt");
    let mut lines = fs::read_to_string(&manifest_path)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .map(|line| {
            if line.starts_with("sample_schema_version=") {
                "sample_schema_version=1".to_string()
            } else if line.starts_with("total_bytes=") {
                format!("total_bytes={}", converted.len())
            } else if line.starts_with("chunk:") {
                let mut fields: Vec<&str> = line.split(':').collect();
                *fields.last_mut().unwrap() = &chunk_hash;
                fields.join(":")
            } else {
                line
            }
        })
        .collect::<Vec<_>>();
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
    let manifest_hash = Sha256::digest(canonical.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    for line in &mut lines {
        if line.starts_with("manifest_digest=") {
            *line = format!("manifest_digest={manifest_hash}");
        }
    }
    fs::write(manifest_path, lines.join("\n") + "\n").unwrap();
}

#[test]
fn dataset_binary_builds_and_independently_validates_cli_output() {
    let input = tempfile::tempdir().unwrap();
    let built = tempfile::tempdir().unwrap();
    let output = tempfile::Builder::new()
        .prefix("dataset with spaces ")
        .tempdir()
        .unwrap();

    for index in 0..3u8 {
        let mut transition = TransitionLinkRecord::default();
        transition.schema_version = 2;
        transition.session_id = [index + 1; 16];
        transition.episode_id = 15;
        transition.round_number = 2;
        transition.capture_tick = 500 + u64::from(index);
        transition.player_id = 4;
        transition.executed_turn = 1;
        transition.pre_action_tick = transition.capture_tick - 1;
        transition.post_action_tick = transition.capture_tick + 1;
        transition.pre_obs_digest = 10;
        transition.post_obs_digest = 11;
        transition.terminal = TransitionLinkTerminal::Terminal as u8;
        transition.verified = 1;
        transition.has_outcome = 1;
        let tick = transition.capture_tick;
        let mut event = OutcomeEvent::default();
        event.session_id = transition.session_id;
        event.episode_id = transition.episode_id;
        event.round_number = transition.round_number;
        event.capture_tick = tick + 7000;
        event.player_id = transition.player_id;
        event.event_type = OutcomeEventType::RoundWon as u8;
        event.event_source = OutcomeEventSource::ObservedDeathCall as u8;
        event.opponent_id = 20 + u32::from(index);
        event.death_position_x = 12.0 + f32::from(index);
        event.validity_flags = 0x01;
        transition.outcome_digest = retrocycles_arena_bridge::transition_link_record::digest(
            &outcome_record::canonical_serialize_outcome_event(&event),
        );
        let mut transition_bytes = ChunkHeader::new(1, tick, tick, false).encode().to_vec();
        transition_bytes.extend_from_slice(&transition.encode());
        fs::write(
            input.path().join(format!("transition-{index}.transl01")),
            transition_bytes,
        )
        .unwrap();
        let chunk = outcome_record::encode_chunk(
            &OutcomeChunkHeader::new(1, event.capture_tick, event.capture_tick, false),
            &[event],
        )
        .unwrap();
        fs::write(
            input.path().join(format!("outcome-{index}.outcomv01")),
            chunk,
        )
        .unwrap();
    }

    let result = Command::new(env!("CARGO_BIN_EXE_dataset"))
        .args([
            "build",
            input.path().to_str().unwrap(),
            built.path().to_str().unwrap(),
            "--validate",
        ])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let built_manifest = fs::read_to_string(built.path().join("dataset-manifest-v2.txt")).unwrap();
    assert!(built_manifest.contains("eligible_count=0\n"));
    assert!(built_manifest.contains("rejected_count=3\n"));
    assert!(built_manifest.contains("rejection_reasons=MissingOutcomeEvent:3,\n"));
    assert!(!built.path().join("chunk-0000.ds4v").exists());

    // The following file-validation/CLI checks use an explicitly synthetic
    // validated fixture. The production build above must reject these source
    // records because tick/round/digest overlap is not a causal reference.
    let samples = write_synthetic_verified_dataset(output.path(), 3);
    let first_sample = samples[0];
    let written_chunk = fs::read(output.path().join("chunk-0000.ds4v")).unwrap();
    let large = tempfile::tempdir().unwrap();
    verify_large_dataset(large.path(), first_sample);
    let manifest = fs::read_to_string(output.path().join("dataset-manifest-v2.txt")).unwrap();
    assert!(manifest.contains("eligible_count=0\n"));
    assert!(manifest.contains("rejected_count=0\n"));
    assert!(manifest.contains("total_source_records=3\n"));
    assert!(validate_cli(output.path()).status.success());
    let report = validate_json_cli(output.path());
    assert!(
        report.status.success(),
        "{}",
        String::from_utf8_lossy(&report.stderr)
    );
    let json = String::from_utf8_lossy(&report.stdout);
    println!("STEP8D_SYNTHETIC_CLI_JSON={}", json.trim());
    assert!(json.starts_with("{\"report_version\":1,"));
    assert!(json.contains("\"status\":\"VALID\""));
    assert!(json.contains("\"sample_schema_version\":2"));
    assert!(json.contains("\"verified\":3"));
    assert!(json.contains("\"all_samples_training_eligible\":false"));
    assert!(json.contains("\"training_eligibility_status\":\"NOT_ESTABLISHED\""));
    assert!(json.contains("\"class_coverage_pass\":false"));
    assert!(json.contains("\"round_won\":3"));
    assert!(json.contains("\"action_source\":{\"status\":\"MISSING_FROM_SAMPLE_SCHEMA\"}"));
    let inspect = inspect_cli(output.path());
    assert!(
        inspect.status.success(),
        "{}",
        String::from_utf8_lossy(&inspect.stderr)
    );
    assert!(String::from_utf8_lossy(&inspect.stdout).contains("verification=VERIFIED"));
    assert!(String::from_utf8_lossy(&inspect.stdout).contains("manifest_digest="));
    assert_eq!(
        fs::read(output.path().join("chunk-0000.ds4v")).unwrap(),
        written_chunk
    );
    assert_eq!(
        fs::read_to_string(output.path().join("dataset-manifest-v2.txt")).unwrap(),
        manifest
    );

    let migration_root = tempfile::tempdir().unwrap();
    let migrated = migration_root.path().join("copied-dataset");
    let migration = Command::new(env!("CARGO_BIN_EXE_dataset"))
        .args([
            "migrate",
            output.path().to_str().unwrap(),
            migrated.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        migration.status.success(),
        "{}",
        String::from_utf8_lossy(&migration.stderr)
    );
    assert!(validate_cli(&migrated).status.success());
    let repeated = Command::new(env!("CARGO_BIN_EXE_dataset"))
        .arg("migrate")
        .arg(output.path())
        .arg(&migrated)
        .output()
        .unwrap();
    assert_eq!(repeated.status.code(), Some(2));
    assert_eq!(
        fs::read(output.path().join("chunk-0000.ds4v")).unwrap(),
        fs::read(migrated.join("chunk-0000.ds4v")).unwrap()
    );

    // The schema-1 inspection fixture is synthetic policy data. It verifies that the
    // actual executable dispatches from manifest identity and never calls it VERIFIED.
    let legacy = tempfile::tempdir().unwrap();
    for entry in fs::read_dir(output.path()).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            fs::copy(entry.path(), legacy.path().join(entry.file_name())).unwrap();
        }
    }
    convert_temporary_fixture_to_legacy(legacy.path());
    let legacy_inspection = inspect_cli(legacy.path());
    assert!(
        legacy_inspection.status.success(),
        "{}",
        String::from_utf8_lossy(&legacy_inspection.stderr)
    );
    let legacy_stdout = String::from_utf8_lossy(&legacy_inspection.stdout);
    assert!(legacy_stdout.contains("sample_schema_version=1"));
    assert!(legacy_stdout.contains("verification=UNVERIFIABLE"));
    assert!(!validate_cli(legacy.path()).status.success());
    let legacy_report = validate_json_cli(legacy.path());
    assert!(!legacy_report.status.success());
    let legacy_json = String::from_utf8_lossy(&legacy_report.stdout);
    assert!(legacy_json.contains("\"status\":\"INSPECTABLE_UNVERIFIABLE\""));
    assert!(legacy_json.contains("\"unverifiable\":3"));
    assert!(legacy_json.contains("\"verified\":0"));
    let refused_destination = migration_root.path().join("legacy-copy");
    let refused = Command::new(env!("CARGO_BIN_EXE_dataset"))
        .args([
            "migrate",
            legacy.path().to_str().unwrap(),
            refused_destination.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(!refused_destination.exists());

    let chunk_path = output.path().join("chunk-0000.ds4v");
    let original_chunk = fs::read(&chunk_path).unwrap();
    let manifest_path = output.path().join("dataset-manifest-v2.txt");
    let original_manifest = fs::read(&manifest_path).unwrap();

    let mut corrupted_chunk = original_chunk.clone();
    *corrupted_chunk.last_mut().unwrap() ^= 1;
    fs::write(&chunk_path, corrupted_chunk).unwrap();
    assert!(!validate_cli(output.path()).status.success());
    let corrupt_report = validate_json_cli(output.path());
    assert!(!corrupt_report.status.success());
    let corrupt_json = String::from_utf8_lossy(&corrupt_report.stdout);
    assert!(corrupt_json.contains("chunk checksum mismatch"));
    assert!(corrupt_json.contains("\"counts_complete\":false"));
    assert!(corrupt_json.contains("\"class_coverage_status\":\"NOT_EVALUATED\""));
    fs::write(&chunk_path, &original_chunk).unwrap();

    fs::remove_file(&chunk_path).unwrap();
    let missing_report = validate_json_cli(output.path());
    assert!(!missing_report.status.success());
    assert!(String::from_utf8_lossy(&missing_report.stdout).contains("\"status\":\"INVALID\""));
    fs::write(&chunk_path, &original_chunk).unwrap();

    let bad_manifest = String::from_utf8(original_manifest.clone())
        .unwrap()
        .replace("eligible_count=0", "eligible_count=4");
    fs::write(&manifest_path, bad_manifest).unwrap();
    assert!(!validate_cli(output.path()).status.success());
    assert!(!validate_json_cli(output.path()).status.success());
    fs::write(&manifest_path, &original_manifest).unwrap();

    let malformed_manifest = String::from_utf8(original_manifest.clone())
        .unwrap()
        .replace("sample_schema_version=2", "sample_schema_version=bogus");
    fs::write(&manifest_path, malformed_manifest).unwrap();
    assert!(!validate_cli(output.path()).status.success());
    assert!(!inspect_cli(output.path()).status.success());
    fs::write(&manifest_path, &original_manifest).unwrap();

    let sample_offset = ChunkHeader::CHUNK_HEADER_SIZE + 16;
    let sample_end =
        sample_offset + retrocycles_arena_bridge::dataset::record::TRAINING_SAMPLE_SIZE;
    let mut truncated_sample =
        TrainingSample::canonical_deserialize(&original_chunk[sample_offset..sample_end]).unwrap();
    truncated_sample.truncated = 1;
    truncated_sample.link_digest = TrainingSample::compute_link_digest(&truncated_sample);
    let mut truncated_chunk = original_chunk.clone();
    truncated_chunk[sample_offset..sample_end]
        .copy_from_slice(&truncated_sample.canonical_serialize());
    refresh_chunk_and_manifest(output.path(), &truncated_chunk);
    assert!(!validate_cli(output.path()).status.success());
    let truncated_report = validate_json_cli(output.path());
    assert!(!truncated_report.status.success());
    let truncated_json = String::from_utf8_lossy(&truncated_report.stdout);
    assert!(truncated_json.contains("\"invalid\":1"));
    assert!(truncated_json.contains("truncated"));

    let mut malformed_sample =
        TrainingSample::canonical_deserialize(&original_chunk[sample_offset..sample_end]).unwrap();
    malformed_sample.truncated = 2;
    malformed_sample.link_digest = TrainingSample::compute_link_digest(&malformed_sample);
    let mut malformed_chunk = original_chunk.clone();
    malformed_chunk[sample_offset..sample_end]
        .copy_from_slice(&malformed_sample.canonical_serialize());
    refresh_chunk_and_manifest(output.path(), &malformed_chunk);
    assert!(!validate_cli(output.path()).status.success());

    let mut inconsistent_manifest = String::from_utf8(original_manifest).unwrap();
    let row = inconsistent_manifest
        .lines()
        .find(|line| line.starts_with("chunk:"))
        .unwrap()
        .to_string();
    let changed = row.replacen("chunk-0000.ds4v:3:", "chunk-0000.ds4v:4:", 1);
    inconsistent_manifest = inconsistent_manifest.replace(&row, &changed);
    let mut lines: Vec<String> = inconsistent_manifest.lines().map(str::to_owned).collect();
    let mut canonical = lines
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
        .join("\n");
    canonical.push('\n');
    let digest = Sha256::digest(canonical.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    for line in &mut lines {
        if line.starts_with("manifest_digest=") {
            *line = format!("manifest_digest={digest}");
        }
    }
    fs::write(&manifest_path, lines.join("\n") + "\n").unwrap();
    assert!(!validate_cli(output.path()).status.success());
}

fn verify_large_dataset(directory: &std::path::Path, template: TrainingSample) {
    use retrocycles_arena_bridge::dataset::{
        manifest::{
            ChunkIntegrity, compute_chunk_sha256, compute_manifest_digest, generate_manifest,
            serialize_manifest,
        },
        splitter::{SessionMembership, SplitAssignment, SplitConfig, SplitResult},
        writer::DatasetWriter,
    };
    let mut writer = DatasetWriter::new(directory.to_path_buf()).unwrap();
    let mut samples = Vec::new();
    for delta in 0..10_000 {
        let mut sample = template;
        sample.capture_tick += delta;
        sample.pre_action_tick += delta;
        sample.post_action_tick += delta;
        sample.outcome_capture_tick += delta;
        sample.outcome_digest = sample.canonical_outcome_digest();
        sample.link_digest = TrainingSample::compute_link_digest(&sample);
        writer.write_sample(&sample).unwrap();
        samples.push(sample);
    }
    let stats = writer.finalize().unwrap();
    assert!(stats.total_chunks > 1);
    let chunks = (0..stats.total_chunks)
        .map(|index| {
            let file_name = format!("chunk-{index:04}.ds4v");
            let bytes = fs::read(directory.join(&file_name)).unwrap();
            let header = ChunkHeader::decode(&bytes[..ChunkHeader::CHUNK_HEADER_SIZE]).unwrap();
            ChunkIntegrity {
                file_name,
                record_count: u64::from(header.record_count),
                first_tick: header.first_tick,
                last_tick: header.last_tick,
                sha256: compute_chunk_sha256(&bytes),
            }
        })
        .collect();
    let split = SplitResult {
        train_samples: samples,
        validation_samples: Vec::new(),
        test_samples: Vec::new(),
        session_memberships: vec![SessionMembership {
            session_id: template
                .session_id
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
            session_hex: template.session_id,
            sample_count: 10_000,
            split: SplitAssignment::Train,
        }],
        config: SplitConfig::default(),
        is_leaky: false,
    };
    let mut manifest = generate_manifest(&split, "synthetic", "synthetic", chunks, Some(&stats));
    manifest.manifest_digest = compute_manifest_digest(&manifest);
    fs::write(
        directory.join("dataset-manifest-v2.txt"),
        serialize_manifest(&manifest),
    )
    .unwrap();
    let report = validate_json_cli(directory);
    assert_eq!(
        report.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&report.stderr)
    );
    let json = String::from_utf8_lossy(&report.stdout);
    assert!(json.contains("\"verified\":10000"));
    assert!(json.contains(&format!("\"bytes\":{}", stats.total_bytes)));
}

#[test]
fn empty_generated_dataset_is_structurally_valid_but_not_training_eligible() {
    use retrocycles_arena_bridge::dataset::manifest::{
        compute_manifest_digest, generate_manifest, serialize_manifest,
    };
    use retrocycles_arena_bridge::dataset::splitter::{SplitConfig, SplitResult};
    let directory = tempfile::tempdir().unwrap();
    let split = SplitResult {
        train_samples: Vec::new(),
        validation_samples: Vec::new(),
        test_samples: Vec::new(),
        session_memberships: Vec::new(),
        config: SplitConfig::default(),
        is_leaky: false,
    };
    let mut manifest = generate_manifest(&split, "synthetic", "synthetic", Vec::new(), None);
    manifest.manifest_digest = compute_manifest_digest(&manifest);
    fs::write(
        directory.path().join("dataset-manifest-v2.txt"),
        serialize_manifest(&manifest),
    )
    .unwrap();
    assert_eq!(inspect_cli(directory.path()).status.code(), Some(0));
    assert_eq!(validate_cli(directory.path()).status.code(), Some(0));
    let report = validate_json_cli(directory.path());
    assert_eq!(report.status.code(), Some(0));
    let json = String::from_utf8_lossy(&report.stdout);
    assert!(json.contains("\"counts_complete\":true"));
    assert!(json.contains("\"samples\":0"));
    assert!(json.contains("\"all_samples_training_eligible\":false"));
    assert!(json.contains("\"training_eligibility_status\":\"NOT_ESTABLISHED\""));
}
