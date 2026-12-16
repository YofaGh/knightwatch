#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use super::*;

const HELLO: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

#[test]
fn matching_digest_passes_in_any_case_and_line_ending() {
    assert!(verify_sha256(b"hello", &format!("{HELLO}  kwctl.zip\r\n")).is_ok());
    assert!(verify_sha256(b"hello", &HELLO.to_uppercase()).is_ok());
}

#[test]
fn mismatch_empty_and_garbage_fail() {
    assert!(matches!(
        verify_sha256(b"hellO", &format!("{HELLO}  x")),
        Err(UpdateError::Checksum(_))
    ));
    assert!(matches!(
        verify_sha256(b"hello", ""),
        Err(UpdateError::Checksum(_))
    ));
    assert!(matches!(
        verify_sha256(b"hello", "<html>Not Found</html>"),
        Err(UpdateError::Checksum(_))
    ));
}
