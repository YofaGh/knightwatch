#![cfg_attr(not(test), allow(dead_code))]
// the cfg-gated helpers ignore `self` on some builds
#![allow(clippy::unused_self)]

use serde::Deserialize;
use std::{path::Path, time::Duration};

use crate::prelude::*;

/// Every server setting, as read from `config.toml`. Flags are applied over it.
/// Keys that only some builds use (screen capture, systemd) are always accepted
/// and ignored where unsupported, so one file works for every build.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub update_check: bool,
    pub api: Api,
    pub trackers: Trackers,
    pub commands: Commands,
    pub sockets: Sockets,
    pub bots: Bots,
    pub webhooks: Webhooks,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Api {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub enable_auth: bool,
    pub enable_shutdown: bool,
    pub dashboard: bool,
    pub session_idle_timeout_mins: u64,
    pub session_ttl_hours: u64,
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Trackers {
    pub pids: Vec<u32>,
    pub system_resources: bool,
    pub top_processes: bool,
    pub limit_processes: usize,
    pub systemd: bool,
    pub docker: bool,
    pub screen_capture: bool,
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Commands {
    pub process: bool,
    pub screen: bool,
    pub system_resources: bool,
    pub systemd: bool,
    pub docker: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sockets {
    pub tcp: TcpSocket,
    pub ws: WsSocket,
}

// Two types rather than one so a partial table keeps its own default port.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TcpSocket {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WsSocket {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Bots {
    pub telegram: bool,
    pub slack: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Webhooks {
    pub enabled: bool,
}

const LOCALHOST: &str = "127.0.0.1";

impl Default for Settings {
    fn default() -> Self {
        Self {
            update_check: true,
            api: Api::default(),
            trackers: Trackers::default(),
            commands: Commands::default(),
            sockets: Sockets::default(),
            bots: Bots::default(),
            webhooks: Webhooks::default(),
        }
    }
}

impl Default for Api {
    fn default() -> Self {
        Self {
            enabled: true,
            host: LOCALHOST.to_string(),
            port: 8083,
            enable_auth: false,
            enable_shutdown: false,
            dashboard: true,
            session_idle_timeout_mins: 30,
            session_ttl_hours: 12,
        }
    }
}

impl Default for Trackers {
    fn default() -> Self {
        Self {
            pids: Vec::new(),
            system_resources: false,
            top_processes: false,
            limit_processes: 5,
            systemd: false,
            docker: false,
            screen_capture: true,
        }
    }
}

impl Default for TcpSocket {
    fn default() -> Self {
        Self {
            enabled: false,
            host: LOCALHOST.to_string(),
            port: 8084,
        }
    }
}

impl Default for WsSocket {
    fn default() -> Self {
        Self {
            enabled: false,
            host: LOCALHOST.to_string(),
            port: 8085,
        }
    }
}

impl Settings {
    /// Parses `config.toml` text; errors name the file and carry toml's line and column.
    pub fn parse(text: &str, path: &Path) -> Result<Self> {
        toml::from_str(text).map_err(|e| Error::Config(format!("{}: {e}", path.display())))
    }

    pub fn server_address(&self) -> String {
        format!("{}:{}", self.api.host, self.api.port)
    }

    pub const fn session_timeouts(&self) -> (Duration, Duration) {
        let idle = if self.api.session_idle_timeout_mins == 0 {
            Duration::MAX
        } else {
            Duration::from_secs(self.api.session_idle_timeout_mins.saturating_mul(60))
        };
        let ttl = if self.api.session_ttl_hours == 0 {
            Duration::MAX
        } else {
            Duration::from_secs(self.api.session_ttl_hours.saturating_mul(3600))
        };
        (idle, ttl)
    }

    pub const fn is_blind(&self) -> bool {
        #[cfg(feature = "screenshot")]
        return !self.trackers.screen_capture;
        #[cfg(not(feature = "screenshot"))]
        return true;
    }

    pub const fn is_screen_commands_allowed(&self) -> bool {
        #[cfg(feature = "screenshot")]
        return self.commands.screen;
        #[cfg(not(feature = "screenshot"))]
        return false;
    }

    pub const fn is_systemd_enabled(&self) -> bool {
        #[cfg(target_os = "linux")]
        return self.trackers.systemd;
        #[cfg(not(target_os = "linux"))]
        return false;
    }

    pub const fn is_systemd_commands_allowed(&self) -> bool {
        #[cfg(target_os = "linux")]
        return self.commands.systemd;
        #[cfg(not(target_os = "linux"))]
        return false;
    }

    // Commands only take effect while their tracker runs. Process commands are
    // left out: process commands start the process tracker themselves.

    pub const fn screen_commands_active(&self) -> bool {
        !self.is_blind() && self.is_screen_commands_allowed()
    }

    pub const fn system_resources_commands_active(&self) -> bool {
        self.trackers.system_resources && self.commands.system_resources
    }

    pub const fn systemd_commands_active(&self) -> bool {
        self.is_systemd_enabled() && self.is_systemd_commands_allowed()
    }

    pub const fn docker_commands_active(&self) -> bool {
        self.trackers.docker && self.commands.docker
    }

    /// A warning for each command setting that does nothing because its tracker is off.
    pub fn idle_command_flags(&self) -> Vec<&'static str> {
        [
            (
                self.is_screen_commands_allowed() && !self.screen_commands_active(),
                "--allow-screen-commands has no effect with --blind",
            ),
            (
                self.commands.system_resources && !self.system_resources_commands_active(),
                "--allow-system-resources-commands has no effect without --system-resources",
            ),
            (
                self.is_systemd_commands_allowed() && !self.systemd_commands_active(),
                "--allow-systemd-commands has no effect without --systemd",
            ),
            (
                self.commands.docker && !self.docker_commands_active(),
                "--allow-docker-commands has no effect without --docker",
            ),
        ]
        .into_iter()
        .filter_map(|(idle, warning)| idle.then_some(warning))
        .collect()
    }
}
