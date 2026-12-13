//! Eligibility enforcement for dataset construction (Stage 2).
//!
//! Implements the six approved eligibility rules E1–E6 from the accepted
//! Step 8A architecture. Each rule is evaluated independently and
//! rejection reasons are preserved for transparent reporting.
//!
//! Rules:
//!   E1 — Verified outcome status: sample must have has_outcome == 1
//!   E2 — Non-truncated source data: sample must not be truncated
//!   E3 — Valid transition and observation linkage: valid tick range,
//!        valid session ID, valid player ID, valid executed turn
//!   E4 — Valid session provenance: non-zero session ID
//!   E5 — Valid action and outcome information: valid executed turn,
//!        valid observation digests
//!   E6 — Valid record integrity: valid schema version, valid terminal,
//!        no missing mandatory provenance

pub use crate::dataset::record::{EligibilityResult, RejectionReason, TrainingSample};
use crate::transition_link_record::TransitionLinkTerminal;

/// Evaluates all six eligibility rules (E1–E6) for a training sample.
///
/// Returns an `EligibilityResult` with the rejection reason if the
/// sample is not eligible. Rules are evaluated in order and the first
/// failing rule determines the rejection reason.
pub fn evaluate_eligibility(sample: &TrainingSample) -> EligibilityResult {
    // E1 — Verified outcome status
    if sample.has_outcome == 0 {
        return EligibilityResult {
            eligible: false,
            rejection_reason: RejectionReason::NoVerifiedOutcome,
        };
    }
    if sample.outcome_event_type > crate::outcome_record::OutcomeEventType::SessionInterrupted as u8
        || sample.outcome_event_source
            > crate::outcome_record::OutcomeEventSource::DerivedRoundEnd as u8
        || sample.wall_type > crate::outcome_record::WallType::Unknown as u8
        || sample.validity_flags == 0
        || sample.validity_flags & !0x07 != 0
        || !sample.death_position_x.is_finite()
        || !sample.death_position_y.is_finite()
    {
        return EligibilityResult {
            eligible: false,
            rejection_reason: RejectionReason::InvalidOutcomeEventType,
        };
    }
    if sample.verified != 1 {
        return EligibilityResult {
            eligible: false,
            rejection_reason: RejectionReason::UnverifiedTransition,
        };
    }

    // E2 — Non-truncated source data
    if sample.truncated == 1 {
        return EligibilityResult {
            eligible: false,
            rejection_reason: RejectionReason::Truncated,
        };
    }

    // E3 — Valid transition and observation linkage
    if sample.post_action_tick < sample.pre_action_tick {
        return EligibilityResult {
            eligible: false,
            rejection_reason: RejectionReason::InvalidTickRange,
        };
    }
    if sample.session_id == [0u8; 16] {
        return EligibilityResult {
            eligible: false,
            rejection_reason: RejectionReason::InvalidSessionId,
        };
    }
    if sample.player_id == 0 {
        return EligibilityResult {
            eligible: false,
            rejection_reason: RejectionReason::InvalidPlayerId,
        };
    }
    if sample.executed_turn == i32::MIN {
        return EligibilityResult {
            eligible: false,
            rejection_reason: RejectionReason::InvalidExecutedTurn,
        };
    }

    // E4 — Valid session provenance (already covered by session_id check in E3)
    // E4 is subsumed by E3's session ID check

    // E5 — Valid action and outcome information
    if sample.pre_obs_digest == 0 || sample.post_obs_digest == 0 {
        return EligibilityResult {
            eligible: false,
            rejection_reason: RejectionReason::MissingObservationDigest,
        };
    }

    // E6 — Valid record integrity
    if sample.schema_version != 1 && sample.schema_version != 2 {
        return EligibilityResult {
            eligible: false,
            rejection_reason: RejectionReason::InvalidSchemaVersion,
        };
    }
    if sample.terminal > TransitionLinkTerminal::Unknown as u8 {
        return EligibilityResult {
            eligible: false,
            rejection_reason: RejectionReason::InvalidTerminal,
        };
    }
    if sample.has_outcome == 1 && sample.outcome_digest == 0 {
        // Verified outcome with zero FNV-1a digest is allowed (D1 edge case),
        // but we record it as a note rather than rejection
    }

    if !sample.verification_state().has_valid_content_integrity() {
        return EligibilityResult {
            eligible: false,
            rejection_reason: RejectionReason::InvalidSampleIntegrity,
        };
    }

    // DATASETv2 carries self-authenticated fields only. Native session-bound
    // causal evidence and a trusted data-origin policy are not represented.
    EligibilityResult {
        eligible: false,
        rejection_reason: RejectionReason::MissingIndependentCausalEvidence,
    }
}

