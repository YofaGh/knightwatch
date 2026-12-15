use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use teloxide::types::ChatId;

use crate::prelude::*;

#[derive(teloxide::utils::command::BotCommands, Clone)]
#[command(rename_rule = "lowercase", description = "Available commands:")]
pub enum Command {
    #[command(description = "Start the bot and show the main menu")]
    Start,
    #[command(description = "Show the main menu")]
    Menu,
    #[command(description = "Show this help message")]
    Help,
    #[command(description = "Authenticate using token")]
    Auth,
    #[command(description = "Get Screenshot of all monitors")]
    Screenshot,
    #[command(description = "Get Process Info")]
    Process,
    #[command(description = "Get Top Processes Info")]
    TopProcesses,
    #[command(description = "Get System Snapshot")]
    SystemSnapshot,
    #[command(description = "Get System Alerts")]
    SystemAlarms,
    #[command(description = "Stop Knight Watch")]
    StopKnightWatch,
}

#[derive(Debug, Clone)]
pub struct State {
    pub chats: Arc<Mutex<HashMap<ChatId, Chat>>>,
    pub auth_enabled: bool,
}

impl State {
    pub fn new() -> Self {
        let chats = Arc::new(Mutex::new(HashMap::new()));
        if let Some(users) = get_users() {
            let pre_auth_ids = users.get_telegram_chat_ids().into_iter().map(ChatId);
            if let Ok(mut g) = chats.lock() {
                for chat_id in pre_auth_ids {
                    g.insert(chat_id, Chat::new_authed());
                }
            }
        }
        Self {
            chats,
            auth_enabled: get_config().args.enable_auth,
        }
    }

    pub fn get_chat_ids(&self) -> Vec<ChatId> {
        self.chats
            .lock()
            .ok()
            .map(|g| g.keys().copied().collect())
            .unwrap_or_default()
    }

    pub fn get_authed_chat_ids(&self) -> Vec<ChatId> {
        self.chats
            .lock()
            .ok()
            .map(|g| {
                g.iter()
                    .filter(|(_, chat)| chat.auth_state == AuthState::Authenticated)
                    .map(|(&id, _)| id)
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn get_relevant_chat_ids(&self) -> Vec<ChatId> {
        if self.auth_enabled {
            self.get_authed_chat_ids()
        } else {
            self.get_chat_ids()
        }
    }

    pub fn remove_chat(&self, chat_id: ChatId) {
        if let Ok(mut g) = self.chats.lock() {
            g.remove(&chat_id);
        }
    }

    pub fn get_chat_state(&self, chat_id: ChatId) -> ChatState {
        self.chats
            .lock()
            .ok()
            .and_then(|g| g.get(&chat_id).map(|c| c.chat_state.clone()))
            .unwrap_or(ChatState::Idle)
    }

    pub fn get_chat_auth(&self, chat_id: ChatId) -> AuthState {
        self.chats
            .lock()
            .ok()
            .and_then(|g| g.get(&chat_id).map(|c| c.auth_state.clone()))
            .unwrap_or(AuthState::Unauthenticated)
    }

    pub fn set_chat_state(&self, chat_id: ChatId, state: ChatState) {
        if let Ok(mut g) = self.chats.lock() {
            g.entry(chat_id).or_insert_with(Chat::new).chat_state = state;
        }
    }

    pub fn set_chat_auth(&self, chat_id: ChatId, auth: AuthState) {
        if let Ok(mut g) = self.chats.lock() {
            g.entry(chat_id).or_insert_with(Chat::new).auth_state = auth;
        }
    }

    pub fn set_chat_state_idle(&self, chat_id: ChatId) {
        self.set_chat_state(chat_id, ChatState::Idle);
    }

    pub fn is_authorized(&self, chat_id: ChatId) -> bool {
        if !self.auth_enabled {
            return true;
        }
        self.get_chat_auth(chat_id) == AuthState::Authenticated
    }

    pub fn is_authorized_to_commmand(&self, chat_id: ChatId) -> bool {
        self.get_chat_auth(chat_id) == AuthState::Authenticated
    }

    /// Logs out chats no longer linked to a user in users.json.
    pub fn log_out_unlinked_chats(&self, users: &crate::config::Users) {
        if let Ok(mut g) = self.chats.lock() {
            for (chat_id, chat) in g.iter_mut() {
                if users.find_by_telegram_chat_id(chat_id.0).is_none() {
                    chat.auth_state = AuthState::Unauthenticated;
                }
            }
        }
    }

    pub fn get_user(chat_id: ChatId) -> Option<DisplayUser> {
        get_users()
            .and_then(|users| users.find_by_telegram_chat_id(chat_id.0).cloned())
            .map(Into::into)
    }
}

#[derive(Debug, Clone)]
pub struct Chat {
    pub chat_state: ChatState,
    pub auth_state: AuthState,
}

impl Chat {
    pub const fn new() -> Self {
        Self {
            chat_state: ChatState::Idle,
            auth_state: AuthState::Unauthenticated,
        }
    }

    pub const fn new_authed() -> Self {
        Self {
            chat_state: ChatState::Idle,
            auth_state: AuthState::Authenticated,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatState {
    Idle,
    AwaitingUnitName,
    AwaitingAuthToken,
    AwaitingPollInterval { subsystem: Subsystem },
}

pub use crate::bots::actions::{
    DockerCallbackAction, ProcessCallbackAction, Subsystem, SystemResourcesCallbackAction,
    SystemdCallbackAction,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthState {
    Unauthenticated,
    Authenticated,
}

pub struct TelegramBot {
    pub shutdown_token: teloxide::dispatching::ShutdownToken,
}

impl TelegramBot {
    pub async fn shutdown(self) {
        match self.shutdown_token.shutdown() {
            Ok(fut) => fut.await,
            Err(err) => tracing::error!(err = err.to_string(), "Failed to shutdown telegram bot"),
        }
    }
}
