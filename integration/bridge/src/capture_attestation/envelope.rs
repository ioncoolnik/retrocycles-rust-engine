//! Launcher key envelope and the injected unprotect interface.
//!
//! The launcher never writes the raw HMAC key to disk. It writes a DPAPI
//! (current-user) protected envelope instead, and the offline verifier recovers
//! the key only through an injected [`KeyUnprotector`]. This crate ships no
//! Windows DPAPI provider: `CryptUnprotectData` belongs to the Windows stage of
//! the protocol, so a portable build reports `E_KEY_UNPROTECT_UNAVAILABLE` rather
//! than pretending to hold a trust anchor it does not have.
//!
//! [`SCHEME_TEST_ONLY_PLAINTEXT`] exists so the frozen vectors and the test suite
//! can exercise the whole verifier deterministically. It carries the raw key and
//! is not a trust anchor: `c01-capture-verify` refuses it unless
//! `--allow-test-key-source` is passed, and the report records the key source it
//! actually used.

use crate::capture_attestation::mac::KEY_BYTES;
use crate::capture_attestation::{ProtoError, ReasonCode, fail};

/// DPAPI current-user protection. Windows stage only.
pub const SCHEME_DPAPI_CURRENT_USER: &str = "dpapi-current-user";

/// Raw key in the envelope. Frozen vectors and tests only.
pub const SCHEME_TEST_ONLY_PLAINTEXT: &str = "test-only-plaintext";

/// The schemes this protocol version defines.
pub const SCHEMES: [&str; 2] = [SCHEME_DPAPI_CURRENT_USER, SCHEME_TEST_ONLY_PLAINTEXT];

/// A protected key as it appears in launcher evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyEnvelope {
    scheme: String,
    blob: Vec<u8>,
}

impl KeyEnvelope {
    pub fn new(scheme: impl Into<String>, blob: Vec<u8>) -> Self {
        Self {
            scheme: scheme.into(),
            blob,
        }
    }

    /// A DPAPI current-user envelope. The blob is opaque to this crate.
    pub fn dpapi_current_user(blob: Vec<u8>) -> Self {
        Self::new(SCHEME_DPAPI_CURRENT_USER, blob)
    }

    /// Raw-key envelope for the frozen vectors and tests only.
    pub fn test_only_plaintext(key: &[u8; KEY_BYTES]) -> Self {
        Self::new(SCHEME_TEST_ONLY_PLAINTEXT, key.to_vec())
    }

    pub fn scheme(&self) -> &str {
        &self.scheme
    }

    pub fn blob(&self) -> &[u8] {
        &self.blob
    }

    /// Rejects unknown schemes and empty blobs.
    pub fn validate(&self) -> Result<(), ProtoError> {
        if !SCHEMES.contains(&self.scheme.as_str()) {
            return fail(
                ReasonCode::EvidenceSchema,
                format!("key_envelope: unknown scheme \"{}\"", self.scheme),
            );
        }
        if self.blob.is_empty() {
            return fail(ReasonCode::EvidenceSchema, "key_envelope: blob is empty");
        }
        if self.scheme == SCHEME_TEST_ONLY_PLAINTEXT && self.blob.len() != KEY_BYTES {
            return fail(
                ReasonCode::EvidenceSchema,
                format!(
                    "key_envelope: test-only plaintext blob is {} bytes, expected {KEY_BYTES}",
                    self.blob.len()
                ),
            );
        }
        Ok(())
    }

    /// Recovers the key through the injected unprotector.
    pub fn unprotect(
        &self,
        unprotector: &dyn KeyUnprotector,
    ) -> Result<[u8; KEY_BYTES], ProtoError> {
        self.validate()?;
        unprotector.unprotect(&self.scheme, &self.blob)
    }
}

/// Recovers the launcher key from an envelope scheme.
///
/// Implementations must not fall back to another scheme, and must not return key
/// material for a scheme they do not actually implement.
pub trait KeyUnprotector {
    fn unprotect(&self, scheme: &str, blob: &[u8]) -> Result<[u8; KEY_BYTES], ProtoError>;
}

/// Portable default: no Windows DPAPI provider is linked.
pub struct NoKeyUnprotector;

impl KeyUnprotector for NoKeyUnprotector {
    fn unprotect(&self, scheme: &str, _blob: &[u8]) -> Result<[u8; KEY_BYTES], ProtoError> {
        fail(
            ReasonCode::KeyUnprotectUnavailable,
            format!(
                "no key unprotector for \"{scheme}\": this build has no Windows DPAPI provider; \
                 run verification on the recording host, or pass --allow-test-key-source for a \
                 test-only envelope"
            ),
        )
    }
}

/// Test-only provider for [`SCHEME_TEST_ONLY_PLAINTEXT`]. Refuses every other scheme.
pub struct TestOnlyPlaintextUnprotector;

impl KeyUnprotector for TestOnlyPlaintextUnprotector {
    fn unprotect(&self, scheme: &str, blob: &[u8]) -> Result<[u8; KEY_BYTES], ProtoError> {
        if scheme != SCHEME_TEST_ONLY_PLAINTEXT {
            return fail(
                ReasonCode::KeyUnprotectUnavailable,
                format!("test-only provider does not implement \"{scheme}\""),
            );
        }
        if blob.len() != KEY_BYTES {
            return fail(
                ReasonCode::KeyUnprotect,
                format!(
                    "test-only plaintext blob is {} bytes, expected {KEY_BYTES}",
                    blob.len()
                ),
            );
        }
        let mut key = [0u8; KEY_BYTES];
        key.copy_from_slice(blob);
        Ok(key)
    }
}
