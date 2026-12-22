mod app;
mod args;
mod login;
mod migrate;
mod paths;
mod secrets;
mod settings;
mod store;
mod toml_file;
mod users;

#[cfg(test)]
mod config_tests;
#[cfg(test)]
mod login_tests;
#[cfg(test)]
mod migrate_tests;
#[cfg(test)]
mod settings_tests;
#[cfg(test)]
mod toml_file_tests;

pub use app::{config_path, get_secrets, get_settings, handle_command, init_config};
pub use login::{FailedLogins, LoginOutcome, client_ip, login};
pub use paths::log_dir;
pub use settings::Settings;
pub use toml_file::set_update_check;
pub use users::{
    DisplayUser, Users, get_users, load_users, set_user_chat_id, set_user_slack_id,
    spawn_users_watcher, subscribe_users,
};

#[cfg(test)]
pub use users::User;