/// Evaluates eligibility for a collection of samples and returns
/// statistics for each rejection reason.
pub fn evaluate_batch(samples: &[TrainingSample]) -> (Vec<TrainingSample>, Vec<RejectionReason>) {
    let mut eligible = Vec::new();
    let mut rejections = Vec::new();

    for sample in samples {
        let result = evaluate_eligibility(sample);
        if result.eligible {
            eligible.push(*sample); // TrainingSample is Copy
        } else {
            rejections.push(result.rejection_reason);
        }
    }

    (eligible, rejections)
}

/// Counts rejection reasons into a histogram.
pub fn rejection_histogram(
    rejections: &[RejectionReason],
) -> [u64; crate::dataset::record::REJECTION_REASON_COUNT] {
    let mut counts = [0u64; crate::dataset::record::REJECTION_REASON_COUNT];
    for reason in rejections {
        let idx = *reason as usize;
        if idx < counts.len() {
            counts[idx] += 1;
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::record::TrainingSample;
    use crate::transition_link_record::TransitionLinkRecord;
    use crate::transition_link_record::TransitionLinkTerminal;

    fn make_eligible_sample() -> TrainingSample {
        let mut link = TransitionLinkRecord {
            schema_version: 2,
            session_id: [1u8; 16],
            episode_id: 42,
            round_number: 7,
            capture_tick: 1000,
            player_id: 3,
            executed_turn: 1,
            pre_action_tick: 999,
            post_action_tick: 1001,
            pre_obs_digest: 0xdeadbeefcafebabe,
            post_obs_digest: 0xfeedface12345678,
            outcome_digest: 0xcafebabecafe1234,
            terminal: TransitionLinkTerminal::NotTerminal as u8,
            truncated: 0,
            verified: 1,
            has_outcome: 1,
            ..TransitionLinkRecord::default()
        };

        let event = crate::outcome_record::OutcomeEvent {
            session_id: link.session_id,
            episode_id: link.episode_id,
            round_number: link.round_number,
            capture_tick: link.capture_tick,
            player_id: link.player_id,
            event_type: crate::outcome_record::OutcomeEventType::Elimination as u8,
            event_source: crate::outcome_record::OutcomeEventSource::ObservedDeathCall as u8,
            validity_flags: crate::outcome_record::VALID_POSITION,
            ..crate::outcome_record::OutcomeEvent::default()
        };
        link.outcome_digest = crate::transition_link_record::digest(
            &crate::outcome_record::canonical_serialize_outcome_event(&event),
        );
        let mut sample = TrainingSample::from_link_record(&link, Some(&event)).unwrap();
        sample.link_digest = TrainingSample::compute_link_digest(&sample);
        sample
    }

    #[test]
    fn self_verified_sample_still_lacks_independent_training_evidence() {
        let sample = make_eligible_sample();
        let result = evaluate_eligibility(&sample);
        assert!(!result.eligible);
        assert_eq!(
            result.rejection_reason,
            RejectionReason::MissingIndependentCausalEvidence
        );
    }

    #[test]
    fn e1_no_verified_outcome_rejected() {
        let mut sample = make_eligible_sample();
        sample.has_outcome = 0;
        let result = evaluate_eligibility(&sample);
        assert!(!result.eligible);
        assert_eq!(result.rejection_reason, RejectionReason::NoVerifiedOutcome);
    }

    #[test]
    fn e2_truncated_rejected() {
        let mut sample = make_eligible_sample();
        sample.truncated = 1;
        let result = evaluate_eligibility(&sample);
        assert!(!result.eligible);
        assert_eq!(result.rejection_reason, RejectionReason::Truncated);
    }

    #[test]
    fn e3_invalid_tick_range_rejected() {
        let mut sample = make_eligible_sample();
        sample.post_action_tick = 500;
        sample.pre_action_tick = 1000;
        let result = evaluate_eligibility(&sample);
        assert!(!result.eligible);
        assert_eq!(result.rejection_reason, RejectionReason::InvalidTickRange);
    }

    #[test]
    fn e3_zero_session_id_rejected() {
        let mut sample = make_eligible_sample();
        sample.session_id = [0u8; 16];
        let result = evaluate_eligibility(&sample);
        assert!(!result.eligible);
        assert_eq!(result.rejection_reason, RejectionReason::InvalidSessionId);
    }

    #[test]
    fn e3_zero_player_id_rejected() {
        let mut sample = make_eligible_sample();
        sample.player_id = 0;
        let result = evaluate_eligibility(&sample);
        assert!(!result.eligible);
        assert_eq!(result.rejection_reason, RejectionReason::InvalidPlayerId);
    }

    #[test]
    fn e3_unknown_executed_turn_rejected() {
        let mut sample = make_eligible_sample();
        sample.executed_turn = i32::MIN;
        let result = evaluate_eligibility(&sample);
        assert!(!result.eligible);
        assert_eq!(
            result.rejection_reason,
            RejectionReason::InvalidExecutedTurn
        );
    }

    #[test]
    fn e5_missing_observation_digest_rejected() {
        let mut sample = make_eligible_sample();
        sample.pre_obs_digest = 0;
        let result = evaluate_eligibility(&sample);
        assert!(!result.eligible);
        assert_eq!(
            result.rejection_reason,
            RejectionReason::MissingObservationDigest
        );
    }

    #[test]
    fn e5_post_obs_digest_zero_rejected() {
        let mut sample = make_eligible_sample();
        sample.post_obs_digest = 0;
        let result = evaluate_eligibility(&sample);
        assert!(!result.eligible);
        assert_eq!(
            result.rejection_reason,
            RejectionReason::MissingObservationDigest
        );
    }

    #[test]
    fn e6_invalid_schema_version_rejected() {
        let mut sample = make_eligible_sample();
        sample.schema_version = 99;
        let result = evaluate_eligibility(&sample);
        assert!(!result.eligible);
        assert_eq!(
            result.rejection_reason,
            RejectionReason::InvalidSchemaVersion
        );
    }

    #[test]
    fn e6_invalid_terminal_rejected() {
        let mut sample = make_eligible_sample();
        sample.terminal = 255;
        let result = evaluate_eligibility(&sample);
        assert!(!result.eligible);
        assert_eq!(result.rejection_reason, RejectionReason::InvalidTerminal);
    }

    #[test]
    fn e1_takes_precedence_over_e2() {
        let mut sample = make_eligible_sample();
        sample.has_outcome = 0;
        sample.truncated = 1;
        let result = evaluate_eligibility(&sample);
        assert!(!result.eligible);
        assert_eq!(result.rejection_reason, RejectionReason::NoVerifiedOutcome);
    }

    #[test]
    fn batch_evaluation() {
        let eligible_sample = make_eligible_sample();
        let mut truncated_sample = make_eligible_sample();
        truncated_sample.truncated = 1;
        let mut no_outcome_sample = make_eligible_sample();
        no_outcome_sample.has_outcome = 0;

        let samples = vec![eligible_sample, truncated_sample, no_outcome_sample];
        let (accepted, rejected) = evaluate_batch(&samples);

        assert!(accepted.is_empty());
        assert_eq!(rejected.len(), 3);
        assert_eq!(
            rejected[0],
            RejectionReason::MissingIndependentCausalEvidence
        );
        assert_eq!(rejected[1], RejectionReason::Truncated);
        assert_eq!(rejected[2], RejectionReason::NoVerifiedOutcome);
    }

    #[test]
    fn rejection_histogram_counts() {
        let rejections = vec![
            RejectionReason::NoVerifiedOutcome,
            RejectionReason::NoVerifiedOutcome,
            RejectionReason::Truncated,
        ];
        let counts = rejection_histogram(&rejections);
        assert_eq!(counts[RejectionReason::NoVerifiedOutcome as usize], 2);
        assert_eq!(counts[RejectionReason::Truncated as usize], 1);
        assert_eq!(counts[RejectionReason::Eligible as usize], 0);
    }

    #[test]
    fn zero_digest_mismatch_is_rejected_by_integrity_check() {
        let mut sample = make_eligible_sample();
        sample.outcome_digest = 0;
        sample.has_outcome = 1;
        let result = evaluate_eligibility(&sample);
        assert!(!result.eligible);
        assert_eq!(
            result.rejection_reason,
            RejectionReason::InvalidSampleIntegrity
        );
    }
}
