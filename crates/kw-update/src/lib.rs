//! Replaces the running Knightwatch binary with its newest GitHub release.
//! Never prints: callers show the returned outcome or error themselves.

use std::{fmt, io, path::PathBuf};

pub mod asset;
pub mod extract;
pub mod install;
pub mod release;
pub mod verify;

#[derive(Debug)]
pub enum UpdateError {
    Network(String),
    Http {
        url: String,
        status: u16,
    },
    /// Crate name with no stable release.
    NoRelease(String),
    UnsupportedPlatform,
    Checksum(String),
    Archive(String),
    /// File expected inside the release archive.
    MissingFile(String),
    /// Crate name, for the `brew upgrade` hint.
    Homebrew(String),
    DevBuild,
    Io {
        path: PathBuf,
        source: io::Error,
    },
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(msg) | Self::Archive(msg) => f.write_str(msg),
            Self::Http { status: 403, .. } => f.write_str(
                "GitHub refused the request (HTTP 403), likely rate-limited; try again later",
            ),
            Self::Http { url, status } => write!(f, "HTTP {status} from {url}"),
            Self::NoRelease(krate) => write!(f, "no release found for {krate}"),
            Self::UnsupportedPlatform => f.write_str("no release build for this platform"),
            Self::Checksum(msg) => write!(f, "checksum check failed: {msg}"),
            Self::MissingFile(name) => write!(f, "release archive has no {name}"),
            Self::Homebrew(krate) => {
                write!(
                    f,
                    "installed by Homebrew; run: brew upgrade YofaGh/tap/{krate}"
                )
            }
            Self::DevBuild => {
                f.write_str("this is a development build; rebuild it with cargo instead")
            }
            Self::Io { path, source } if source.kind() == io::ErrorKind::PermissionDenied => {
                write!(
                    f,
                    "cannot write {}: permission denied; re-run with sudo",
                    path.display()
                )
            }
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
        }
    }
}

impl std::error::Error for UpdateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
