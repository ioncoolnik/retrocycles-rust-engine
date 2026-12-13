//! Read-only Step 8D validation report built from the independent file inspector.
//! Distribution counts include VERIFIED records only. A valid file is not, by
//! itself, evidence of a genuine capture or permission to start training.

use crate::dataset::crash_safe::{DatasetInspection, inspect_dataset};
use crate::dataset::record::VerificationState;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

pub const DEFAULT_MIN_CLASS_SAMPLES: u64 = 101;
const MAX_ISSUES: usize = 32;
const ACTION_NAMES: [&str; 3] = ["left", "straight", "right"];
const OUTCOME_NAMES: [&str; 5] = [
    "collision",
    "elimination",
    "round_won",
    "round_lost",
    "round_draw",
];
const TERMINAL_NAMES: [&str; 2] = ["not_terminal", "terminal"];

/// A bounded diagnostic summary; source records and files are never modified.
#[derive(Clone, Debug)]
pub struct ValidationReport {
    pub status: &'static str,
    pub frame_format_version: Option<u32>,
    pub sample_schema_version: Option<u32>,
    pub manifest_digest: Option<String>,
    pub chunks: u64,
    pub bytes: u64,
    pub samples: u64,
    pub rejected_source_records: u64,
    pub verified: u64,
    pub unverifiable: u64,
    pub invalid: u64,
    pub leaky_split: bool,
    pub all_samples_training_eligible: bool,
    pub class_coverage_pass: bool,
    pub min_class_samples: u64,
    pub actions: [u64; 4],
    pub outcomes: [u64; 6],
    pub terminals: [u64; 3],
    pub sessions: BTreeMap<String, u64>,
    pub rounds: BTreeMap<u32, u64>,
    pub issues: Vec<String>,
    pub(crate) read_error_kind: Option<std::io::ErrorKind>,
}

impl ValidationReport {
    /// Executes the existing independent manifest, frame, chunk and sample
    /// inspector. A structural error produces an INVALID report, not success.
    pub fn inspect(directory: &Path, min_class_samples: u64) -> Self {
        match inspect_dataset(directory) {
            Ok(inspection) => Self::from_inspection(inspection, min_class_samples),
            Err(error) => Self {
                status: "INVALID",
                frame_format_version: None,
                sample_schema_version: None,
                manifest_digest: None,
                chunks: 0,
                bytes: 0,
                samples: 0,
                rejected_source_records: 0,
                verified: 0,
                unverifiable: 0,
                invalid: 0,
                leaky_split: false,
                all_samples_training_eligible: false,
                class_coverage_pass: false,
                min_class_samples,
                actions: [0; 4],
                outcomes: [0; 6],
                terminals: [0; 3],
                sessions: BTreeMap::new(),
                rounds: BTreeMap::new(),
                issues: vec![error.to_string()],
                read_error_kind: Some(error.kind()),
            },
        }
    }

