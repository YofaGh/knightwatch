use serde::Deserialize;

use crate::UpdateError;

/// `major.minor.patch`; tuple order makes `>` compare versions correctly.
pub type Version = (u64, u64, u64);

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// Exactly three dot-separated unsigned integers, so `2.1.0-rc1` is `None`.
#[must_use]
pub fn parse_version(s: &str) -> Option<Version> {
    let mut parts = s.split('.').map(|p| p.parse::<u64>().ok());
    let version = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

/// The highest stable `<crate_name>/x.y.z` tag in a GitHub releases list.
///
/// # Errors
/// `UpdateError::Network` when `releases_json` is not a releases list.
pub fn newest_tag(
    releases_json: &str,
    crate_name: &str,
) -> Result<Option<(String, Version)>, UpdateError> {
    let releases: Vec<Release> = serde_json::from_str(releases_json)
        .map_err(|e| UpdateError::Network(format!("unexpected releases list from GitHub: {e}")))?;
    let prefix = format!("{crate_name}/");
    Ok(releases
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let version = parse_version(r.tag_name.strip_prefix(&prefix)?)?;
            Some((r.tag_name, version))
        })
        .max_by_key(|(_, version)| *version))
}

#[cfg(test)]
#[path = "release_tests.rs"]
mod tests;
