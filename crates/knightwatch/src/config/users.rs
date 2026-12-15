use serde::{Deserialize, Serialize};
use std::sync::{Arc, LazyLock};
use tokio::sync::watch;

use super::store::JsonStore;
use crate::prelude::*;

#[derive(Clone, Serialize, Deserialize)]
pub struct User {
    pub username: String,
    pub password_hash: String,
    pub telegram_token: String,
    pub telegram_chat_id: Option<i64>,
    #[serde(default)]
    pub slack_user_id: Option<String>,
}

// hand-written so `{:?}` (logs, panics) never prints the hash or the link token
impl std::fmt::Debug for User {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("User")
            .field("username", &self.username)
            .field("password_hash", &"[redacted]")
            .field("telegram_token", &"[redacted]")
            .field("telegram_chat_id", &self.telegram_chat_id)
            .field("slack_user_id", &self.slack_user_id)
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplayUser {
    pub username: String,
    pub telegram_chat_id: Option<i64>,
    pub slack_user_id: Option<String>,
}

impl From<&User> for DisplayUser {
    fn from(user: &User) -> Self {
        Self {
            username: user.username.clone(),
            telegram_chat_id: user.telegram_chat_id,
            slack_user_id: user.slack_user_id.clone(),
        }
    }
}

impl From<User> for DisplayUser {
    fn from(user: User) -> Self {
        Self::from(&user)
    }
}

/// What users see: the username only, never the chat id.
impl std::fmt::Display for DisplayUser {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.username)
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Users {
    pub users: Vec<User>,
}

impl JsonStore for Users {
    const NAME: &'static str = "users";
    fn path() -> Option<std::path::PathBuf> {
        super::paths::data_file_path("users.json")
    }
}

impl Users {
    pub fn find(&self, username: &str) -> Option<&User> {
        self.users.iter().find(|u| u.username == username)
    }

    /// Links `chat_id` to the user holding `token` and uses the token up, so
    /// it cannot link another chat later. Returns whether a user matched.
    pub fn link_telegram_chat(&mut self, token: &str, chat_id: i64) -> bool {
        if token.is_empty() {
            return false;
        }
        let Some(user) = self.users.iter_mut().find(|u| u.telegram_token == token) else {
            return false;
        };
        user.telegram_chat_id = Some(chat_id);
        user.telegram_token.clear();
        true
    }

    /// The link token of `username`, making a new one if the last was used up.
    pub fn issue_telegram_token(&mut self, username: &str) -> Result<String> {
        let user = self
            .users
            .iter_mut()
            .find(|u| u.username == username)
            .ok_or_else(|| Error::Config(format!("User '{username}' not found")))?;
        if user.telegram_token.is_empty() {
            user.telegram_token = generate_telegram_token();
        }
        Ok(user.telegram_token.clone())
    }

    pub fn find_by_telegram_chat_id(&self, chat_id: i64) -> Option<&User> {
        self.users
            .iter()
            .find(|u| u.telegram_chat_id == Some(chat_id))
    }

    pub fn get_telegram_chat_ids(&self) -> Vec<i64> {
        self.users
            .iter()
            .filter_map(|u| u.telegram_chat_id)
            .collect()
    }

    pub fn find_by_slack_user_id(&self, slack_user_id: &str) -> Option<&User> {
        self.users
            .iter()
            .find(|u| u.slack_user_id.as_deref() == Some(slack_user_id))
    }

    pub fn get_slack_user_ids(&self) -> Vec<String> {
        self.users
            .iter()
            .filter_map(|u| u.slack_user_id.clone())
            .collect()
    }

    /// Links `slack_user_id` to the user holding `token`, unlinking it from
    /// anyone else, and uses the token up. Returns the linked user.
    pub fn link_slack(&mut self, token: &str, slack_user_id: &str) -> Option<DisplayUser> {
        if token.is_empty() {
            return None;
        }
        if !self.users.iter().any(|u| u.telegram_token == token) {
            return None;
        }
        let mut linked = None;
        for u in &mut self.users {
            if u.telegram_token == token {
                u.slack_user_id = Some(slack_user_id.to_string());
                u.telegram_token.clear();
                linked = Some(DisplayUser::from(&*u));
            } else if u.slack_user_id.as_deref() == Some(slack_user_id) {
                u.slack_user_id = None;
            }
        }
        linked
    }

    pub fn add(&mut self, user: User) -> Result<()> {
        if self.find(&user.username).is_some() {
            return Err(Error::Config(format!(
                "User '{}' already exists",
                user.username
            )));
        }
        self.users.push(user);
        Ok(())
    }

    pub fn remove(&mut self, username: &str) -> Result<()> {
        if self.find(username).is_none() {
            return Err(Error::Config(format!("User '{username}' not found")));
        }
        self.users.retain(|u| u.username != username);
        Ok(())
    }
}

pub fn generate_telegram_token() -> String {
    let mut rng = rand::rng();
    let number = rand::RngExt::random_range(&mut rng, 100_000..=99_999_999);
    number.to_string()
}

pub fn hash_password(password: &str) -> Result<String> {
    bcrypt::hash(password, bcrypt::DEFAULT_COST)
        .map_err(|e| Error::Config(format!("Failed to hash password: {e}")))
}

pub type UsersSnapshot = Option<Arc<Users>>;

/// The latest copy of users.json; replaced whole when the file changes.
static USERS: LazyLock<watch::Sender<UsersSnapshot>> = LazyLock::new(|| watch::Sender::new(None));

pub fn get_users() -> UsersSnapshot {
    USERS.borrow().clone()
}

/// Wakes on every new copy, so holders of logins can drop removed users.
pub fn subscribe_users() -> watch::Receiver<UsersSnapshot> {
    USERS.subscribe()
}

pub fn load_users() -> Result<()> {
    USERS.send_replace(Some(Arc::new(Users::load()?)));
    Ok(())
}

fn users_file_stamp() -> Option<(std::time::SystemTime, u64)> {
    let meta = std::fs::metadata(Users::path()?).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Reloads users.json when it changes, so CLI edits apply without a restart.
// shortcut: polls the modified time and size every 2 s, use a file watcher if that ever lags
pub fn spawn_users_watcher(cancel: tokio_util::sync::CancellationToken) {
    tokio::spawn(async move {
        let mut last = users_file_stamp();
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(2));
        loop {
            tokio::select! {
                _ = tick.tick() => {
                    let stamp = users_file_stamp();
                    if stamp == last {
                        continue;
                    }
                    last = stamp;
                    match Users::load() {
                        Ok(users) => {
                            info!("users.json changed, reloaded {} users", users.users.len());
                            USERS.send_replace(Some(Arc::new(users)));
                        }
                        // a half-written or broken file: keep serving the last good copy
                        Err(e) => warn!("users.json changed but could not be read, keeping the old users: {e}"),
                    }
                }
                () = cancel.cancelled() => break,
            }
        }
    });
}

pub fn set_user_chat_id(token: &str, chat_id: i64) -> Result<bool> {
    let mut users = Users::load()?;
    if !users.link_telegram_chat(token, chat_id) {
        return Ok(false);
    }
    users.save()?;
    USERS.send_replace(Some(Arc::new(users)));
    Ok(true)
}

pub fn set_user_slack_id(token: &str, slack_user_id: &str) -> Result<Option<DisplayUser>> {
    let mut users = Users::load()?;
    let Some(linked) = users.link_slack(token, slack_user_id) else {
        return Ok(None);
    };
    users.save()?;
    USERS.send_replace(Some(Arc::new(users)));
    Ok(Some(linked))
}
