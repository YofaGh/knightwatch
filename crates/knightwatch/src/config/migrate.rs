use serde::Deserialize;
use std::path::Path;

use super::{secrets::Secrets, store::write_atomically, toml_file::set_update_check};
use crate::prelude::*;

#[derive(Debug, PartialEq, Eq)]
pub enum Migration {
    NothingToDo,
    Migrated,
    SkippedSecretsExist,
}

/// Moves an old `config.json` into `secrets.json` (tokens, webhook urls) and
/// `config.toml` (`update_check`, only when off). `config.json` is deleted only
/// after both writes succeed; on any error it stays, so the next start retries.
pub fn migrate_legacy(legacy: &Path, secrets: &Path, config_toml: &Path) -> Result<Migration> {
    if !legacy.exists() {
        return Ok(Migration::NothingToDo);
    }
    if secrets.exists() {
        warn!("config.json left in place: secrets.json already exists");
        return Ok(Migration::SkippedSecretsExist);
    }
    let read_err = |e: &dyn std::fmt::Display| Error::Config(format!("{}: {e}", legacy.display()));
    let text = std::fs::read_to_string(legacy).map_err(|e| read_err(&e))?;
    let value: serde_json::Value = serde_json::from_str(&text).map_err(|e| read_err(&e))?;
    let old = Secrets::deserialize(&value).map_err(|e| read_err(&e))?;

    // the toml first: if it fails, no secrets.json exists and the next start retries
    if value.get("update_check") == Some(&serde_json::Value::Bool(false)) {
        set_update_check(config_toml, false)?;
    }
    let json = serde_json::to_string_pretty(&old)
        .map_err(|e| Error::Config(format!("Failed to serialize secrets: {e}")))?;
    write_atomically(secrets, json.as_bytes(), true)
        .map_err(|e| Error::Config(format!("{}: {e}", secrets.display())))?;
    std::fs::remove_file(legacy).map_err(|e| read_err(&e))?;
    info!("moved {} to {}", legacy.display(), secrets.display());
    Ok(Migration::Migrated)
}

/// The tokens in an old `config.json` while `secrets.json` doesn't exist yet:
/// a migration that keeps failing (say a read-only `config.toml`) must not
/// leave the bots and webhooks without them.
pub fn legacy_secrets(legacy: &Path, secrets: &Path) -> Option<Secrets> {
    if secrets.exists() {
        return None;
    }
    let text = std::fs::read_to_string(legacy).ok()?;
    serde_json::from_str(&text).ok()
}
