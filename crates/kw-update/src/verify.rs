use sha2::{Digest, Sha256};

use crate::UpdateError;

/// Checks `data` against a `sha256sum`-style file (`<hex>  <name>`).
///
/// # Errors
/// `UpdateError::Checksum` when the file holds no digest or it doesn't match.
pub fn verify_sha256(data: &[u8], sha_file: &str) -> Result<(), UpdateError> {
    let expected = sha_file
        .split_whitespace()
        .next()
        .filter(|t| t.len() == 64 && t.chars().all(|c| c.is_ascii_hexdigit()))
        .ok_or_else(|| UpdateError::Checksum("the .sha256 file holds no SHA-256 digest".into()))?;
    let actual = format!("{:x}", Sha256::digest(data));
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(UpdateError::Checksum(format!(
            "download has SHA-256 {actual}, release says {}",
            expected.to_ascii_lowercase()
        )))
    }
}

#[cfg(test)]
#[path = "verify_tests.rs"]
mod tests;
