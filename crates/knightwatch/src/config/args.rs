#![allow(clippy::unused_self)]

use clap::Subcommand;
use std::time::Duration;

#[allow(clippy::struct_excessive_bools)]
#[derive(clap::Parser, Debug)]
#[command(name = "knightwatch", about = "Monitoring tool", version)]
pub struct CliArgs {
    #[command(subcommand)]
    pub command: Option<Command>,

    /// Host address for the API server (use 0.0.0.0 to listen on every interface)
    #[arg(long, default_value = "127.0.0.1")]
    pub host: String,

    /// Port for the API server
    #[arg(long, short, default_value_t = 8083)]
    pub port: u16,

    /// Require a login for reads too (snapshots, history, events, Telegram menus).
    /// Commands and shutdown always need a login, with or without this flag.
    #[arg(long, default_value_t = false)]
    pub enable_auth: bool,

    /// Enable the shutdown command (it always needs a login)
    #[arg(long, default_value_t = false)]
    pub enable_shutdown: bool,

    /// Session idle timeout in minutes (0 disables idle expiry)
    #[arg(long, default_value_t = 30)]
    pub session_idle_timeout_mins: u64,

    /// Session absolute TTL in hours (0 disables absolute expiry)
    #[arg(long, default_value_t = 12)]
    pub session_ttl_hours: u64,

    /// Disable the API server entirely
    #[arg(long, default_value_t = false)]
    pub no_api: bool,

    /// Disable the web dashboard
    #[arg(long, default_value_t = false)]
    pub no_dashboard: bool,

    /// Disable the Screen Capture API, which may require elevated permissions on some platforms
    #[cfg(feature = "screenshot")]
    #[arg(long, default_value_t = false)]
    pub blind: bool,

    /// Process ID to track
    #[arg(long)]
    pub pid: Vec<u32>,

    /// Enable Telegram bot
    #[arg(long, default_value_t = false)]
    pub telegram: bool,

    /// Enable the Slack bot
    #[arg(long, default_value_t = false)]
    pub slack: bool,

    /// Webhook URLs to notify on process events (repeatable).
    /// Append `?webhook_events=tick` to a URL to also receive Tick events
    /// (excluded by default). Example: --webhook "<https://sth.com?webhook_events=tick>"
    #[arg(long = "webhook")]
    pub webhook_urls: Vec<String>,

    /// Enable Webhooks
    #[arg(long, default_value_t = false)]
    pub with_webhook: bool,

    /// Enable top processes tracker
    #[arg(long, default_value_t = false)]
    pub top_processes: bool,

    /// Limit number of top processes to track
    #[arg(long, default_value_t = 5)]
    pub limit_processes: usize,

    /// Enable system resources
    #[arg(long, default_value_t = false)]
    pub system_resources: bool,

    /// Enable systemd
    #[cfg(target_os = "linux")]
    #[arg(long, default_value_t = false)]
    pub systemd: bool,

    /// Enable docker tracker
    #[arg(long, default_value_t = false)]
    pub docker: bool,

    /// Enable raw TCP socket server
    #[arg(long, default_value_t = false)]
    pub tcp_socket: bool,

    /// Host address for the raw TCP socket server
    #[arg(long, default_value = "127.0.0.1")]
    pub tcp_host: String,

    /// Port for the raw TCP socket server
    #[arg(long, default_value_t = 8084)]
    pub tcp_port: u16,

    /// Enable WebSocket server
    #[arg(long, default_value_t = false)]
    pub ws_socket: bool,

    /// Host address for the WebSocket server
    #[arg(long, default_value = "127.0.0.1")]
    pub ws_host: String,

    /// Port for the WebSocket server
    #[arg(long, default_value_t = 8085)]
    pub ws_port: u16,

    /// Allow process commands (kill, track, etc.)
    #[arg(long, default_value_t = false)]
    pub allow_process_commands: bool,

    /// Allow screen commands
    #[cfg(feature = "screenshot")]
    #[arg(long, default_value_t = false)]
    pub allow_screen_commands: bool,

    /// Allow `system_resources` commands
    #[arg(long, default_value_t = false)]
    pub allow_system_resources_commands: bool,

    /// Allow systemd commands
    #[cfg(target_os = "linux")]
    #[arg(long, default_value_t = false)]
    pub allow_systemd_commands: bool,

    /// Allow docker commands
    #[arg(long, default_value_t = false)]
    pub allow_docker_commands: bool,
}

