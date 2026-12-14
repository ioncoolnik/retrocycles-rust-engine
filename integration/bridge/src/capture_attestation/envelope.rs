//! Launcher key envelope and the injected unprotect interface.
//!
//! The launcher never writes the raw HMAC key to disk. It writes a DPAPI
//! (current-user) protected envelope instead, and the offline verifier recovers
//! the key only through an injected [`KeyUnprotector`]. The verifier links the
//! Windows DPAPI provider on Windows and the portable [`NoKeyUnprotector`]
//! elsewhere, so a non-Windows build reports `E_KEY_UNPROTECT_UNAVAILABLE` rather
//! than pretending to hold a trust anchor it does not have.
//!
//! Two DPAPI schemes exist. [`SCHEME_DPAPI_SESSION_BOUND`] is the one the launcher
//! writes: its optional entropy is [`key_entropy`], which binds the blob to the
//! protocol label, the authenticated 16-byte session ID and the key purpose, so a
//! session-key envelope does not unprotect as a receipt-key envelope and neither
//! unprotects under another session. [`SCHEME_DPAPI_CURRENT_USER`] is the unbound
//! scheme written before that binding existed; it still decodes, but the verifier
//! serves it only through [`select_unprotector`] with legacy envelopes explicitly
//! allowed, because anyone running as the same user can mint one under a key of
//! their own choosing.
//!
//! [`SCHEME_TEST_ONLY_PLAINTEXT`] exists so the frozen vectors and the test suite
//! can exercise the whole verifier deterministically. It carries the raw key and
//! is not a trust anchor: `c01-capture-verify` refuses it unless
//! `--allow-test-key-source` is passed.
//!
//! Compatibility: the scheme string is versioned (`...-session-v1`). A future
//! binding change that cannot be expressed without altering the entropy layout
//! increments that suffix rather than reinterpreting it, so an envelope written by
//! an older launcher keeps its meaning. The bound scheme is only ever accepted
//! with the exact entropy layout it was produced under, and the unbound
//! [`SCHEME_DPAPI_CURRENT_USER`] stays readable through the legacy path.

use crate::capture_attestation::mac::KEY_BYTES;
use crate::capture_attestation::messages::SessionId;
use crate::capture_attestation::{ProtoError, ReasonCode, fail};

/// DPAPI current-user protection without session binding. Legacy captures only.
pub const SCHEME_DPAPI_CURRENT_USER: &str = "dpapi-current-user";

/// DPAPI current-user protection whose entropy is bound to the protocol label,
/// the session ID and the key purpose.
pub const SCHEME_DPAPI_SESSION_BOUND: &str = "dpapi-current-user-session-v1";

/// Raw key in the envelope. Frozen vectors and tests only.
pub const SCHEME_TEST_ONLY_PLAINTEXT: &str = "test-only-plaintext";

/// The schemes this protocol version defines.
pub const SCHEMES: [&str; 3] = [
    SCHEME_DPAPI_SESSION_BOUND,
    SCHEME_DPAPI_CURRENT_USER,
    SCHEME_TEST_ONLY_PLAINTEXT,
];

/// The fixed protocol label every DPAPI entropy starts with.
pub const KEY_ENTROPY_LABEL: &[u8] = b"RETROCYCLES-C01-LAUNCHER-KEY-v1";

/// Entropy of the unbound legacy scheme: the label alone.
///
/// The Phase 2A launcher protected its envelopes with exactly these bytes, so the
/// legacy path applies them and nothing else. Empty entropy would open no capture
/// that a shipped launcher ever wrote.
pub fn legacy_entropy() -> &'static [u8] {
    KEY_ENTROPY_LABEL
}

/// Which key an envelope holds. Part of the variance of [`key_entropy`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyPurpose {
    /// The key that authenticates START, READY and CHILD_FINAL.
    Session,
    /// The key that authenticates the launcher receipt.
    Receipt,
}

