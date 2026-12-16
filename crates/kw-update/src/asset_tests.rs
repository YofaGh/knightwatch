#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use super::*;

#[test]
fn asset_names_match_the_release_workflow() {
    assert_eq!(
        asset_name("kwctl", false, "x86_64-pc-windows-msvc"),
        "kwctl-x86_64-pc-windows-msvc.zip"
    );
    assert_eq!(
        asset_name("kwtui", false, "aarch64-apple-darwin"),
        "kwtui-aarch64-apple-darwin.tar.gz"
    );
    assert_eq!(
        asset_name("knightwatch", false, "x86_64-unknown-linux-gnu"),
        "knightwatch-x86_64-unknown-linux-gnu.tar.gz"
    );
    assert_eq!(
        asset_name("knightwatch", true, "aarch64-unknown-linux-gnu"),
        "knightwatch-headless-aarch64-unknown-linux.tar.gz"
    );
}

#[test]
fn headless_only_applies_on_linux() {
    assert_eq!(
        asset_name("knightwatch", true, "aarch64-apple-darwin"),
        "knightwatch-aarch64-apple-darwin.tar.gz"
    );
    assert_eq!(
        archive_bin_name("knightwatch", true, "x86_64-pc-windows-msvc"),
        "knightwatch.exe"
    );
}

#[test]
fn archive_bin_names() {
    assert_eq!(
        archive_bin_name("knightwatch", true, "x86_64-unknown-linux-gnu"),
        "knightwatch-headless"
    );
    assert_eq!(
        archive_bin_name("kwctl", false, "x86_64-pc-windows-msvc"),
        "kwctl.exe"
    );
    assert_eq!(
        archive_bin_name("kwtui", false, "x86_64-apple-darwin"),
        "kwtui"
    );
}

#[test]
fn this_build_has_a_release_target() {
    // Every platform the tests run on is one the release workflow builds.
    assert!(current_target().is_some());
}
