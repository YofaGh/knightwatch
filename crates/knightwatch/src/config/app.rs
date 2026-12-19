use clap::{CommandFactory, FromArgMatches};
use std::sync::OnceLock;

use super::{
    args::{CliArgs, Command, ConfigAction, ConfigField, UsersAction},
    persistent::PersistentConfig,
    settings::Settings,
    store::JsonStore,
    users::Users,
};
use crate::prelude::*;

static SETTINGS: OnceLock<Settings> = OnceLock::new();
static SECRETS: OnceLock<PersistentConfig> = OnceLock::new();

/// The server settings: `config.toml` with the flags typed on the command line applied.
#[allow(clippy::expect_used)]
pub fn get_settings() -> &'static Settings {
    SETTINGS.get().expect("Settings not initialized")
}

/// Bot tokens and stored webhook urls.
#[allow(clippy::expect_used)]
pub fn get_secrets() -> &'static PersistentConfig {
    SECRETS.get().expect("Secrets not initialized")
}

/// Parses the command line, loads the settings and secrets, and returns the
/// parsed flags: the subcommand and `--webhook` urls are read from them.
pub fn init_config() -> Result<CliArgs> {
    let matches = CliArgs::command().get_matches();
    let args = CliArgs::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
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
    SECRETS
        .set(PersistentConfig::load()?)
        .map_err(|_| already())?;
    Ok(args)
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
                    println!("update_check = {}", secrets.update_check);
                }
            }
        }
        ConfigAction::Set { field } => {
            let mut persistent = PersistentConfig::load()?;
            match field {
                ConfigField::UpdateCheck { value: Some(on) } => {
                    persistent.update_check = *on;
                    persistent.save()?;
                    println!("update_check set to {on}.");
                }
                ConfigField::UpdateCheck { value: None } => {
                    println!("No action: provide true or false.");
                }
                ConfigField::TelegramToken { value, clear } => {
                    if *clear {
                        persistent.telegram_token = None;
                        persistent.save()?;
                        println!("telegram_token cleared.");
                    } else if value.is_some() {
                        persistent.telegram_token.clone_from(value);
                        persistent.save()?;
                        println!("telegram_token updated.");
                    } else {
                        println!("No action: provide a value or --clear.");
                    }
                }
                ConfigField::SlackBotToken { value, clear } => {
                    set_token(
                        &mut persistent,
                        "slack_bot_token",
                        |p| &mut p.slack_bot_token,
                        value.as_ref(),
                        *clear,
                    )?;
                }
                ConfigField::SlackAppToken { value, clear } => {
                    set_token(
                        &mut persistent,
                        "slack_app_token",
                        |p| &mut p.slack_app_token,
                        value.as_ref(),
                        *clear,
                    )?;
                }
                ConfigField::WebhookUrls { add, remove, clear } => {
                    if *clear {
                        persistent.webhook_urls.clear();
                        println!("webhook_urls cleared.");
                    } else {
                        for url in remove {
                            if persistent.webhook_urls.contains(url) {
                                persistent.webhook_urls.retain(|u| u != url);
                                println!("webhook_url removed: {url}");
                            } else {
                                println!("webhook_url not found: {url}");
                            }
                        }
                        for url in add {
                            match crate::webhook::WebhookTarget::parse(url) {
                                Ok(_) => {
                                    if persistent.webhook_urls.contains(url) {
                                        println!("webhook_url already exists: {url}");
                                    } else {
                                        persistent.webhook_urls.push(url.clone());
                                        println!("webhook_url added: {url}");
                                    }
                                }
                                Err(e) => {
                                    println!("webhook_url invalid, not added: {url} ({e})");
                                }
                            }
                        }
                    }
                    persistent.save()?;
                }
            }
        }
    }
    Ok(())
}

#[allow(clippy::print_stdout)]
fn set_token(
    persistent: &mut PersistentConfig,
    name: &str,
    field: fn(&mut PersistentConfig) -> &mut Option<String>,
    value: Option<&String>,
    clear: bool,
) -> Result<()> {
    if clear {
        *field(persistent) = None;
        persistent.save()?;
        println!("{name} cleared.");
    } else if let Some(value) = value {
        *field(persistent) = Some(value.clone());
        persistent.save()?;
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
    let package = crate::update::PACKAGE;
    let outcome = kw_update::update(&package)
        .await
        .map_err(|e| Error::Other(e.to_string()))?;
    println!("{}", kw_update::describe(&package, &outcome));
    Ok(())
}