impl CliArgs {
    pub const fn session_timeouts(&self) -> (Duration, Duration) {
        let idle = if self.session_idle_timeout_mins == 0 {
            Duration::MAX
        } else {
            Duration::from_secs(self.session_idle_timeout_mins.saturating_mul(60))
        };
        let ttl = if self.session_ttl_hours == 0 {
            Duration::MAX
        } else {
            Duration::from_secs(self.session_ttl_hours.saturating_mul(3600))
        };
        (idle, ttl)
    }

    pub const fn is_blind(&self) -> bool {
        #[cfg(feature = "screenshot")]
        return self.blind;
        #[cfg(not(feature = "screenshot"))]
        return true;
    }

    pub const fn is_screen_commands_allowed(&self) -> bool {
        #[cfg(feature = "screenshot")]
        return self.allow_screen_commands;
        #[cfg(not(feature = "screenshot"))]
        return false;
    }

    pub const fn is_systemd_enabled(&self) -> bool {
        #[cfg(target_os = "linux")]
        return self.systemd;
        #[cfg(not(target_os = "linux"))]
        return false;
    }

    pub const fn is_systemd_commands_allowed(&self) -> bool {
        #[cfg(target_os = "linux")]
        return self.allow_systemd_commands;
        #[cfg(not(target_os = "linux"))]
        return false;
    }

    // Commands only take effect while their tracker runs. Process commands are
    // left out: `--allow-process-commands` starts the process tracker itself.

    pub const fn screen_commands_active(&self) -> bool {
        !self.is_blind() && self.is_screen_commands_allowed()
    }

    pub const fn system_resources_commands_active(&self) -> bool {
        self.system_resources && self.allow_system_resources_commands
    }

    pub const fn systemd_commands_active(&self) -> bool {
        self.is_systemd_enabled() && self.is_systemd_commands_allowed()
    }

    pub const fn docker_commands_active(&self) -> bool {
        self.docker && self.allow_docker_commands
    }

    /// A warning for each command flag that does nothing because its tracker is off.
    pub fn idle_command_flags(&self) -> Vec<&'static str> {
        [
            (
                self.is_screen_commands_allowed() && !self.screen_commands_active(),
                "--allow-screen-commands has no effect with --blind",
            ),
            (
                self.allow_system_resources_commands && !self.system_resources_commands_active(),
                "--allow-system-resources-commands has no effect without --system-resources",
            ),
            (
                self.is_systemd_commands_allowed() && !self.systemd_commands_active(),
                "--allow-systemd-commands has no effect without --systemd",
            ),
            (
                self.allow_docker_commands && !self.docker_commands_active(),
                "--allow-docker-commands has no effect without --docker",
            ),
        ]
        .into_iter()
        .filter_map(|(idle, warning)| idle.then_some(warning))
        .collect()
    }
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Manage persistent configuration
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Manage users
    Users {
        #[command(subcommand)]
        action: UsersAction,
    },
    /// Update knightwatch to the newest release
    Update,
}

#[derive(Subcommand, Debug)]
pub enum ConfigAction {
    /// Set a config value
    Set {
        #[command(subcommand)]
        field: ConfigField,
    },
    /// Get a config value
    Get {
        #[command(subcommand)]
        field: ConfigField,
    },
}

#[derive(Subcommand, Debug)]
pub enum UsersAction {
    /// Add a new user
    Add { username: String },
    /// Remove a user
    Remove { username: String },
    /// List all users
    List,
    /// Remove all users
    Clear,
    /// Show the one-time Telegram/Slack link token for a user (a new one once used)
    Token { username: String },
}

#[derive(Subcommand, Debug)]
pub enum ConfigField {
    TelegramToken {
        value: Option<String>,
        #[arg(long, default_value_t = false, conflicts_with = "value")]
        clear: bool,
    },
    SlackBotToken {
        value: Option<String>,
        #[arg(long, default_value_t = false, conflicts_with = "value")]
        clear: bool,
    },
    SlackAppToken {
        value: Option<String>,
        #[arg(long, default_value_t = false, conflicts_with = "value")]
        clear: bool,
    },
    /// Webhook URLs to notify on process events (repeatable).
    /// Append `?webhook_events=tick` to a URL to also receive Tick events
    /// (excluded by default). Example: --webhook "<https://sth.com?webhook_events=tick>"
    WebhookUrls {
        #[arg(long)]
        add: Vec<String>,
        #[arg(long)]
        remove: Vec<String>,
        #[arg(
            long,
            default_value_t = false,
            conflicts_with = "add",
            conflicts_with = "remove"
        )]
        clear: bool,
    },
    /// Whether the server checks GitHub for a newer knightwatch (true or false)
    UpdateCheck { value: Option<bool> },
}