    fn from_inspection(inspection: DatasetInspection, min_class_samples: u64) -> Self {
        let mut report = Self {
            status: "VALID",
            frame_format_version: Some(inspection.frame_format_version),
            sample_schema_version: Some(inspection.sample_schema_version),
            manifest_digest: Some(inspection.manifest_digest),
            chunks: inspection.total_chunks,
            bytes: inspection.total_bytes,
            samples: inspection.samples.len() as u64,
            rejected_source_records: inspection.rejected_source_records,
            verified: 0,
            unverifiable: 0,
            invalid: 0,
            leaky_split: inspection.is_leaky,
            all_samples_training_eligible: false,
            class_coverage_pass: false,
            min_class_samples,
            actions: [0; 4],
            outcomes: [0; 6],
            terminals: [0; 3],
            sessions: BTreeMap::new(),
            rounds: BTreeMap::new(),
            issues: Vec::new(),
            read_error_kind: None,
        };
        for sample in inspection.samples {
            match sample.verification {
                VerificationState::Verified => {
                    report.verified += 1;
                    let action = match sample.executed_turn {
                        -1 => 0,
                        0 => 1,
                        1 => 2,
                        _ => 3,
                    };
                    report.actions[action] += 1;
                    let outcome = if sample.outcome_event_type <= 4 {
                        usize::from(sample.outcome_event_type)
                    } else {
                        5
                    };
                    report.outcomes[outcome] += 1;
                    let terminal = if sample.terminal <= 1 {
                        usize::from(sample.terminal)
                    } else {
                        2
                    };
                    report.terminals[terminal] += 1;
                }
                VerificationState::Unverifiable => report.unverifiable += 1,
                VerificationState::Invalid => report.invalid += 1,
            }
            let session = sample
                .session_id
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            *report.sessions.entry(session).or_default() += 1;
            *report.rounds.entry(sample.round_number).or_default() += 1;
            if let Some(issue) = sample.verification_issue
                && report.issues.len() < MAX_ISSUES
            {
                report.issues.push(format!(
                    "record {} in {}: {issue}",
                    sample.ordinal, sample.chunk_file
                ));
            }
        }
        report.status = if report.invalid > 0 {
            "INVALID"
        } else if report.unverifiable > 0 {
            "INSPECTABLE_UNVERIFIABLE"
        } else {
            "VALID"
        };
        // File inspection cannot establish independent causal evidence or origin.
        report.all_samples_training_eligible = false;
        report.class_coverage_pass = min_class_samples > 0
            && report.actions[..3]
                .iter()
                .chain(report.outcomes[..5].iter())
                .chain(report.terminals[..2].iter())
                .all(|count| *count >= min_class_samples);
        report
    }

    /// Structural file-validation exit status. Training authority is reported
    /// separately and remains NOT_ESTABLISHED for file-only datasets.
    pub fn passes_file_validation(&self) -> bool {
        self.status == "VALID"
    }