impl KeyPurpose {
    pub const fn tag(self) -> &'static [u8] {
        match self {
            KeyPurpose::Session => b"session-key",
            KeyPurpose::Receipt => b"receipt-key",
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            KeyPurpose::Session => "session-key",
            KeyPurpose::Receipt => "receipt-key",
        }
    }
}

/// What an envelope is bound to: the session it belongs to and the key it holds.
///
/// The session ID is the one the authenticated START message carries, so a
/// launcher envelope moved to another session stops opening.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyBinding {
    pub session_id: SessionId,
    pub purpose: KeyPurpose,
}

impl KeyBinding {
    pub const fn new(session_id: SessionId, purpose: KeyPurpose) -> Self {
        Self {
            session_id,
            purpose,
        }
    }

    /// The binding of a launcher's session key envelope.
    pub const fn session(session_id: SessionId) -> Self {
        Self::new(session_id, KeyPurpose::Session)
    }

    /// The binding of a launcher's receipt key envelope.
    pub const fn receipt(session_id: SessionId) -> Self {
        Self::new(session_id, KeyPurpose::Receipt)
    }
}

/// Optional DPAPI entropy: `label 0x00 session_id 0x00 purpose`.
///
/// NUL separators keep the three fields unambiguous for any label or tag that
/// could otherwise run into the next field.
pub fn key_entropy(binding: &KeyBinding) -> Vec<u8> {
    let tag = binding.purpose.tag();
    let mut entropy =
        Vec::with_capacity(KEY_ENTROPY_LABEL.len() + 1 + binding.session_id.len() + 1 + tag.len());
    entropy.extend_from_slice(KEY_ENTROPY_LABEL);
    entropy.push(0);
    entropy.extend_from_slice(&binding.session_id);
    entropy.push(0);
    entropy.extend_from_slice(tag);
    entropy
}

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

    /// A session- and purpose-bound DPAPI envelope. The blob is opaque here.
    pub fn dpapi_session_bound(blob: Vec<u8>) -> Self {
        Self::new(SCHEME_DPAPI_SESSION_BOUND, blob)
    }

    /// A DPAPI current-user envelope with no binding. Legacy captures only.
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

    /// True for the unbound scheme written before session binding existed.
    pub fn is_legacy_unbound(&self) -> bool {
        self.scheme == SCHEME_DPAPI_CURRENT_USER
    }

    /// Rejects unknown schemes and ill-formed blobs.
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
    ///
    /// `binding` is what the envelope must open under: the verifier passes the
    /// session it authenticated and the purpose the envelope is used for, and a
    /// provider that implements [`SCHEME_DPAPI_SESSION_BOUND`] rejects a blob
    /// protected under any other session or purpose.
    pub fn unprotect(
        &self,
        unprotector: &dyn KeyUnprotector,
        binding: &KeyBinding,
    ) -> Result<[u8; KEY_BYTES], ProtoError> {
        self.validate()?;
        unprotector.unprotect(&self.scheme, &self.blob, binding)
    }
}

/// Recovers the launcher key from an envelope scheme.
///
/// Implementations must not fall back to another scheme, and must not return key
/// material for a scheme they do not actually implement. A provider that
/// implements [`SCHEME_DPAPI_SESSION_BOUND`] must derive its optional entropy from
/// `binding` through [`key_entropy`], so a wrong session or purpose fails inside
/// the provider rather than after the key is returned.
pub trait KeyUnprotector {
    fn unprotect(
        &self,
        scheme: &str,
        blob: &[u8],
        binding: &KeyBinding,
    ) -> Result<[u8; KEY_BYTES], ProtoError>;

    /// Short name of the key source this provider is, for the caller's report.
    fn provider(&self) -> &'static str;
}

/// Portable default: no Windows DPAPI provider is linked.
pub struct NoKeyUnprotector;

impl KeyUnprotector for NoKeyUnprotector {
    fn unprotect(
        &self,
        scheme: &str,
        _blob: &[u8],
        _binding: &KeyBinding,
    ) -> Result<[u8; KEY_BYTES], ProtoError> {
        fail(
            ReasonCode::KeyUnprotectUnavailable,
            format!(
                "no key unprotector for \"{scheme}\": this build has no Windows DPAPI provider; \
                 run verification on the recording host, or pass --allow-test-key-source for a \
                 test-only envelope"
            ),
        )
    }

