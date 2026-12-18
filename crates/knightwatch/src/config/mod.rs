mod app;
mod args;
mod login;
mod paths;
mod persistent;
mod settings;
mod store;
mod users;

#[cfg(test)]
mod config_tests;
#[cfg(test)]
mod login_tests;
#[cfg(test)]
mod settings_tests;

#[cfg(test)]
pub use args::CliArgs;
pub use persistent::PersistentConfig;

pub use app::{AppConfig, get_config, handle_command, init_config};
pub use login::{FailedLogins, LoginOutcome, login};
pub use paths::log_dir;
pub use store::JsonStore;
pub use users::{
    DisplayUser, Users, get_users, load_users, set_user_chat_id, set_user_slack_id,
    spawn_users_watcher, subscribe_users,
};

#[cfg(test)]
pub use users::User;
