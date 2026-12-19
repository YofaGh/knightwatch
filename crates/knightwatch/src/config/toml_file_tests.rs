#![allow(clippy::unwrap_used)]

use super::{settings::Settings, toml_file::set_update_check};

#[test]
fn set_update_check_keeps_comments_and_other_keys() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "# mine\n[api]\nport = 9000 # keep\n").unwrap();
    set_update_check(&path, false).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.contains("# mine") && text.contains("port = 9000 # keep"),
        "{text}"
    );
    let settings = Settings::parse(&text, &path).unwrap();
    assert!(!settings.update_check);
    assert_eq!(settings.api.port, 9000);
}

#[test]
fn set_update_check_replaces_an_existing_value() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "update_check = false # off for now\n").unwrap();
    set_update_check(&path, true).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        Settings::parse(&text, &path).unwrap().update_check,
        "{text}"
    );
    assert_eq!(text.matches("update_check").count(), 1, "{text}");
}

// a key added to a file that has sections must stay a top-level key
#[test]
fn set_update_check_on_a_file_with_sections_stays_top_level() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "[trackers]\ndocker = true\n").unwrap();
    set_update_check(&path, false).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let settings = Settings::parse(&text, &path).unwrap();
    assert!(!settings.update_check && settings.trackers.docker, "{text}");
}

#[test]
fn set_update_check_creates_missing_file_and_dirs() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a/b/config.toml");
    set_update_check(&path, false).unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap().trim(),
        "update_check = false"
    );
}

#[test]
fn set_update_check_on_broken_file_leaves_it_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "[api\n").unwrap();
    let err = set_update_check(&path, true).unwrap_err().to_string();
    assert!(err.contains("config.toml"), "{err}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "[api\n");
}

#[cfg(unix)]
#[test]
fn set_update_check_on_read_only_dir_says_edit_by_hand() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "# mine\n").unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
    let result = set_update_check(&path, false);
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    // root ignores the mode, so the write goes through there
    if let Err(e) = result {
        assert!(e.to_string().contains("edit it by hand"), "{e}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# mine\n");
    }
}

// dotfile managers (stow) link config.toml elsewhere: the write must go to the
// real file and keep the link. Skipped where links can't be made (Windows
// without developer mode).
#[test]
fn set_update_check_writes_through_a_symlink() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real.toml");
    let link = dir.path().join("config.toml");
    std::fs::write(&real, "# mine\n").unwrap();
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(&real, &link);
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(&real, &link);
    if made.is_err() {
        return;
    }
    set_update_check(&link, false).unwrap();
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    let text = std::fs::read_to_string(&real).unwrap();
    assert!(
        text.contains("# mine") && text.contains("update_check = false"),
        "{text}"
    );
}
