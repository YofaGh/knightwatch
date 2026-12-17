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

const fn pkg(crate_name: &'static str, bin_name: &'static str) -> Package {
    Package {
        crate_name,
        bin_name,
        current_version: "2.0.0",
        headless: false,
        with_helper: false,
    }
}

#[test]
fn describe_says_what_happened_and_to_restart() {
    let updated = Outcome::Updated {
        from: "2.0.0".to_string(),
        to: "2.1.0".to_string(),
    };
    assert_eq!(
        describe(&pkg("knightwatch-cli", "kwctl"), &updated),
        "Updated kwctl 2.0.0 → 2.1.0. Restart kwctl to use the new version."
    );
    assert_eq!(
        describe(&pkg("knightwatch", "knightwatch"), &updated),
        "Updated knightwatch 2.0.0 → 2.1.0. Restart knightwatch (or its service) to run the new version."
    );
    assert_eq!(
        describe(
            &pkg("knightwatch-tui", "kwtui"),
            &Outcome::UpToDate {
                version: "2.0.0".to_string()
            }
        ),
        "kwtui 2.0.0 is already up to date"
    );
}

#[test]
fn newer_compares_numerically_and_treats_odd_current_as_old() {
    assert!(newer("2.0.0", "2.1.0"));
    assert!(newer("2.0.9", "2.0.10"));
    assert!(!newer("2.0.10", "2.0.9"));
    assert!(!newer("2.1.0", "2.1.0"));
    assert!(newer("dev", "2.1.0"));
    assert!(!newer("2.0.0", "2.1.0-rc1"));
}
