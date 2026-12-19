#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use super::{
    migrate::{Migration, legacy_secrets, migrate_legacy},
    secrets::Secrets,
    settings::Settings,
};

struct Files {
    _dir: tempfile::TempDir,
    legacy: PathBuf,
    secrets: PathBuf,
    toml: PathBuf,
}

fn files(legacy: Option<&str>) -> Files {
    let dir = tempfile::tempdir().unwrap();
    let f = Files {
        legacy: dir.path().join("config.json"),
        secrets: dir.path().join("secrets.json"),
        toml: dir.path().join("config.toml"),
        _dir: dir,
    };
    if let Some(text) = legacy {
        std::fs::write(&f.legacy, text).unwrap();
    }
    f
}

fn migrate(f: &Files) -> crate::prelude::Result<Migration> {
    migrate_legacy(&f.legacy, &f.secrets, &f.toml)
}

fn read_secrets(path: &Path) -> Secrets {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn moves_tokens_webhooks_and_update_check_then_deletes_legacy() {
    let f = files(Some(
        r#"{"telegram_token":"t","slack_bot_token":"b","slack_app_token":"a","webhook_urls":["https://h"],"update_check":false}"#,
    ));
    assert_eq!(migrate(&f).unwrap(), Migration::Migrated);
    let s = read_secrets(&f.secrets);
    assert_eq!(s.telegram_token.as_deref(), Some("t"));
    assert_eq!(s.slack_bot_token.as_deref(), Some("b"));
    assert_eq!(s.slack_app_token.as_deref(), Some("a"));
    assert_eq!(s.webhook_urls, vec!["https://h"]);
    let toml = std::fs::read_to_string(&f.toml).unwrap();
    assert!(!Settings::parse(&toml, &f.toml).unwrap().update_check);
    assert!(!f.legacy.exists());
}

#[test]
fn update_check_true_does_not_create_config_toml() {
    let f = files(Some(r#"{"telegram_token":"t","update_check":true}"#));
    assert_eq!(migrate(&f).unwrap(), Migration::Migrated);
    assert!(!f.toml.exists());
    assert_eq!(
        read_secrets(&f.secrets).telegram_token.as_deref(),
        Some("t")
    );
}

#[test]
fn update_check_false_keeps_an_existing_config_toml() {
    let f = files(Some(r#"{"update_check":false}"#));
    std::fs::write(&f.toml, "# mine\n[api]\nport = 9000\n").unwrap();
    assert_eq!(migrate(&f).unwrap(), Migration::Migrated);
    let toml = std::fs::read_to_string(&f.toml).unwrap();
    let settings = Settings::parse(&toml, &f.toml).unwrap();
    assert!(
        !settings.update_check && settings.api.port == 9000,
        "{toml}"
    );
    assert!(toml.contains("# mine"), "{toml}");
}

#[test]
fn existing_secrets_leaves_everything_untouched() {
    let legacy = r#"{"telegram_token":"old","update_check":false}"#;
    let f = files(Some(legacy));
    std::fs::write(&f.secrets, r#"{"telegram_token":"new"}"#).unwrap();
    assert_eq!(migrate(&f).unwrap(), Migration::SkippedSecretsExist);
    assert_eq!(std::fs::read_to_string(&f.legacy).unwrap(), legacy);
    assert_eq!(
        std::fs::read_to_string(&f.secrets).unwrap(),
        r#"{"telegram_token":"new"}"#
    );
    assert!(!f.toml.exists());
}

#[test]
fn failed_toml_write_keeps_legacy() {
    let f = files(Some(r#"{"telegram_token":"t","update_check":false}"#));
    std::fs::write(&f.toml, "[api\n").unwrap();
    assert!(migrate(&f).is_err());
    assert!(f.legacy.exists());
    assert!(!f.secrets.exists());
}

#[test]
fn unreadable_legacy_is_kept() {
    let f = files(Some("{not json"));
    let err = migrate(&f).unwrap_err().to_string();
    assert!(err.contains("config.json"), "{err}");
    assert!(f.legacy.exists() && !f.secrets.exists());
}

#[test]
fn missing_legacy_is_nothing_to_do() {
    let f = files(None);
    assert_eq!(migrate(&f).unwrap(), Migration::NothingToDo);
    assert!(!f.secrets.exists() && !f.toml.exists());
}

#[cfg(unix)]
#[test]
fn migrated_secrets_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let f = files(Some(r#"{"telegram_token":"t"}"#));
    migrate(&f).unwrap();
    let mode = std::fs::metadata(&f.secrets).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

// a migration that keeps failing (e.g. a read-only config.toml) must not
// leave the bots and webhooks without their tokens
#[test]
fn failed_migration_still_offers_the_legacy_tokens() {
    let f = files(Some(
        r#"{"telegram_token":"t","webhook_urls":["https://h"],"update_check":false}"#,
    ));
    std::fs::write(&f.toml, "[api\n").unwrap();
    assert!(migrate(&f).is_err());
    let s = legacy_secrets(&f.legacy, &f.secrets).unwrap();
    assert_eq!(s.telegram_token.as_deref(), Some("t"));
    assert_eq!(s.webhook_urls, vec!["https://h"]);
}

#[test]
fn legacy_tokens_are_not_used_once_secrets_exist() {
    let f = files(Some(r#"{"telegram_token":"old"}"#));
    std::fs::write(&f.secrets, r#"{"telegram_token":"new"}"#).unwrap();
    assert!(legacy_secrets(&f.legacy, &f.secrets).is_none());
}

#[test]
fn no_legacy_file_offers_nothing() {
    let f = files(None);
    assert!(legacy_secrets(&f.legacy, &f.secrets).is_none());
}