    fn provider(&self) -> &'static str {
        "none"
    }
}

/// Test-only provider for [`SCHEME_TEST_ONLY_PLAINTEXT`]. Refuses every other scheme.
///
/// The plaintext scheme carries the key itself, so there is nothing to bind: the
/// binding is accepted and ignored, and the caller has to opt in to this provider
/// explicitly.
pub struct TestOnlyPlaintextUnprotector;

impl TestOnlyPlaintextUnprotector {
    fn key_from(blob: &[u8]) -> Result<[u8; KEY_BYTES], ProtoError> {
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

impl KeyUnprotector for TestOnlyPlaintextUnprotector {
    fn unprotect(
        &self,
        scheme: &str,
        blob: &[u8],
        _binding: &KeyBinding,
    ) -> Result<[u8; KEY_BYTES], ProtoError> {
        if scheme != SCHEME_TEST_ONLY_PLAINTEXT {
            return fail(
                ReasonCode::KeyUnprotectUnavailable,
                format!("test-only provider does not implement \"{scheme}\""),
            );
        }
        Self::key_from(blob)
    }

    fn provider(&self) -> &'static str {
        "test-only-plaintext"
    }
}

#[cfg(not(windows))]
static NO_KEY_UNPROTECTOR: NoKeyUnprotector = NoKeyUnprotector;
#[cfg(not(windows))]
static TEST_ONLY_UNPROTECTOR: TestOnlyPlaintextUnprotector = TestOnlyPlaintextUnprotector;

/// The key source this build uses when the operator opts in to nothing.
///
/// On Windows that is the real DPAPI provider, so a verifier on the recording host
/// can open the envelopes its own launcher wrote. Everywhere else it is
/// [`NoKeyUnprotector`]: a portable build has no trust anchor and must not imply
/// one.
pub fn default_unprotector() -> &'static dyn KeyUnprotector {
    select_unprotector(false, false)
}

/// Resolves the provider from the operator's explicit flags.
///
/// `allow_test_key_source` admits [`SCHEME_TEST_ONLY_PLAINTEXT`] but never
/// replaces a real provider: on Windows the result still opens bound DPAPI
/// envelopes. `allow_legacy_key_envelope` admits the unbound
/// [`SCHEME_DPAPI_CURRENT_USER`] scheme, which is denied by default because a
/// same-user process can mint one under a key of its own choosing.
pub fn select_unprotector(
    allow_test_key_source: bool,
    allow_legacy_key_envelope: bool,
) -> &'static dyn KeyUnprotector {
    #[cfg(windows)]
    {
        use crate::capture_attestation::launcher::windows::DpapiUnprotector;

        // One provider type, four fixed scope combinations, so a flag can only add
        // a scope: an operator who allows legacy envelopes still verifies the
        // bound captures the current launcher writes.
        static BOUND: DpapiUnprotector = DpapiUnprotector::new();
        static BOUND_LEGACY: DpapiUnprotector = DpapiUnprotector::new().allowing_legacy();
        static BOUND_TEST_KEY: DpapiUnprotector = DpapiUnprotector::new().allowing_test_key();
        static BOUND_LEGACY_TEST_KEY: DpapiUnprotector = DpapiUnprotector::new()
            .allowing_legacy()
            .allowing_test_key();

        match (allow_test_key_source, allow_legacy_key_envelope) {
            (true, true) => &BOUND_LEGACY_TEST_KEY,
            (true, false) => &BOUND_TEST_KEY,
            (false, true) => &BOUND_LEGACY,
            (false, false) => &BOUND,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = allow_legacy_key_envelope;
        if allow_test_key_source {
            &TEST_ONLY_UNPROTECTOR
        } else {
            &NO_KEY_UNPROTECTOR
        }
    }
}
