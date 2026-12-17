//! Replaces the running Knightwatch binary with its newest GitHub release.
//! Never prints: callers show the returned outcome or error themselves.

use std::{fmt, fs, io, path::PathBuf};

mod asset;
mod extract;
mod install;
mod release;
mod verify;

const RELEASES_URL: &str = "https://api.github.com/repos/YofaGh/knightwatch/releases?per_page=100";
const DOWNLOAD_URL: &str = "https://github.com/YofaGh/knightwatch/releases/download";

/// The binary being updated: its release tag prefix, file names and build.
#[derive(Debug, Clone, Copy)]
pub struct Package {
    /// Tag prefix, e.g. `knightwatch-cli` for `knightwatch-cli/2.0.0`.
    pub crate_name: &'static str,
    pub bin_name: &'static str,
    pub current_version: &'static str,
    /// knightwatch built without the `screenshot` feature.
    pub headless: bool,
    /// Also replace `kw-systemd-helper` next to the binary (knightwatch on Linux).
    pub with_helper: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    UpToDate { version: String },
    Updated { from: String, to: String },
}

/// One line for the user about `outcome`.
#[must_use]
pub fn describe(pkg: &Package, outcome: &Outcome) -> String {
    let bin = pkg.bin_name;
    match outcome {
        Outcome::UpToDate { version } => format!("{bin} {version} is already up to date"),
        Outcome::Updated { from, to } if pkg.crate_name == "knightwatch" => format!(
            "Updated {bin} {from} → {to}. Restart knightwatch (or its service) to run the new version."
        ),
        Outcome::Updated { from, to } => {
            format!("Updated {bin} {from} → {to}. Restart {bin} to use the new version.")
        }
    }
}

fn network(url: &str) -> impl FnOnce(reqwest::Error) -> UpdateError + '_ {
    move |e| UpdateError::Network(format!("cannot reach {url}: {e}"))
}

async fn get(client: &reqwest::Client, url: &str) -> Result<reqwest::Response, UpdateError> {
    let response = client.get(url).send().await.map_err(network(url))?;
    let status = response.status();
    if status.is_success() {
        Ok(response)
    } else {
        Err(UpdateError::Http {
            url: url.to_string(),
            status: status.as_u16(),
        })
    }
}

/// Replaces the running binary with the newest release of `pkg`, verified
/// against the release's `.sha256`. The new version runs after a restart.
///
/// # Errors
/// Any `UpdateError`; the install on disk is unchanged unless every file was
/// downloaded, verified and staged.
pub async fn update(pkg: &Package) -> Result<Outcome, UpdateError> {
    let exe = std::env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|source| UpdateError::Io {
            path: PathBuf::from(pkg.bin_name),
            source,
        })?;
    install::check_location(&exe, pkg.crate_name)?;

    let client = reqwest::Client::builder()
        .user_agent("kw-update")
        .build()
        .map_err(network(RELEASES_URL))?;
    let releases = get(&client, RELEASES_URL)
        .await?
        .text()
        .await
        .map_err(network(RELEASES_URL))?;
    let (tag, latest) = release::newest_tag(&releases, pkg.crate_name)?
        .ok_or_else(|| UpdateError::NoRelease(pkg.crate_name.to_string()))?;
    // An unparseable current version is treated as older than any release.
    if release::parse_version(pkg.current_version).is_some_and(|current| current >= latest) {
        return Ok(Outcome::UpToDate {
            version: pkg.current_version.to_string(),
        });
    }

    let target = asset::current_target().ok_or(UpdateError::UnsupportedPlatform)?;
    let asset = asset::asset_name(pkg.bin_name, pkg.headless, target);
    let url = format!("{DOWNLOAD_URL}/{tag}/{asset}");
    let archive = get(&client, &url)
        .await?
        .bytes()
        .await
        .map_err(network(&url))?;
    let sha_url = format!("{url}.sha256");
    let sha_file = get(&client, &sha_url)
        .await?
        .text()
        .await
        .map_err(network(&sha_url))?;
    verify::verify_sha256(&archive, &sha_file)?;

    let is_zip = target.ends_with("-windows-msvc");
    let bin_name = asset::archive_bin_name(pkg.bin_name, pkg.headless, target);
    let bin = extract::extract_file(&archive, is_zip, &bin_name)?
        .ok_or(UpdateError::MissingFile(bin_name))?;
    let helper = if pkg.with_helper && target.ends_with("-linux-gnu") {
        extract::extract_file(&archive, is_zip, install::HELPER)?
    } else {
        None
    };

    let staged = install::stage(&exe, &bin, helper.as_deref())?;
    install::swap(&staged)?;
    let (major, minor, patch) = latest;
    Ok(Outcome::Updated {
        from: pkg.current_version.to_string(),
        to: format!("{major}.{minor}.{patch}"),
    })
}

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
