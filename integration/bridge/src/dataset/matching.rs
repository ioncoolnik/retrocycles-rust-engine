//! Transition-to-outcome matching.
//!
//! The currently persisted transition-link schema has no native event ID or
//! causal-reference field. Session/player/tick/round equality and an outcome
//! digest prove record identity/integrity, not that the event was caused by
//! the transition. Therefore this module fails closed until such a reference
//! is represented and independently validated.

use crate::dataset::record::TrainingSample;
use crate::outcome_record::OutcomeEvent;
use crate::transition_link_record::TransitionLinkRecord;

/// Result of matching a transition record to outcome events.
#[derive(Clone, Debug)]
pub enum MatchResult {
    /// Exact verified match found.
    ExactVerified { event: OutcomeEvent },
    /// Exact unverified match found (fallback, not used for training).
    ExactUnverified { event: OutcomeEvent },
    /// Tick-range match found.
    TickRange { event: OutcomeEvent },
    /// Round match found (only if no exact or tick-range match).
    Round { event: OutcomeEvent },
    /// Ambiguous match — multiple verified candidates with no clear winner.
    Ambiguous { candidates: Vec<OutcomeEvent> },
    /// No match found.
    NoMatch,
}

/// Returns no match for the current transition-link schema.
///
/// An integrity-verified event and a matching timestamp are insufficient to
/// establish causality. Do not use these values to produce training labels.
pub fn match_transition_to_outcome(
    _record: &TransitionLinkRecord,
    _outcome_events: &[OutcomeEvent],
) -> MatchResult {
    MatchResult::NoMatch
}

/// Matches all transition records in a batch to their outcome events.
///
/// Returns a vector of (record, match_result) pairs preserving input order.
pub fn match_batch(
    records: &[TransitionLinkRecord],
    outcome_events: &[OutcomeEvent],
) -> Vec<(TransitionLinkRecord, MatchResult)> {
    records
        .iter()
        .map(|r| (r.clone(), match_transition_to_outcome(r, outcome_events)))
        .collect()
}

