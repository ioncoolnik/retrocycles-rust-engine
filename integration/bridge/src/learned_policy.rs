//! Inference for the learned PPO policy, loaded from the RCW1 weight format.
//!
//! The forward pass mirrors the Python evaluation path exactly: shared 64-64
//! tanh body over the 121-value observation, greedy argmax over the 3 logits
//! with numpy's lowest-index tie-break (`evaluate_policies._learned`). See
//! `docs/rust-inference-integration-design.md`. The deterministic planner stays
//! the fallback: any parse failure or non-finite input hands the decision back
//! to the caller, which routes it to the planner.

use std::fmt;

const MAGIC: &[u8; 4] = b"RCW1";
const FORMAT_VERSION: u32 = 1;

/// The exported checkpoint's shape: 121-value observation (97 ABI core + 4
/// slots x 6 opponent features), 64-64 tanh body, 3 actions.
pub const OBSERVATION_DIM: usize = 121;
pub const HIDDEN_DIM: usize = 64;
pub const ACTIONS: usize = 3;

/// Why an RCW1 blob or observation was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyError {
    TooShort { len: usize },
    BadMagic,
    BadVersion { got: u32 },
    BadShape { got: (usize, usize, usize) },
    Truncated,
    TrailingBytes { extra: usize },
    NonFiniteWeight,
    NonFiniteObservation,
    NonFiniteOutput,
    WrongObservationDim { got: usize },
}

impl fmt::Display for PolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort { len } => write!(f, "blob is {len} bytes, header needs 20"),
            Self::BadMagic => write!(f, "blob does not start with RCW1"),
            Self::BadVersion { got } => write!(f, "format version {got} != {FORMAT_VERSION}"),
            Self::BadShape { got } => write!(
                f,
                "blob shape {:?} != ({OBSERVATION_DIM}, {HIDDEN_DIM}, {ACTIONS})",
                got
            ),
            Self::Truncated => write!(f, "blob ends before the weight tensors do"),
            Self::TrailingBytes { extra } => write!(f, "{extra} trailing bytes after the tensors"),
            Self::NonFiniteWeight => write!(f, "weight tensors contain a non-finite value"),
            Self::NonFiniteObservation => write!(f, "observation contains a non-finite value"),
            Self::NonFiniteOutput => write!(f, "forward pass produced a non-finite logit"),
            Self::WrongObservationDim { got } => {
                write!(
                    f,
                    "observation has {got} values, expected {OBSERVATION_DIM}"
                )
            }
        }
    }
}

impl std::error::Error for PolicyError {}

/// Parsed weights in row-major layout, ready for the dot products in
/// [`LearnedPolicy::decide`].
#[derive(Debug, Clone, PartialEq)]
pub struct LearnedPolicy {
    w1: Vec<f32>, // OBSERVATION_DIM x HIDDEN_DIM
    b1: Vec<f32>, // HIDDEN_DIM
    w2: Vec<f32>, // HIDDEN_DIM x HIDDEN_DIM
    b2: Vec<f32>, // HIDDEN_DIM
    w3: Vec<f32>, // HIDDEN_DIM x ACTIONS
    b3: Vec<f32>, // ACTIONS
}

