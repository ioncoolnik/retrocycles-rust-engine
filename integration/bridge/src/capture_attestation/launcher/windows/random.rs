//! System randomness for session material.

use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};

use crate::capture_attestation::launcher::RandomSource;
use crate::capture_attestation::{ProtoError, ReasonCode, fail};

/// `BCryptGenRandom` with the system-preferred RNG.
pub struct BcryptRandom;

impl RandomSource for BcryptRandom {
    fn fill(&mut self, dst: &mut [u8]) -> Result<(), ProtoError> {
        if dst.is_empty() {
            return Ok(());
        }
        let len = u32::try_from(dst.len()).map_err(|_| {
            ProtoError::new(
                ReasonCode::Io,
                "random request does not fit in a u32 length",
            )
        })?;
        let status = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                dst.as_mut_ptr(),
                len,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if status < 0 {
            return fail(
                ReasonCode::Io,
                format!("BCryptGenRandom failed with NTSTATUS 0x{status:08x}"),
            );
        }
        Ok(())
    }
}
