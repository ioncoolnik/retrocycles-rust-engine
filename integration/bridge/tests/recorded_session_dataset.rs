use retrocycles_arena_bridge::{
    dataset::crash_safe::{inspect_dataset, validate_dataset},
    outcome_record::{self, OutcomeChunkHeader, OutcomeEvent, OutcomeEventType},
    transition_link_record::{self, TransitionLinkChunkHeader, TransitionLinkRecord},
};
use std::{fs, path::Path, process::Command};

fn fixture(input: &Path, session: u8, defect: &str) {
    let start = 100;
    let event = OutcomeEvent {
        session_id: [session; 16],
        episode_id: 9,
        round_number: 2,
        player_id: 3,
        capture_tick: start + 1,
        event_type: OutcomeEventType::Elimination as u8,
        event_source: outcome_record::OutcomeEventSource::ObservedDeathCall as u8,
        validity_flags: 1,
        ..Default::default()
    };
    let link = TransitionLinkRecord {
        session_id: event.session_id,
        episode_id: event.episode_id,
        round_number: event.round_number,
        player_id: event.player_id,
        capture_tick: start,
        pre_action_tick: start - 1,
        post_action_tick: if defect == "ticks" {
            start - 2
        } else {
            start + 1
        },
        executed_turn: 1,
        pre_obs_digest: 17,
        post_obs_digest: 23,
        has_outcome: 1,
        verified: 1,
        outcome_digest: transition_link_record::digest(
            &outcome_record::canonical_serialize_outcome_event(&event),
        ) ^ u64::from(defect == "digest"),
        ..Default::default()
    };
    let mut records = transition_link_record::encode_chunk(
        &TransitionLinkChunkHeader::new(1, start, start, false),
        &[link],
    )
    .unwrap();
    if defect == "unsupported" {
        records[0] ^= 1;
    }
    if defect == "truncated" {
        records.pop();
    }
    fs::write(input.join(format!("{session}.transl01")), &records).unwrap();
    if defect == "duplicate_transition" {
        fs::write(input.join("duplicate.transl01"), &records).unwrap();
    }
    if defect == "missing" {
        return;
    }
    let mut events = vec![event];
    if defect == "ordering" {
        events.insert(
            0,
            OutcomeEvent {
                capture_tick: start + 2,
                ..event
            },
        );
    }
    let encoded = outcome_record::encode_chunk(
        &OutcomeChunkHeader::new(
            events.len() as u32,
            events[0].capture_tick,
            event.capture_tick,
            false,
        ),
        &events,
    )
    .unwrap();
    fs::write(input.join(format!("{session}.outcomv01")), &encoded).unwrap();
    if defect == "duplicate_event" {
        fs::write(input.join("duplicate.outcomv01"), &encoded).unwrap();
    }
    if defect == "partial" {
        fs::write(input.join("next.transl01.partial"), []).unwrap();
    }
}

fn build(input: &Path, output: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_dataset"))
        .arg("build")
        .arg(input)
        .arg(output)
        .args(["--seed", "42", "--validate"])
        .output()
        .unwrap()
}

#[test]
fn production_recording_codec_without_causal_references_is_reproducibly_rejected() {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("synthetic recordings");
    fs::create_dir(&input).unwrap();
    for session in 1..=3 {
        fixture(&input, session, "");
    }
    let output = root.path().join("dataset");
    let mut timings = Vec::new();
    let mut prior = None;
    for _ in 0..5 {
        let start = std::time::Instant::now();
        let result = build(&input, &output);
        timings.push(start.elapsed().as_micros());
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        validate_dataset(&output).unwrap();
        let report = inspect_dataset(&output).unwrap();
        assert_eq!(
            (report.frame_format_version, report.sample_schema_version),
            (2, 2)
        );
        assert!(report.samples.is_empty());
        assert!(!output.join("chunk-0000.ds4v").exists());
        let manifest = fs::read_to_string(output.join("dataset-manifest-v2.txt")).unwrap();
        for field in [
            "eligible_count=0",
            "rejected_count=3",
            "total_source_records=3",
            "rejection_reasons=MissingOutcomeEvent:3,",
        ] {
            assert!(manifest.lines().any(|line| line == field), "{manifest}");
        }
        if let Some(digest) = &prior {
            assert_eq!(&report.manifest_digest, digest);
        }
        prior = Some(report.manifest_digest);
        fs::remove_dir_all(&output).unwrap();
    }
    println!("synthetic three-session conversion microseconds: {timings:?}");
}

#[test]
fn damaged_sources_fail_before_dataset_publication() {
    for (defect, diagnostic) in [
        ("duplicate_transition", "duplicate transition"),
        ("duplicate_event", "duplicate outcome"),
        ("truncated", "transition chunk size mismatch"),
        ("unsupported", "magic"),
        ("ordering", "tick range"),
        ("partial", "incomplete recording"),
        ("invalid_session", "invalid or unverified outcome"),
    ] {
        let root = tempfile::tempdir().unwrap();
        fixture(
            root.path(),
            if defect == "invalid_session" { 0 } else { 1 },
            defect,
        );
        let output = root.path().join("output");
        let result = build(root.path(), &output);
        let error = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.code(), Some(2), "{defect}: {error}");
        assert!(
            error.to_lowercase().contains(diagnostic),
            "{defect}: {error}"
        );
        assert!(!output.join("dataset-manifest-v2.txt").exists(), "{defect}");
    }
}

#[test]
fn unmatched_transitions_are_accounted_and_failed_destination_is_preserved() {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("input");
    fs::create_dir(&input).unwrap();
    for session in 1..=3 {
        fixture(&input, session, "");
    }
    fixture(&input, 4, "missing");
    fixture(&input, 5, "digest");
    fixture(&input, 6, "ticks");
    let output = root.path().join("output");
    let result = build(&input, &output);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let manifest = fs::read_to_string(output.join("dataset-manifest-v2.txt")).unwrap();
    for field in [
        "eligible_count=0",
        "rejected_count=6",
        "total_source_records=6",
        "rejection_reasons=MissingOutcomeEvent:6,",
    ] {
        assert!(manifest.lines().any(|line| line == field), "{manifest}");
    }
    let blocker = root.path().join("blocked");
    fs::write(&blocker, b"preserve").unwrap();
    assert_eq!(
        build(&input, &blocker.join("output")).status.code(),
        Some(2)
    );
    assert_eq!(fs::read(blocker).unwrap(), b"preserve");
}
