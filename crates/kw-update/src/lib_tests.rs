#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use super::*;

#[test]
fn errors_read_as_the_spec_words_them() {
    let http = |status| UpdateError::Http {
        url: "u".to_string(),
        status,
    };
    assert_eq!(
        http(403).to_string(),
        "GitHub refused the request (HTTP 403), likely rate-limited; try again later"
    );
    assert_eq!(http(404).to_string(), "HTTP 404 from u");
    assert_eq!(
        UpdateError::Homebrew("knightwatch-cli".to_string()).to_string(),
        "installed by Homebrew; run: brew upgrade YofaGh/tap/knightwatch-cli"
    );
    let denied = UpdateError::Io {
        path: PathBuf::from("/usr/bin/kwctl"),
        source: io::Error::from(io::ErrorKind::PermissionDenied),
    };
    assert_eq!(
        denied.to_string(),
        "cannot write /usr/bin/kwctl: permission denied; re-run with sudo"
    );
}
