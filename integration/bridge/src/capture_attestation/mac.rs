//! Domain-separated HMAC-SHA256 over canonical message bodies.
//!
//! Authenticated input is `domain || 0x00 || canonical body`, with the domain
//! fixed per message type so a tag for one message type can never verify as
//! another. Comparison is constant time.

use crate::capture_attestation::codec::{decode_hex, encode_hex};
use crate::capture_attestation::{ProtoError, ReasonCode};
use hmac::{Hmac, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

pub const DOMAIN_START: &str = "RETROCYCLES-C01-START-v1";
pub const DOMAIN_READY: &str = "RETROCYCLES-C01-READY-v1";
pub const DOMAIN_CHILD_FINAL: &str = "RETROCYCLES-C01-CHILD_FINAL-v1";

/// Length of a launcher-held key, in bytes.
pub const KEY_BYTES: usize = 32;

/// Length of an HMAC-SHA256 tag, in bytes.
pub const TAG_BYTES: usize = 32;

/// Computes a tag over `domain`, one NUL byte, and the canonical body.
pub fn compute(key: &[u8; KEY_BYTES], domain: &str, body: &[u8]) -> [u8; TAG_BYTES] {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(domain.as_bytes());
    mac.update(&[0]);
    mac.update(body);
    let tag = mac.finalize().into_bytes();
    let mut out = [0u8; TAG_BYTES];
    out.copy_from_slice(&tag);
    out
}

/// Computes a tag and returns it as lowercase hex.
pub fn compute_hex(key: &[u8; KEY_BYTES], domain: &str, body: &[u8]) -> String {
    encode_hex(&compute(key, domain, body))
}

/// Verifies a lowercase-hex tag in constant time.
pub fn verify(
    key: &[u8; KEY_BYTES],
    domain: &str,
    body: &[u8],
    expected_hex: &str,
) -> Result<(), ProtoError> {
    let expected = decode_hex(expected_hex, TAG_BYTES, "mac")?;
    let mut mac = HmacSha256::new_from_slice(key)
        .map_err(|_| ProtoError::new(ReasonCode::Mac, "HMAC key length is not accepted"))?;
    mac.update(domain.as_bytes());
    mac.update(&[0]);
    mac.update(body);
    mac.verify_slice(&expected).map_err(|_| {
        ProtoError::new(
            ReasonCode::Mac,
            format!("{domain}: HMAC-SHA256 tag does not match the canonical body"),
        )
    })
}
