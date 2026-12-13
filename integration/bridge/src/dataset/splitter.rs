//! Session-level dataset splitting (Stage 4).
//!
//! Implements the approved session-level split strategy:
//! - Sessions are the primary split boundary
//! - All samples from a session stay within exactly one split
//! - At least three eligible sessions required for normal split
//! - Deterministic assignment
//! - Experimental --allow-leaky-split flag for testing only

use crate::dataset::record::TrainingSample;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

/// Split assignment for a sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitAssignment {
    Train = 0,
    Validation = 1,
    Test = 2,
}

/// Session-level split configuration.
#[derive(Clone, Debug)]
pub struct SplitConfig {
    /// Minimum eligible sessions required for normal split.
    pub min_sessions: u64,
    /// Train split ratio (0.0–1.0).
    pub train_ratio: f64,
    /// Validation split ratio (0.0–1.0).
    pub validation_ratio: f64,
    /// Test split ratio (0.0–1.0).
    pub test_ratio: f64,
    /// Experimental leaky split flag — allows splitting sessions across subsets.
    pub allow_leaky_split: bool,
    /// Deterministic seed for split assignment.
    pub seed: u64,
}

impl Default for SplitConfig {
    fn default() -> Self {
        Self {
            min_sessions: 3,
            train_ratio: 0.7,
            validation_ratio: 0.15,
            test_ratio: 0.15,
            allow_leaky_split: false,
            seed: 0x5EED,
        }
    }
}

/// Session membership record.
#[derive(Clone, Debug)]
pub struct SessionMembership {
    pub session_id: String,
    pub session_hex: [u8; 16],
    pub sample_count: u64,
    pub split: SplitAssignment,
}

/// Result of session-level splitting.
#[derive(Clone, Debug)]
pub struct SplitResult {
    pub train_samples: Vec<TrainingSample>,
    pub validation_samples: Vec<TrainingSample>,
    pub test_samples: Vec<TrainingSample>,
    pub session_memberships: Vec<SessionMembership>,
    pub config: SplitConfig,
    pub is_leaky: bool,
}

/// Splits samples by session into train/validation/test subsets.
///
/// All samples from a session are assigned to the same split.
/// Requires at least `min_sessions` eligible sessions for normal splitting.
///
/// Returns an error if there are insufficient sessions for a non-leaky split.
pub fn split_by_session(
    samples: &[TrainingSample],
    config: &SplitConfig,
) -> Result<SplitResult, String> {
    let mut seen_identities = HashSet::new();
    // Group samples by session
    let mut session_samples: HashMap<[u8; 16], Vec<TrainingSample>> = HashMap::new();
    for sample in samples {
        if sample.session_id == [0; 16]
            || !seen_identities.insert((
                sample.session_id,
                sample.episode_id,
                sample.round_number,
                sample.capture_tick,
                sample.player_id,
            ))
        {
            return Err("missing session identity or duplicate sample identity".to_string());
        }
        session_samples
            .entry(sample.session_id)
            .or_default()
            .push(*sample);
    }

    let session_count = session_samples.len() as u64;

    // Check minimum session requirement
    if !config.allow_leaky_split && session_count < config.min_sessions {
        return Err(format!(
            "Insufficient sessions for normal split: {} < {} (use --allow-leaky-split to override)",
            session_count, config.min_sessions
        ));
    }

    // Deterministic session ordering using SHA-256 of session_id + seed
    let mut session_keys: Vec<(u64, [u8; 16])> = session_samples
        .keys()
        .map(|sid| {
            let mut hasher = Sha256::new();
            hasher.update(&config.seed.to_le_bytes());
            hasher.update(sid);
            let result = hasher.finalize();
            let mut key = [0u8; 8];
            key.copy_from_slice(&result[0..8]);
            (u64::from_le_bytes(key), *sid)
        })
        .collect();
    session_keys.sort_unstable();

    // Assign sessions to splits deterministically
    let total = session_keys.len() as f64;
    let mut train_count = (total * config.train_ratio).round() as usize;
    let mut validation_count = (total * config.validation_ratio).round() as usize;
    if !config.allow_leaky_split && session_keys.len() >= 3 {
        train_count = train_count.clamp(1, session_keys.len() - 2);
        validation_count = validation_count.clamp(1, session_keys.len() - train_count - 1);
    }
    // Test gets the remainder

    let mut train_samples = Vec::new();
    let mut validation_samples = Vec::new();
    let mut test_samples = Vec::new();
    let mut memberships = Vec::new();

    for (i, (_, session_id)) in session_keys.iter().enumerate() {
        let samples = session_samples.get(session_id).unwrap();
        let split = if i < train_count {
            SplitAssignment::Train
        } else if i < train_count + validation_count {
            SplitAssignment::Validation
        } else {
            SplitAssignment::Test
        };

        let session_hex = format!(
            "{}",
            session_id
                .iter()
                .map(|b| format!("{:02x}", b))
                .collect::<String>()
        );
        memberships.push(SessionMembership {
            session_id: session_hex.clone(),
            session_hex: *session_id,
            sample_count: samples.len() as u64,
            split,
        });

        for sample in samples {
            match split {
                SplitAssignment::Train => train_samples.push(*sample),
                SplitAssignment::Validation => validation_samples.push(*sample),
                SplitAssignment::Test => test_samples.push(*sample),
            }
        }
    }

    Ok(SplitResult {
        train_samples,
        validation_samples,
        test_samples,
        session_memberships: memberships,
        config: config.clone(),
        is_leaky: config.allow_leaky_split,
    })
}