fn read_u32(blob: &[u8], offset: usize) -> Option<u32> {
    blob.get(offset..offset + 4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
}

fn take_f32s(blob: &[u8], offset: &mut usize, count: usize) -> Result<Vec<f32>, PolicyError> {
    let end = offset
        .checked_add(count * 4)
        .ok_or(PolicyError::Truncated)?;
    let slice = blob.get(*offset..end).ok_or(PolicyError::Truncated)?;
    *offset = end;
    Ok(slice
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
        .collect())
}

impl LearnedPolicy {
    /// Parse and validate a serialized RCW1 blob. Shape is checked against the
    /// constants above so a mismatched checkpoint is refused at load, not at
    /// the first decision.
    pub fn parse(blob: &[u8]) -> Result<Self, PolicyError> {
        if blob.len() < 20 {
            return Err(PolicyError::TooShort { len: blob.len() });
        }
        if &blob[..4] != MAGIC {
            return Err(PolicyError::BadMagic);
        }
        let version = read_u32(blob, 4).unwrap();
        if version != FORMAT_VERSION {
            return Err(PolicyError::BadVersion { got: version });
        }
        let obs_dim = read_u32(blob, 8).unwrap() as usize;
        let hidden = read_u32(blob, 12).unwrap() as usize;
        let actions = read_u32(blob, 16).unwrap() as usize;
        if (obs_dim, hidden, actions) != (OBSERVATION_DIM, HIDDEN_DIM, ACTIONS) {
            return Err(PolicyError::BadShape {
                got: (obs_dim, hidden, actions),
            });
        }

        let mut offset = 20;
        let w1 = take_f32s(blob, &mut offset, obs_dim * hidden)?;
        let b1 = take_f32s(blob, &mut offset, hidden)?;
        let w2 = take_f32s(blob, &mut offset, hidden * hidden)?;
        let b2 = take_f32s(blob, &mut offset, hidden)?;
        let w3 = take_f32s(blob, &mut offset, hidden * actions)?;
        let b3 = take_f32s(blob, &mut offset, actions)?;
        if offset != blob.len() {
            return Err(PolicyError::TrailingBytes {
                extra: blob.len() - offset,
            });
        }
        if w1
            .iter()
            .chain(&w2)
            .chain(&w3)
            .chain(&b1)
            .chain(&b2)
            .chain(&b3)
            .any(|v| !v.is_finite())
        {
            return Err(PolicyError::NonFiniteWeight);
        }
        Ok(Self {
            w1,
            b1,
            w2,
            b2,
            w3,
            b3,
        })
    }

    /// Greedy argmax over the logits, the same action
    /// `model.predict(obs, deterministic=True)` returns in Python. `obs` must
    /// be the 121-value encoded observation; a wrong length or a non-finite
    /// value is an error, and the caller falls back to the planner.
    pub fn decide(&self, obs: &[f32]) -> Result<usize, PolicyError> {
        if obs.len() != OBSERVATION_DIM {
            return Err(PolicyError::WrongObservationDim { got: obs.len() });
        }
        if obs.iter().any(|v| !v.is_finite()) {
            return Err(PolicyError::NonFiniteObservation);
        }
        let mut h1 = vec![0f32; HIDDEN_DIM];
        for (j, hj) in h1.iter_mut().enumerate() {
            let mut sum = self.b1[j];
            for (i, &xi) in obs.iter().enumerate() {
                sum += xi * self.w1[i * HIDDEN_DIM + j];
            }
            *hj = sum.tanh();
        }
        let mut h2 = vec![0f32; HIDDEN_DIM];
        for (j, hj) in h2.iter_mut().enumerate() {
            let mut sum = self.b2[j];
            for (i, &hi) in h1.iter().enumerate() {
                sum += hi * self.w2[i * HIDDEN_DIM + j];
            }
            *hj = sum.tanh();
        }
        let mut best_action = 0usize;
        let mut best_logit = f32::NEG_INFINITY;
        let logits = self.logits(&h2);
        if logits.iter().any(|logit| !logit.is_finite()) {
            // A divergent forward pass must not silently read as action 0.
            return Err(PolicyError::NonFiniteOutput);
        }
        for (a, logit) in logits.into_iter().enumerate() {
            // Strictly greater keeps numpy's lowest-index tie-break.
            if logit > best_logit {
                best_logit = logit;
                best_action = a;
            }
        }
        Ok(best_action)
    }

    fn logits(&self, h2: &[f32]) -> [f32; ACTIONS] {
        let mut out_arr = [0f32; ACTIONS];
        for (a, out_a) in out_arr.iter_mut().enumerate() {
            let mut sum = self.b3[a];
            for (i, &hi) in h2.iter().enumerate() {
                sum += hi * self.w3[i * ACTIONS + a];
            }
            *out_a = sum;
        }
        out_arr
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOB: &[u8] = include_bytes!("learned_policy_fixtures/policy-seed101-rcw1.bin");
    const GOLDEN: &str = include_str!("learned_policy_fixtures/policy-seed101-golden-subset.txt");

    #[test]
    fn parses_the_exported_checkpoint_blob() {
        let policy = LearnedPolicy::parse(BLOB).expect("exported blob must parse");
        let obs = [0f32; OBSERVATION_DIM];
        // Any finite observation yields a valid action index.
        let action = policy.decide(&obs).expect("finite obs must decide");
        assert!(action < ACTIONS);
    }

    #[test]
    fn rejects_broken_blobs_with_the_documented_error() {
        assert_eq!(
            LearnedPolicy::parse(&BLOB[..8]),
            Err(PolicyError::TooShort { len: 8 })
        );

        let mut bad_magic = BLOB.to_vec();
        bad_magic[..4].copy_from_slice(b"XCW1");
        assert_eq!(LearnedPolicy::parse(&bad_magic), Err(PolicyError::BadMagic));

        let mut bad_version = BLOB.to_vec();
        bad_version[4] = 9;
        assert_eq!(
            LearnedPolicy::parse(&bad_version),
            Err(PolicyError::BadVersion { got: 9 })
        );

        let mut bad_shape = BLOB.to_vec();
        bad_shape[8] = 99; // observation_dim
        let got = (99, HIDDEN_DIM, ACTIONS);
        assert_eq!(
            LearnedPolicy::parse(&bad_shape),
            Err(PolicyError::BadShape { got })
        );

        assert_eq!(
            LearnedPolicy::parse(&BLOB[..100]),
            Err(PolicyError::Truncated)
        );
        assert_eq!(
            LearnedPolicy::parse(&[BLOB, &[0, 0, 0, 0]].concat()),
            Err(PolicyError::TrailingBytes { extra: 4 })
        );
    }

    #[test]
    fn rejects_non_finite_inputs() {
        let policy = LearnedPolicy::parse(BLOB).unwrap();
        let mut obs = vec![0f32; OBSERVATION_DIM];
        obs[3] = f32::NAN;
        assert_eq!(policy.decide(&obs), Err(PolicyError::NonFiniteObservation));
        assert_eq!(
            policy.decide(&[0f32; 97]),
            Err(PolicyError::WrongObservationDim { got: 97 })
        );
    }

    #[test]
    fn replays_the_golden_vectors_from_the_real_checkpoint() {
        let policy = LearnedPolicy::parse(BLOB).expect("exported blob must parse");
        for (i, line) in GOLDEN.lines().filter(|l| !l.trim().is_empty()).enumerate() {
            let values: Vec<&str> = line.split_whitespace().collect();
            assert_eq!(values.len(), OBSERVATION_DIM + 1, "vector {i} layout");
            let obs: Vec<f32> = values[..OBSERVATION_DIM]
                .iter()
                .map(|v| v.parse::<f32>().unwrap())
                .collect();
            let expected: usize = values[OBSERVATION_DIM].parse().unwrap();
            let got = policy
                .decide(&obs)
                .unwrap_or_else(|e| panic!("vector {i}: {e}"));
            assert_eq!(got, expected, "vector {i} action mismatch");
        }
    }

    #[test]
    fn argmax_takes_the_lowest_index_on_ties() {
        // Hand-built blob: zero weights, zero biases -> all logits equal, so
        // numpy semantics pick action 0.
        let mut blob = Vec::new();
        blob.extend_from_slice(MAGIC);
        blob.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        blob.extend_from_slice(&(OBSERVATION_DIM as u32).to_le_bytes());
        blob.extend_from_slice(&(HIDDEN_DIM as u32).to_le_bytes());
        blob.extend_from_slice(&(ACTIONS as u32).to_le_bytes());
        let push_f32s = |blob: &mut Vec<u8>, values: &[f32]| {
            for v in values {
                blob.extend_from_slice(&v.to_le_bytes());
            }
        };
        push_f32s(&mut blob, &vec![0f32; OBSERVATION_DIM * HIDDEN_DIM]);
        push_f32s(&mut blob, &vec![0f32; HIDDEN_DIM]);
        push_f32s(&mut blob, &vec![0f32; HIDDEN_DIM * HIDDEN_DIM]);
        push_f32s(&mut blob, &vec![0f32; HIDDEN_DIM]);
        push_f32s(&mut blob, &vec![0f32; HIDDEN_DIM * ACTIONS]);
        push_f32s(&mut blob, &vec![0f32; ACTIONS]);
        let policy = LearnedPolicy::parse(&blob).unwrap();
        assert_eq!(policy.decide(&[0f32; OBSERVATION_DIM]), Ok(0));
    }
}
