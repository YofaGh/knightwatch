#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::fs;

use super::*;

#[test]
fn homebrew_and_dev_builds_are_refused() {
    assert!(matches!(
        check_location(
            Path::new("/opt/homebrew/Cellar/knightwatch-cli/2.0.0/bin/kwctl"),
            "knightwatch-cli"
        ),
        Err(UpdateError::Homebrew(c)) if c == "knightwatch-cli"
    ));
    assert!(matches!(
        check_location(
            Path::new("/src/knightwatch/target/debug/kwtui"),
            "knightwatch-tui"
        ),
        Err(UpdateError::DevBuild)
    ));
    assert!(matches!(
        check_location(
            Path::new("/src/knightwatch/target/x86_64-pc-windows-msvc/release/kwtui"),
            "knightwatch-tui"
        ),
        Err(UpdateError::DevBuild)
    ));
    assert!(check_location(Path::new("/home/u/.cargo/bin/kwtui"), "knightwatch-tui").is_ok());
    assert!(check_location(Path::new("/home/u/target/kwtui"), "knightwatch-tui").is_ok());
}

#[test]
fn stage_writes_helper_only_when_one_is_already_installed() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("knightwatch-headless");
    fs::write(&exe, b"old server").unwrap();

    let staged = stage(&exe, b"new server", Some(b"new helper")).unwrap();
    assert!(staged.helper.is_none());
    assert_eq!(staged.bin.parent(), Some(dir.path()));
    assert_eq!(fs::read(&staged.bin).unwrap(), b"new server");
    assert_eq!(fs::read(&exe).unwrap(), b"old server");
    discard(&staged);
    assert!(!staged.bin.exists());

    let helper = dir.path().join(HELPER);
    fs::write(&helper, b"old helper").unwrap();
    let staged = stage(&exe, b"new server", Some(b"new helper")).unwrap();
    let (temp, target) = staged.helper.clone().unwrap();
    assert_eq!(target, helper);
    assert_eq!(temp.parent(), Some(dir.path()));
    assert_eq!(fs::read(&temp).unwrap(), b"new helper");
    // Nothing is swapped until `swap`.
    assert_eq!(fs::read(&helper).unwrap(), b"old helper");
    discard(&staged);
    assert!(!temp.exists());
}

#[test]
fn stage_fails_cleanly_when_the_folder_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("gone").join("kwctl");
    assert!(matches!(
        stage(&exe, b"new", None),
        Err(UpdateError::Io { .. })
    ));
}

#[test]
fn stage_removes_the_binary_when_the_helper_write_fails() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("knightwatch");
    fs::write(&exe, b"old").unwrap();
    fs::write(dir.path().join(HELPER), b"old helper").unwrap();
    // A folder where the helper's temp file should go makes that write fail.
    fs::create_dir(temp_path(&dir.path().join(HELPER))).unwrap();

    assert!(matches!(
        stage(&exe, b"new", Some(b"new helper")),
        Err(UpdateError::Io { .. })
    ));
    assert!(!temp_path(&exe).exists());
}