/// Validates that no session appears in multiple splits.
pub fn validate_no_session_leakage(result: &SplitResult) -> bool {
    let mut session_to_split: HashMap<[u8; 16], SplitAssignment> = HashMap::new();
    let mut membership_counts: HashMap<[u8; 16], u64> = HashMap::new();

    for membership in &result.session_memberships {
        let expected_hex = membership
            .session_hex
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        if membership.session_hex == [0; 16]
            || membership.session_id != expected_hex
            || membership.sample_count == 0
            || session_to_split
                .insert(membership.session_hex, membership.split)
                .is_some()
        {
            return false;
        }
        membership_counts.insert(membership.session_hex, 0);
    }

    let mut identities = HashSet::new();
    for (split, samples) in [
        (SplitAssignment::Train, &result.train_samples),
        (SplitAssignment::Validation, &result.validation_samples),
        (SplitAssignment::Test, &result.test_samples),
    ] {
        for sample in samples {
            if session_to_split.get(&sample.session_id) != Some(&split)
                || !identities.insert((
                    sample.session_id,
                    sample.episode_id,
                    sample.round_number,
                    sample.capture_tick,
                    sample.player_id,
                ))
            {
                return false;
            }
            *membership_counts.get_mut(&sample.session_id).unwrap() += 1;
        }
    }

    result
        .session_memberships
        .iter()
        .all(|membership| membership_counts[&membership.session_hex] == membership.sample_count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::record::TrainingSample;
    use crate::transition_link_record::TransitionLinkRecord;
    use crate::transition_link_record::TransitionLinkTerminal;

    fn make_sample(session_id: [u8; 16], tick: u64) -> TrainingSample {
        let mut link = TransitionLinkRecord::default();
        link.schema_version = 2;
        link.session_id = session_id;
        link.episode_id = 42;
        link.round_number = 7;
        link.capture_tick = tick;
        link.player_id = 3;
        link.executed_turn = 1;
        link.pre_action_tick = 999;
        link.post_action_tick = 1001;
        link.pre_obs_digest = 0xdeadbeefcafebabe;
        link.post_obs_digest = 0xfeedface12345678;
        link.outcome_digest = 0xcafebabecafe1234;
        link.terminal = TransitionLinkTerminal::NotTerminal as u8;
        link.truncated = 0;
        link.verified = 1;
        link.has_outcome = 1;

        TrainingSample::from_link_record(&link, None).unwrap()
    }

    #[test]
    fn split_three_sessions() {
        let samples: Vec<TrainingSample> = vec![
            make_sample([1u8; 16], 100),
            make_sample([2u8; 16], 200),
            make_sample([3u8; 16], 300),
        ];
        let config = SplitConfig::default();
        let result = split_by_session(&samples, &config).unwrap();
        assert_eq!(
            result.train_samples.len()
                + result.validation_samples.len()
                + result.test_samples.len(),
            3
        );
        assert!(!result.is_leaky);
        assert!(validate_no_session_leakage(&result));
        assert_eq!(result.train_samples.len(), 1);
        assert_eq!(result.validation_samples.len(), 1);
        assert_eq!(result.test_samples.len(), 1);
    }

    #[test]
    fn split_rejects_duplicate_sample_identity_and_missing_session() {
        let sample = make_sample([1; 16], 100);
        assert!(split_by_session(&[sample, sample], &SplitConfig::default()).is_err());
        let mut missing = make_sample([1; 16], 100);
        missing.session_id = [0; 16];
        assert!(split_by_session(&[missing], &SplitConfig::default()).is_err());
    }

    #[test]
    fn split_insufficient_sessions_rejected() {
        let samples: Vec<TrainingSample> =
            vec![make_sample([1u8; 16], 100), make_sample([2u8; 16], 200)];
        let config = SplitConfig::default();
        let result = split_by_session(&samples, &config);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("Insufficient sessions"));
    }

    #[test]
    fn split_leaky_mode_allows_insufficient_sessions() {
        let samples: Vec<TrainingSample> =
            vec![make_sample([1u8; 16], 100), make_sample([2u8; 16], 200)];
        let mut config = SplitConfig::default();
        config.allow_leaky_split = true;
        let result = split_by_session(&samples, &config).unwrap();
        assert!(result.is_leaky);
    }

    #[test]
    fn split_no_session_leakage() {
        let samples: Vec<TrainingSample> = vec![
            make_sample([1u8; 16], 100),
            make_sample([2u8; 16], 200),
            make_sample([3u8; 16], 300),
            make_sample([4u8; 16], 400),
        ];
        let config = SplitConfig::default();
        let result = split_by_session(&samples, &config).unwrap();
        assert!(validate_no_session_leakage(&result));
        // Each session appears in exactly one split
        for i in 1..=4 {
            let sid = [i as u8; 16];
            let in_train = result.train_samples.iter().any(|s| s.session_id == sid);
            let in_val = result
                .validation_samples
                .iter()
                .any(|s| s.session_id == sid);
            let in_test = result.test_samples.iter().any(|s| s.session_id == sid);
            let count = [in_train, in_val, in_test].iter().filter(|&&x| x).count();
            assert_eq!(count, 1, "Session {} appears in {} splits", i, count);
        }
    }

    #[test]
    fn split_no_session_leakage_across_all_subsets() {
        // Session 1 records appear in both train and validation -> leakage
        let samples: Vec<TrainingSample> = vec![
            make_sample([1u8; 16], 100),
            make_sample([1u8; 16], 200),
            make_sample([2u8; 16], 300),
            make_sample([3u8; 16], 400),
        ];
        let config = SplitConfig::default();
        let result = split_by_session(&samples, &config).unwrap();
        // All samples from session 1 go to same split, so no leakage expected here
        assert!(validate_no_session_leakage(&result));
    }

    #[test]
    fn split_validator_rejects_missing_and_duplicate_membership() {
        let samples = vec![
            make_sample([1; 16], 100),
            make_sample([2; 16], 200),
            make_sample([3; 16], 300),
        ];
        let result = split_by_session(&samples, &SplitConfig::default()).unwrap();
        let mut missing = result.clone();
        missing.session_memberships.pop();
        assert!(!validate_no_session_leakage(&missing));
        let mut duplicate = result.clone();
        duplicate
            .session_memberships
            .push(duplicate.session_memberships[0].clone());
        assert!(!validate_no_session_leakage(&duplicate));
    }

    #[test]
    fn split_validator_rejects_cross_split_and_duplicate_sample() {
        let samples = vec![
            make_sample([1; 16], 100),
            make_sample([2; 16], 200),
            make_sample([3; 16], 300),
        ];
        let result = split_by_session(&samples, &SplitConfig::default()).unwrap();
        let mut leaked = result.clone();
        let sample = leaked.train_samples[0];
        leaked.test_samples.push(sample);
        assert!(!validate_no_session_leakage(&leaked));
        let mut repeated = result.clone();
        repeated.train_samples.push(sample);
        assert!(!validate_no_session_leakage(&repeated));
    }

    #[test]
    fn split_validator_rejects_membership_count_and_identity_tampering() {
        let samples = vec![
            make_sample([1; 16], 100),
            make_sample([2; 16], 200),
            make_sample([3; 16], 300),
        ];
        let result = split_by_session(&samples, &SplitConfig::default()).unwrap();
        let mut wrong_count = result.clone();
        wrong_count.session_memberships[0].sample_count += 1;
        assert!(!validate_no_session_leakage(&wrong_count));
        let mut wrong_identity = result;
        wrong_identity.session_memberships[0].session_id = "not-the-id".into();
        assert!(!validate_no_session_leakage(&wrong_identity));
    }

    #[test]
    fn split_deterministic() {
        let samples: Vec<TrainingSample> = vec![
            make_sample([1u8; 16], 100),
            make_sample([2u8; 16], 200),
            make_sample([3u8; 16], 300),
            make_sample([4u8; 16], 400),
            make_sample([5u8; 16], 500),
        ];
        let config = SplitConfig::default();
        let result1 = split_by_session(&samples, &config).unwrap();
        let result2 = split_by_session(&samples, &config).unwrap();
        assert_eq!(result1.train_samples.len(), result2.train_samples.len());
        assert_eq!(
            result1.validation_samples.len(),
            result2.validation_samples.len()
        );
        assert_eq!(result1.test_samples.len(), result2.test_samples.len());
    }

    #[test]
    fn split_session_stays_in_one_split() {
        let samples: Vec<TrainingSample> = vec![
            make_sample([1u8; 16], 100),
            make_sample([1u8; 16], 200), // Same session, different tick
            make_sample([2u8; 16], 300),
            make_sample([3u8; 16], 400),
        ];
        let config = SplitConfig::default();
        let result = split_by_session(&samples, &config).unwrap();

        // Session 1 samples must be in the same split
        let session1_train = result
            .train_samples
            .iter()
            .filter(|s| s.session_id == [1u8; 16])
            .count();
        let session1_val = result
            .validation_samples
            .iter()
            .filter(|s| s.session_id == [1u8; 16])
            .count();
        let session1_test = result
            .test_samples
            .iter()
            .filter(|s| s.session_id == [1u8; 16])
            .count();

        assert_eq!(session1_train + session1_val + session1_test, 2);
        // Both samples from session 1 must be in the same split
        assert!(
            (session1_train == 2 && session1_val == 0 && session1_test == 0)
                || (session1_train == 0 && session1_val == 2 && session1_test == 0)
                || (session1_train == 0 && session1_val == 0 && session1_test == 2)
        );
    }

    #[test]
    fn split_ratios_sum_to_one() {
        let config = SplitConfig::default();
        assert!(
            (config.train_ratio + config.validation_ratio + config.test_ratio - 1.0).abs() < 1e-9
        );
    }
}
