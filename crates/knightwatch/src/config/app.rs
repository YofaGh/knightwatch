use clap::{CommandFactory, FromArgMatches};
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

use super::{
    args::{CliArgs, Command, ConfigAction, ConfigField, UsersAction},
    secrets::Secrets,
    settings::Settings,
    store::JsonStore,
    users::Users,
};
use crate::prelude::*;

static SETTINGS: OnceLock<Settings> = OnceLock::new();
static SECRETS: OnceLock<Secrets> = OnceLock::new();
// unset when no config directory could be found and `--config` wasn't given
static CONFIG_PATH: OnceLock<PathBuf> = OnceLock::new();

/// The server settings: `config.toml` with the flags typed on the command line applied.
#[allow(clippy::expect_used)]
pub fn get_settings() -> &'static Settings {
    SETTINGS.get().expect("Settings not initialized")
}

/// Bot tokens and stored webhook urls, from `secrets.json`.
#[allow(clippy::expect_used)]
pub fn get_secrets() -> &'static Secrets {
    SECRETS.get().expect("Secrets not initialized")
}

/// The `config.toml` in use; the app writes `update_check` back to it.
pub fn config_path() -> Result<&'static Path> {
    CONFIG_PATH.get().map(PathBuf::as_path).ok_or_else(|| {
        Error::Config("could not determine the config directory; use --config".to_string())
    })
}

/// Parses the command line, loads the settings and secrets, and returns the
/// parsed flags: the subcommand and `--webhook` urls are read from them.
pub fn init_config() -> Result<CliArgs> {
    let matches = CliArgs::command().get_matches();
    let args = CliArgs::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    let mut legacy = None;
    if let Ok(path) = Settings::path(&args) {
        // before the settings are read, so a migrated `update_check` counts now
        legacy = migrate_config_json(&path);
        let _ = CONFIG_PATH.set(path);
    }
    let settings = match Settings::load(&args, &matches) {
        Ok((settings, _path)) => settings,
        // a broken config.toml must not block `update` or `config set`
        Err(e) if args.command.is_some() => {
            warn!("{e}; using the defaults");
            let mut settings = Settings::default();
            settings.apply_matches(&matches);
            settings
        }
        Err(e) => return Err(e),
    };
    for warning in settings.idle_command_flags() {
        warn!("{warning}");
    }
    let already = || Error::Config("Config already initialized".to_string());
    SETTINGS.set(settings).map_err(|_| already())?;
    let secrets = match legacy {
        Some(secrets) => secrets,
        None => Secrets::load()?,
    };
    SECRETS.set(secrets).map_err(|_| already())?;
    Ok(args)
}

/// Moves an old `config.json` over; a failure is logged and retried next start.
/// Returns its tokens when the move failed, so they still work this run.
fn migrate_config_json(config_toml: &Path) -> Option<Secrets> {
    let (Some(legacy), Some(secrets)) = (
        super::paths::config_file_path("config.json"),
        Secrets::path(),
    ) else {
        return None;
    };
    let e = super::migrate::migrate_legacy(&legacy, &secrets, config_toml).err()?;
    warn!(
        "could not move config.json to secrets.json and config.toml: {e}; \
         using the tokens and webhook urls in config.json for this run"
    );
    super::migrate::legacy_secrets(&legacy, &secrets)
}

pub async fn handle_command(command: &Command) -> Result<()> {
    match command {
        Command::Config { action } => handle_config_action(action),
        Command::Users { action } => handle_users_action(action),
        Command::Update => update().await,
    }
}

