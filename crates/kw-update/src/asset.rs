/// The release target this binary was built for, if the release workflow builds it.
#[must_use]
pub const fn current_target() -> Option<&'static str> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("x86_64-unknown-linux-gnu")
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some("aarch64-unknown-linux-gnu")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("x86_64-apple-darwin")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("aarch64-apple-darwin")
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("x86_64-pc-windows-msvc")
    } else {
        None
    }
}

fn is_linux(target: &str) -> bool {
    target.ends_with("-unknown-linux-gnu")
}

/// Release asset file name, as `.github/workflows/_release.yml` names it.
#[must_use]
pub fn asset_name(bin: &str, headless: bool, target: &str) -> String {
    if headless && is_linux(target) {
        let arch = target.trim_end_matches("-gnu");
        format!("{bin}-headless-{arch}.tar.gz")
    } else if target.ends_with("-windows-msvc") {
        format!("{bin}-{target}.zip")
    } else {
        format!("{bin}-{target}.tar.gz")
    }
}

/// The binary's file name inside that asset.
#[must_use]
pub fn archive_bin_name(bin: &str, headless: bool, target: &str) -> String {
    if headless && is_linux(target) {
        format!("{bin}-headless")
    } else if target.ends_with("-windows-msvc") {
        format!("{bin}.exe")
    } else {
        bin.to_string()
    }
}

#[cfg(test)]
#[path = "asset_tests.rs"]
mod tests;