    pub const fn passes_training_eligibility(&self) -> bool {
        false
    }

    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"report_version\":1");
        write!(out, ",\"status\":{}", json_string(self.status)).unwrap();
        write!(
            out,
            ",\"counts_complete\":{}",
            self.frame_format_version.is_some()
        )
        .unwrap();
        write!(
            out,
            ",\"frame_format_version\":{},\"sample_schema_version\":{}",
            optional_u32(self.frame_format_version),
            optional_u32(self.sample_schema_version)
        )
        .unwrap();
        out.push_str(",\"manifest_digest\":");
        out.push_str(
            &self
                .manifest_digest
                .as_ref()
                .map_or_else(|| "null".to_string(), |digest| json_string(digest)),
        );
        write!(
            out,
            ",\"chunks\":{},\"bytes\":{},\"samples\":{},\"rejected_source_records\":{},\"verified\":{},\"unverifiable\":{},\"invalid\":{},\"leaky_split\":{},\"all_samples_training_eligible\":{},\"class_coverage_pass\":{},\"min_class_samples\":{}",
            self.chunks, self.bytes, self.samples, self.rejected_source_records,
            self.verified, self.unverifiable, self.invalid, self.leaky_split,
            self.all_samples_training_eligible, self.class_coverage_pass,
            self.min_class_samples
        ).unwrap();
        out.push_str(",\"training_eligibility_status\":\"NOT_ESTABLISHED\",\"training_eligibility_reason\":\"independent session-bound causal evidence and data-origin policy are absent\"");
        append_classes(&mut out, "actions", &ACTION_NAMES, &self.actions[..3]);
        append_classes(&mut out, "outcomes", &OUTCOME_NAMES, &self.outcomes[..5]);
        append_classes(&mut out, "terminals", &TERMINAL_NAMES, &self.terminals[..2]);
        out.push_str(",\"class_coverage_basis\":\"VERIFIED_SAMPLES_ONLY\"");
        let coverage_status = if self.frame_format_version.is_none() {
            "NOT_EVALUATED"
        } else if self.class_coverage_pass {
            "PASS"
        } else {
            "FAIL"
        };
        write!(
            out,
            ",\"class_coverage_status\":{}",
            json_string(coverage_status)
        )
        .unwrap();
        if self.frame_format_version.is_none() {
            out.push_str(",\"missing_classes\":null");
        } else {
            out.push_str(",\"missing_classes\":[");
            let mut first = true;
            for (prefix, names, counts) in [
                (
                    "action",
                    ACTION_NAMES.as_slice(),
                    self.actions[..3].as_ref(),
                ),
                (
                    "outcome",
                    OUTCOME_NAMES.as_slice(),
                    self.outcomes[..5].as_ref(),
                ),
                (
                    "terminal",
                    TERMINAL_NAMES.as_slice(),
                    self.terminals[..2].as_ref(),
                ),
            ] {
                for (name, count) in names.iter().zip(counts) {
                    if *count == 0 {
                        if !first {
                            out.push(',');
                        }
                        first = false;
                        out.push_str(&json_string(&format!("{prefix}:{name}")));
                    }
                }
            }
            out.push(']');
        }
        write!(
            out,
            ",\"action_unknown\":{},\"outcome_other\":{},\"terminal_unknown\":{}",
            self.actions[3], self.outcomes[5], self.terminals[2]
        )
        .unwrap();
        out.push_str(",\"action_source\":{\"status\":\"MISSING_FROM_SAMPLE_SCHEMA\"}");
        out.push_str(",\"native_action_legality\":{\"status\":\"NOT_EVALUATED\",\"reason\":\"legal-turn mask and action source are absent from dataset samples\"}");
        if self.frame_format_version.is_none() {
            out.push_str(",\"split_isolation\":{\"status\":\"NOT_EVALUATED\"}");
        } else if self.leaky_split {
            out.push_str(",\"split_isolation\":{\"status\":\"NOT_ESTABLISHED_LEAKY_SPLIT\"}");
        } else {
            out.push_str(",\"split_isolation\":{\"status\":\"PASS_FILE_BOUNDARIES\",\"reason\":\"session IDs do not cross the train/validation/test ordinal boundaries declared in this manifest; cross-dataset isolation and provenance remain unverified\"}");
        }
        out.push_str(",\"genuine_provenance\":\"NOT_ESTABLISHED\",\"source_rejection_count_evidence\":\"MANIFEST_ONLY\"");
        out.push_str(",\"training_readiness\":\"NOT_ESTABLISHED_WITHOUT_GENUINE_PROVENANCE\"");
        out.push_str(",\"session_balance\":{");
        for (index, (session, count)) in self.sessions.iter().enumerate() {
            if index != 0 {
                out.push(',');
            }
            write!(out, "{}:{count}", json_string(session)).unwrap();
        }
        out.push_str("},\"round_balance\":{");
        for (index, (round, count)) in self.rounds.iter().enumerate() {
            if index != 0 {
                out.push(',');
            }
            write!(out, "\"{round}\":{count}").unwrap();
        }
        out.push_str("},\"issues\":[");
        for (index, issue) in self.issues.iter().enumerate() {
            if index != 0 {
                out.push(',');
            }
            out.push_str(&json_string(issue));
        }
        out.push_str("]}");
        out
    }
}

fn optional_u32(value: Option<u32>) -> String {
    value.map_or_else(|| "null".to_string(), |value| value.to_string())
}

fn append_classes(out: &mut String, key: &str, names: &[&str], counts: &[u64]) {
    write!(out, ",\"{key}\":{{").unwrap();
    for (index, (name, count)) in names.iter().zip(counts).enumerate() {
        if index != 0 {
            out.push(',');
        }
        write!(out, "\"{name}\":{count}").unwrap();
    }
    out.push('}');
}

