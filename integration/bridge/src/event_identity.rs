//! Bounded prototype types for additive, session-scoped native event identity.
//!
//! This module does not change the existing capture formats and is not wired to
//! native callbacks yet. Sequence numbers express recorder allocation order only.

use std::sync::atomic::{AtomicU64, Ordering};

pub const MAX_EVENT_REFERENCES: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SessionId(pub [u8; 16]);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ScopedId {
    pub session: SessionId,
    pub sequence: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AllocationError {
    Exhausted,
}

/// Allocates IDs in capture order. It makes no claim about physical event order.
pub struct SessionSequence {
    session: SessionId,
    next: AtomicU64,
}

impl SessionSequence {
    pub const fn new(session: SessionId) -> Self {
        Self {
            session,
            next: AtomicU64::new(1),
        }
    }

    pub fn allocate(&self) -> Result<ScopedId, AllocationError> {
        let sequence = self
            .next
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |next| {
                next.checked_add(1)
            })
            .map_err(|_| AllocationError::Exhausted)?;
        Ok(ScopedId {
            session: self.session,
            sequence,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelationKind {
    DirectCallContext,
    IntersectedWallSegment,
    ReportedEnemyInfluence,
    ResultOfCollisionEvent,
    ConsequenceOfActionSet,
    AggregateRoundResult,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attribution {
    Direct,
    Multiple,
    Aggregate,
    Ambiguous,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentityKind {
    Action,
    Event,
    LogicalWall,
    WallSegment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TypedReference {
    pub target: ScopedId,
    pub kind: IdentityKind,
    pub relation: RelationKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventEvidence {
    pub event_id: ScopedId,
    pub generation: u64,
    pub round: u32,
    pub player_id: Option<u32>,
    pub callback_tick: u64,
    pub attribution: Attribution,
    pub references: Vec<TypedReference>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvidenceError {
    TooManyReferences,
    MissingDirectReference,
    InvalidCardinality,
    CrossSessionReference,
    InvalidAggregateRelation,
}

impl EventEvidence {
    /// Validate structural claims. This does not establish native causality.
    pub fn validate(&self) -> Result<(), EvidenceError> {
        if self.references.len() > MAX_EVENT_REFERENCES {
            return Err(EvidenceError::TooManyReferences);
        }
        if self
            .references
            .iter()
            .any(|reference| reference.target.session != self.event_id.session)
        {
            return Err(EvidenceError::CrossSessionReference);
        }
        let actions = self
            .references
            .iter()
            .filter(|reference| reference.kind == IdentityKind::Action)
            .count();
        match self.attribution {
            Attribution::Direct if actions != 1 => {
                return Err(EvidenceError::MissingDirectReference);
            }
            Attribution::Multiple if actions < 2 => {
                return Err(EvidenceError::InvalidCardinality);
            }
            Attribution::Aggregate
                if !self
                    .references
                    .iter()
                    .any(|reference| reference.relation == RelationKind::AggregateRoundResult) =>
            {
                return Err(EvidenceError::InvalidAggregateRelation);
            }
            Attribution::Ambiguous | Attribution::Unavailable if actions != 0 => {
                return Err(EvidenceError::InvalidCardinality);
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    const SESSION: SessionId = SessionId([0x5a; 16]);

    fn evidence(attribution: Attribution, references: Vec<TypedReference>) -> EventEvidence {
        EventEvidence {
            event_id: ScopedId {
                session: SESSION,
                sequence: 9,
            },
            generation: 2,
            round: 3,
            player_id: Some(4),
            callback_tick: 100,
            attribution,
            references,
        }
    }

    fn action(sequence: u64) -> TypedReference {
        TypedReference {
            target: ScopedId {
                session: SESSION,
                sequence,
            },
            kind: IdentityKind::Action,
            relation: RelationKind::DirectCallContext,
        }
    }

    #[test]
    fn allocation_is_monotonic_and_session_scoped() {
        let ids = SessionSequence::new(SESSION);
        assert_eq!(ids.allocate().unwrap().sequence, 1);
        assert_eq!(ids.allocate().unwrap().sequence, 2);
        assert_eq!(ids.allocate().unwrap().session, SESSION);
    }

    #[test]
    fn concurrent_allocation_has_no_duplicates() {
        let ids = std::sync::Arc::new(SessionSequence::new(SESSION));
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let ids = ids.clone();
                thread::spawn(move || {
                    (0..128)
                        .map(|_| ids.allocate().unwrap().sequence)
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut values: Vec<_> = threads
            .into_iter()
            .flat_map(|t| t.join().unwrap())
            .collect();
        values.sort_unstable();
        assert_eq!(values, (1..=512).collect::<Vec<_>>());
    }

    #[test]
    fn unavailable_and_ambiguous_do_not_claim_action() {
        assert!(
            evidence(Attribution::Unavailable, vec![])
                .validate()
                .is_ok()
        );
        assert!(evidence(Attribution::Ambiguous, vec![]).validate().is_ok());
        assert_eq!(
            evidence(Attribution::Ambiguous, vec![action(1)]).validate(),
            Err(EvidenceError::InvalidCardinality)
        );
    }

    #[test]
    fn direct_and_multiple_require_explicit_cardinality() {
        assert!(
            evidence(Attribution::Direct, vec![action(1)])
                .validate()
                .is_ok()
        );
        assert_eq!(
            evidence(Attribution::Direct, vec![]).validate(),
            Err(EvidenceError::MissingDirectReference)
        );
        assert!(
            evidence(Attribution::Multiple, vec![action(1), action(2)])
                .validate()
                .is_ok()
        );
    }

    #[test]
    fn aggregate_round_event_is_not_single_action() {
        let reference = TypedReference {
            target: ScopedId {
                session: SESSION,
                sequence: 12,
            },
            kind: IdentityKind::Event,
            relation: RelationKind::AggregateRoundResult,
        };
        assert!(
            evidence(Attribution::Aggregate, vec![reference])
                .validate()
                .is_ok()
        );
    }

    #[test]
    fn cross_session_reference_is_rejected() {
        let mut reference = action(1);
        reference.target.session = SessionId([0xa5; 16]);
        assert_eq!(
            evidence(Attribution::Direct, vec![reference]).validate(),
            Err(EvidenceError::CrossSessionReference)
        );
    }

    #[test]
    fn references_are_bounded() {
        let refs = (0..=MAX_EVENT_REFERENCES)
            .map(|sequence| action(sequence as u64))
            .collect();
        assert_eq!(
            evidence(Attribution::Multiple, refs).validate(),
            Err(EvidenceError::TooManyReferences)
        );
    }
}