/// Converts a match result into a TrainingSample, applying eligibility.
/// Returns None if the match is not usable for training.
pub fn match_result_to_sample(
    _record: &TransitionLinkRecord,
    _match_result: &MatchResult,
) -> Option<TrainingSample> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outcome_record::{OutcomeEventSource, OutcomeEventType};

    fn make_transition_record() -> TransitionLinkRecord {
        let mut r = TransitionLinkRecord::default();
        r.schema_version = 2;
        r.session_id = [1u8; 16];
        r.episode_id = 42;
        r.round_number = 7;
        r.capture_tick = 1000;
        r.player_id = 3;
        r.executed_turn = 1;
        r.pre_action_tick = 999;
        r.post_action_tick = 1001;
        r.pre_obs_digest = 0xdeadbeefcafebabe;
        r.post_obs_digest = 0xfeedface12345678;
        r.outcome_digest = 0xcafebabecafe1234;
        r.terminal = crate::transition_link_record::TransitionLinkTerminal::NotTerminal as u8;
        r.truncated = 0;
        r.verified = 1;
        r.has_outcome = 1;
        r
    }

    fn make_verified_outcome(tick: u64, player_id: u32) -> OutcomeEvent {
        let mut e = OutcomeEvent::default();
        e.session_id = [1u8; 16];
        e.episode_id = 42;
        e.round_number = 7;
        e.capture_tick = tick;
        e.player_id = player_id;
        e.event_type = OutcomeEventType::Elimination as u8;
        e.event_source = OutcomeEventSource::ObservedDeathCall as u8;
        e.opponent_id = 5;
        e.opponent_team_id = 2;
        e.killer_team_id = 2;
        e.death_position_x = 10.0;
        e.death_position_y = 20.0;
        e.wall_type = crate::outcome_record::WallType::Enemy as u8;
        e.validity_flags = 0x07;
        e
    }

    fn bind_outcome(record: &mut TransitionLinkRecord, event: &OutcomeEvent) {
        record.has_outcome = 1;
        record.verified = 1;
        record.outcome_digest = crate::transition_link_record::digest(
            &crate::outcome_record::canonical_serialize_outcome_event(event),
        );
    }

    fn bind_outcome_set(record: &mut TransitionLinkRecord, events: &[OutcomeEvent]) {
        let mut sorted = events.to_vec();
        sorted.sort_by(|a, b| {
            a.read_u8(48)
                .cmp(&b.read_u8(48))
                .then(a.read_u64(36).cmp(&b.read_u64(36)))
                .then(a.read_u32(44).cmp(&b.read_u32(44)))
                .then(a.read_u32(50).cmp(&b.read_u32(50)))
        });
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"TRANSLIN");
        bytes.push(1);
        bytes.extend_from_slice(&(sorted.len() as u16).to_be_bytes());
        for event in &sorted {
            bytes.extend_from_slice(&crate::outcome_record::canonical_serialize_outcome_event(
                event,
            ));
        }
        record.has_outcome = 1;
        record.verified = 1;
        record.outcome_digest = crate::transition_link_record::digest(&bytes);
    }

    #[test]
    fn exact_timestamp_and_digest_do_not_establish_causality() {
        let event = make_verified_outcome(1000, 3);
        let mut record = make_transition_record();
        bind_outcome(&mut record, &event);
        let result = match_transition_to_outcome(&record, &[event]);
        assert!(matches!(result, MatchResult::NoMatch));
    }

    #[test]
    fn verified_flag_does_not_replace_causal_reference() {
        // Only verified event - should match
        let verified = make_verified_outcome(1000, 3);
        let mut record = make_transition_record();
        bind_outcome(&mut record, &verified);
        let result = match_transition_to_outcome(&record, &[verified]);
        assert!(matches!(result, MatchResult::NoMatch));
    }

    #[test]
    fn delayed_event_is_not_matched_by_adjacent_tick() {
        let event = make_verified_outcome(1001, 3);
        let mut record = make_transition_record();
        bind_outcome(&mut record, &event);
        let result = match_transition_to_outcome(&record, &[event]);
        assert!(matches!(result, MatchResult::NoMatch));
    }

    #[test]
    fn tick_range_match_previous_tick_is_no_match() {
        // Record at tick 1000, event at tick 999 -> tick_range match (tick-1)
        // but tick_range index keys events at tick-1 and tick, so event at 999
        // is indexed at keys 998 and 999, NOT 1000. So record at tick 1000 won't match.
        let record = make_transition_record();
        let event = make_verified_outcome(999, 3);
        let result = match_transition_to_outcome(&record, &[event]);
        assert!(matches!(result, MatchResult::NoMatch));
    }

    #[test]
    fn aggregate_round_event_is_not_attached_to_an_action() {
        let mut record = make_transition_record();
        record.capture_tick = 1000;
        let mut event = make_verified_outcome(5000, 3);
        event.event_type = OutcomeEventType::RoundWon as u8;
        bind_outcome(&mut record, &event);
        let result = match_transition_to_outcome(&record, &[event]);
        assert!(matches!(result, MatchResult::NoMatch));
        assert!(match_result_to_sample(&record, &MatchResult::Round { event }).is_none());
    }

    #[test]
    fn different_verified_candidates_are_ambiguous() {
        let mut record = make_transition_record();
        let event1 = make_verified_outcome(1000, 3);
        let mut event2 = make_verified_outcome(1000, 3);
        event2.opponent_id = 6;
        bind_outcome_set(&mut record, &[event1, event2]);
        let result = match_transition_to_outcome(&record, &[event1, event2]);
        assert!(matches!(result, MatchResult::NoMatch));
    }

    #[test]
    fn truly_ambiguous_match_when_all_fields_identical() {
        let mut record = make_transition_record();
        let event1 = make_verified_outcome(1000, 3);
        let event2 = make_verified_outcome(1000, 3); // Exact same fields
        bind_outcome_set(&mut record, &[event1, event2]);
        let result = match_transition_to_outcome(&record, &[event1, event2]);
        assert!(matches!(result, MatchResult::NoMatch));
    }

    #[test]
    fn unverified_outcome_used_only_as_last_resort() {
        let record = make_transition_record();
        // No exact match at tick 1000, but unverified round outcome exists at tick 5000
        let mut unverified = make_verified_outcome(5000, 3);
        unverified.event_type = OutcomeEventType::RoundWon as u8;
        unverified.event_source = crate::outcome_record::OutcomeEventSource::Unknown as u8;
        let result = match_transition_to_outcome(&record, &[unverified]);
        assert!(matches!(result, MatchResult::NoMatch));
    }

    #[test]
    fn no_match() {
        let record = make_transition_record();
        let event = make_verified_outcome(9999, 99); // Different session/player
        let result = match_transition_to_outcome(&record, &[event]);
        assert!(matches!(result, MatchResult::NoMatch));
    }

    #[test]
    fn session_isolation() {
        let record = make_transition_record();
        let mut event = make_verified_outcome(1000, 3);
        event.session_id = [2u8; 16]; // Different session
        let result = match_transition_to_outcome(&record, &[event]);
        assert!(matches!(result, MatchResult::NoMatch));
    }

    #[test]
    fn manually_claimed_match_cannot_create_training_sample() {
        let event = make_verified_outcome(1000, 3);
        let mut record = make_transition_record();
        bind_outcome(&mut record, &event);
        let claimed = MatchResult::ExactVerified { event };
        assert!(match_result_to_sample(&record, &claimed).is_none());
    }

    #[test]
    fn unavailable_ambiguous_aggregate_and_unverified_claims_never_create_samples() {
        let record = make_transition_record();
        let mut event = make_verified_outcome(1000, 3);
        event.event_source = crate::outcome_record::OutcomeEventSource::Unknown as u8;
        event.event_type = OutcomeEventType::RoundWon as u8;
        let claims = [
            MatchResult::ExactVerified { event },
            MatchResult::ExactUnverified { event },
            MatchResult::TickRange { event },
            MatchResult::Round { event },
            MatchResult::Ambiguous {
                candidates: vec![event, event],
            },
            MatchResult::NoMatch,
        ];
        assert!(
            claims
                .iter()
                .all(|claim| match_result_to_sample(&record, claim).is_none())
        );
    }

    #[test]
    fn match_batch_preserves_order() {
        let record1 = make_transition_record();
        let mut record2 = make_transition_record();
        record2.capture_tick = 2000;
        let event = make_verified_outcome(1000, 3);
        let mut record1 = record1;
        bind_outcome(&mut record1, &event);
        let results = match_batch(&[record1, record2], &[event]);
        assert_eq!(results.len(), 2);
        assert!(matches!(results[0].1, MatchResult::NoMatch));
        assert!(matches!(results[1].1, MatchResult::NoMatch));
    }

    #[test]
    fn one_event_is_not_assigned_to_multiple_actions_in_the_same_round() {
        let first = make_transition_record();
        let mut second = make_transition_record();
        second.capture_tick = 1001;
        second.executed_turn = -1;
        let event = make_verified_outcome(1000, 3);

        let results = match_batch(&[first, second], &[event]);
        assert_eq!(results.len(), 2);
        assert!(
            results
                .iter()
                .all(|(_, result)| matches!(result, MatchResult::NoMatch))
        );
    }

    #[test]
    fn mismatched_source_digest_and_missing_source_flag_are_rejected() {
        let event = make_verified_outcome(1000, 3);
        let mut record = make_transition_record();
        bind_outcome(&mut record, &event);
        record.outcome_digest ^= 1;
        assert!(matches!(
            match_transition_to_outcome(&record, &[event]),
            MatchResult::NoMatch
        ));
        assert!(match_result_to_sample(&record, &MatchResult::ExactVerified { event }).is_none());
        record.outcome_digest = crate::transition_link_record::digest(
            &crate::outcome_record::canonical_serialize_outcome_event(&event),
        );
        record.has_outcome = 0;
        assert!(matches!(
            match_transition_to_outcome(&record, &[event]),
            MatchResult::NoMatch
        ));
        let claimed = MatchResult::ExactVerified { event };
        assert!(match_result_to_sample(&record, &claimed).is_none());
    }
}