fn json_string(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => write!(out, "\\u{:04x}", c as u32).unwrap(),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::crash_safe::DatasetSampleInspection;

    fn row(
        state: VerificationState,
        action: i32,
        outcome: u8,
        terminal: u8,
    ) -> DatasetSampleInspection {
        DatasetSampleInspection {
            ordinal: 0,
            chunk_file: "chunk-0000.ds4v".to_string(),
            session_id: [1; 16],
            episode_id: 1,
            round_number: 2,
            transition_capture_tick: 3,
            player_id: 4,
            source_transition_schema_version: 2,
            executed_turn: action,
            terminal,
            outcome_event_type: outcome,
            outcome_event_source: 0,
            verification: state,
            verification_issue: (state != VerificationState::Verified)
                .then(|| "unverified".to_string()),
        }
    }

    fn inspection(samples: Vec<DatasetSampleInspection>) -> DatasetInspection {
        DatasetInspection {
            frame_format_version: 2,
            sample_schema_version: 2,
            manifest_digest: "abc".to_string(),
            total_chunks: 1,
            total_bytes: 220,
            rejected_source_records: 0,
            is_leaky: false,
            samples,
        }
    }

    #[test]
    fn verified_only_distribution_and_zero_classes() {
        let report = ValidationReport::from_inspection(
            inspection(vec![
                row(VerificationState::Verified, -1, 0, 1),
                row(VerificationState::Unverifiable, 1, 2, 0),
            ]),
            1,
        );
        assert_eq!(report.verified, 1);
        assert_eq!(report.unverifiable, 1);
        assert_eq!(report.actions, [1, 0, 0, 0]);
        assert_eq!(report.outcomes, [1, 0, 0, 0, 0, 0]);
        assert!(!report.class_coverage_pass);
        assert!(!report.all_samples_training_eligible);
        assert!(!report.passes_training_eligibility());
        assert!(report.to_json().contains("\"round_won\":0"));
        assert!(report.to_json().contains("outcome:round_won"));
        assert!(report.to_json().contains("MISSING_FROM_SAMPLE_SCHEMA"));
        assert!(report.to_json().contains("PASS_FILE_BOUNDARIES"));
    }

    #[test]
    fn coverage_threshold_is_configurable_and_independent_of_file_validity() {
        let mut samples = Vec::new();
        for index in 0..15 {
            samples.push(row(
                VerificationState::Verified,
                (index % 3) - 1,
                (index % 5) as u8,
                (index % 2) as u8,
            ));
        }
        let low = ValidationReport::from_inspection(inspection(samples.clone()), 2);
        let high = ValidationReport::from_inspection(inspection(samples), 4);
        assert!(low.class_coverage_pass);
        assert!(!high.class_coverage_pass);
        assert!(low.passes_file_validation());
        assert!(high.passes_file_validation());
        assert!(!low.all_samples_training_eligible);
        assert!(!high.all_samples_training_eligible);
        assert!(!low.passes_training_eligibility());
    }

    #[test]
    fn invalid_and_leaky_never_qualify() {
        let invalid = ValidationReport::from_inspection(
            inspection(vec![row(VerificationState::Invalid, 0, 0, 0)]),
            1,
        );
        assert_eq!(invalid.status, "INVALID");
        assert!(!invalid.passes_file_validation());
        let mut leaky = inspection(vec![row(VerificationState::Verified, 0, 0, 0)]);
        leaky.is_leaky = true;
        let report = ValidationReport::from_inspection(leaky, 1);
        assert!(report.passes_file_validation());
        assert!(!report.passes_training_eligibility());
        assert!(report.to_json().contains("NOT_ESTABLISHED_LEAKY_SPLIT"));
    }

    #[test]
    fn empty_dataset_is_structurally_valid_but_never_training_eligible() {
        let report = ValidationReport::from_inspection(inspection(Vec::new()), 1);
        assert_eq!(report.status, "VALID");
        assert!(report.passes_file_validation());
        assert!(!report.passes_training_eligibility());
        assert!(!report.all_samples_training_eligible);
    }

    #[test]
    fn json_escapes_diagnostic_text() {
        assert_eq!(json_string("a\"\\\n"), "\"a\\\"\\\\\\n\"");
    }
}