#[allow(clippy::print_stdout)]
fn handle_config_action(action: &ConfigAction) -> Result<()> {
    match action {
        ConfigAction::Get { field } => {
            let secrets = get_secrets();
            match field {
                ConfigField::TelegramToken { .. } => match &secrets.telegram_token {
                    Some(t) => println!("telegram_token = {t}"),
                    None => println!("telegram_token is not set"),
                },
                ConfigField::SlackBotToken { .. } => match &secrets.slack_bot_token {
                    Some(t) => println!("slack_bot_token = {t}"),
                    None => println!("slack_bot_token is not set"),
                },
                ConfigField::SlackAppToken { .. } => match &secrets.slack_app_token {
                    Some(t) => println!("slack_app_token = {t}"),
                    None => println!("slack_app_token is not set"),
                },
                ConfigField::WebhookUrls { .. } => {
                    if secrets.webhook_urls.is_empty() {
                        println!("no webhook_urls configured");
                    } else {
                        for url in &secrets.webhook_urls {
                            println!("webhook_url = {url}");
                        }
                    }
                }
                ConfigField::UpdateCheck { .. } => {
                    println!("update_check = {}", get_settings().update_check);
                }
            }
        }
        ConfigAction::Set { field } => {
            let mut secrets = Secrets::load()?;
            match field {
                ConfigField::UpdateCheck { value: Some(_) } if cfg!(feature = "container") => {
                    return Err(Error::Other(crate::update::IN_CONTAINER.to_string()));
                }
                ConfigField::UpdateCheck { value: Some(on) } => {
                    let path = config_path()?;
                    super::toml_file::set_update_check(path, *on)?;
                    println!("update_check set to {on} in {}.", path.display());
                }
                ConfigField::UpdateCheck { value: None } => {
                    println!("No action: provide true or false.");
                }
                ConfigField::TelegramToken { value, clear } => {
                    if *clear {
                        secrets.telegram_token = None;
                        secrets.save()?;
                        println!("telegram_token cleared.");
                    } else if value.is_some() {
                        secrets.telegram_token.clone_from(value);
                        secrets.save()?;
                        println!("telegram_token updated.");
                    } else {
                        println!("No action: provide a value or --clear.");
                    }
                }
                ConfigField::SlackBotToken { value, clear } => {
                    set_token(
                        &mut secrets,
                        "slack_bot_token",
                        |p| &mut p.slack_bot_token,
                        value.as_ref(),
                        *clear,
                    )?;
                }
                ConfigField::SlackAppToken { value, clear } => {
                    set_token(
                        &mut secrets,
                        "slack_app_token",
                        |p| &mut p.slack_app_token,
                        value.as_ref(),
                        *clear,
                    )?;
                }
                ConfigField::WebhookUrls { add, remove, clear } => {
                    if *clear {
                        secrets.webhook_urls.clear();
                        println!("webhook_urls cleared.");
                    } else {
                        for url in remove {
                            if secrets.webhook_urls.contains(url) {
                                secrets.webhook_urls.retain(|u| u != url);
                                println!("webhook_url removed: {url}");
                            } else {
                                println!("webhook_url not found: {url}");
                            }
                        }
                        for url in add {
                            match crate::webhook::WebhookTarget::parse(url) {
                                Ok(_) => {
                                    if secrets.webhook_urls.contains(url) {
                                        println!("webhook_url already exists: {url}");
                                    } else {
                                        secrets.webhook_urls.push(url.clone());
                                        println!("webhook_url added: {url}");
                                    }
                                }
                                Err(e) => {
                                    println!("webhook_url invalid, not added: {url} ({e})");
                                }
                            }
                        }
                    }
                    secrets.save()?;
                }
            }
        }
    }
    Ok(())
}

#[allow(clippy::print_stdout)]
fn set_token(
    secrets: &mut Secrets,
    name: &str,
    field: fn(&mut Secrets) -> &mut Option<String>,
    value: Option<&String>,
    clear: bool,
) -> Result<()> {
    if clear {
        *field(secrets) = None;
        secrets.save()?;
        println!("{name} cleared.");
    } else if let Some(value) = value {
        *field(secrets) = Some(value.clone());
        secrets.save()?;
        println!("{name} updated.");
    } else {
        println!("No action: provide a value or --clear.");
    }
    Ok(())
}

#[allow(clippy::print_stdout)]
fn handle_users_action(action: &UsersAction) -> Result<()> {
    match action {
        UsersAction::Add { username } => {
            let password = rpassword::prompt_password(format!("Password for '{username}': "))
                .map_err(|e| Error::Config(format!("Failed to read password: {e}")))?;
            let password_hash = super::users::hash_password(&password)?;
            let telegram_token = super::users::generate_telegram_token();
            let mut users = Users::load()?;
            users.add(super::users::User {
                username: username.clone(),
                password_hash,
                telegram_token: telegram_token.clone(),
                telegram_chat_id: None,
                slack_user_id: None,
            })?;
            users.save()?;
            println!("user added: {username}");
            println!("telegram token: {telegram_token}");
        }
        UsersAction::Remove { username } => {
            let mut users = Users::load()?;
            users.remove(username)?;
            users.save()?;
            println!("user removed: {username}");
        }
        UsersAction::List => {
            let users = Users::load()?;
            if users.users.is_empty() {
                println!("no users configured");
            } else {
                for user in &users.users {
                    let telegram_status = match user.telegram_chat_id {
                        Some(_) => "linked",
                        None => "not linked",
                    };
                    let slack_status = match user.slack_user_id {
                        Some(_) => "linked",
                        None => "not linked",
                    };
                    println!(
                        "user = {} (telegram: {telegram_status}, slack: {slack_status})",
                        user.username
                    );
                }
            }
        }
        UsersAction::Clear => {
            let mut users = Users::load()?;
            users.users.clear();
            users.save()?;
            println!("all users cleared.");
        }
        UsersAction::Token { username } => {
            let mut users = Users::load()?;
            let token = users.issue_telegram_token(username)?;
            users.save()?;
            println!("link token for '{username}': {token} (works once, for Telegram or Slack)");
            if users
                .find(username)
                .is_some_and(|u| u.telegram_chat_id.is_some())
            {
                println!("(telegram already linked; this token links a new chat instead)");
            } else {
                println!("(telegram not yet linked)");
            }
        }
    }
    Ok(())
}

/// `knightwatch update`: replaces this binary with the newest release.
#[allow(clippy::print_stdout)]
async fn update() -> Result<()> {
    if cfg!(feature = "container") {
        return Err(Error::Other(crate::update::IN_CONTAINER.to_string()));
    }
    let package = crate::update::PACKAGE;
    let outcome = kw_update::update(&package)
        .await
        .map_err(|e| Error::Other(e.to_string()))?;
    println!("{}", kw_update::describe(&package, &outcome));
    Ok(())
}
