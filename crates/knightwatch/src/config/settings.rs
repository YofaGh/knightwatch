#![cfg_attr(not(test), allow(dead_code))]
// the cfg-gated helpers ignore `self` on some builds
#![allow(clippy::unused_self)]

use clap::{ArgMatches, parser::ValueSource};
use serde::Deserialize;
use std::{
    net::IpAddr,
    path::{Path, PathBuf},
    time::Duration,
};

use super::args::CliArgs;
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
    /// Reverse proxies whose `X-Forwarded-For` is believed by the login limit.
    /// Each must set that header itself, or clients can fake their address.
    pub trusted_proxies: Vec<IpAddr>,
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
    pub alert_logs: bool,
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
            trusted_proxies: Vec::new(),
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
    /// Reads `--config` or the default `config.toml`, then applies the flags over it.
    /// Returns the file's path too: the app writes `update_check` back to it.
    pub fn load(args: &CliArgs, matches: &ArgMatches) -> Result<(Self, PathBuf)> {
        let path = Self::path(args)?;
        let mut settings = Self::read(&path, args.config.is_some())?;
        settings.apply_matches(matches);
        Ok((settings, path))
    }

    /// `--config` if given, else `config.toml` in the config directory.
    pub fn path(args: &CliArgs) -> Result<PathBuf> {
        args.config.as_ref().map_or_else(
            || {
                super::paths::config_file_path("config.toml").ok_or_else(|| {
                    Error::Config(
                        "could not determine the config directory; use --config".to_string(),
                    )
                })
            },
            |path| Ok(path.clone()),
        )
    }

    /// A missing file is all defaults, unless it was asked for by name.
    pub fn read(path: &Path, required: bool) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let settings = Self::parse(&text, path)?;
                info!("config: {}", path.display());
                Ok(settings)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !required => Ok(Self::default()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(Error::Config(format!(
                "config file not found: {}",
                path.display()
            ))),
            Err(e) => Err(Error::Config(format!("{}: {e}", path.display()))),
        }
    }

    /// Defaults with these flags applied, no file read.
    #[cfg(test)]
    #[allow(clippy::expect_used)]
    pub fn from_argv(argv: &[&str]) -> Self {
        let matches = <CliArgs as clap::CommandFactory>::command()
            .try_get_matches_from(std::iter::once("knightwatch").chain(argv.iter().copied()))
            .expect("the test arguments should parse");
        let mut settings = Self::default();
        settings.apply_matches(&matches);
        settings
    }

    /// Flags typed on the command line win over the file; a flag left out
    /// (clap filled in its default) leaves the file's value alone. A switch
    /// sets its key one way only (`--docker` on, `--no-api` off).
    /// The ids are `CliArgs` field names; a misspelled one is silently never
    /// "given", so every flag has a test that it beats the file.
    pub fn apply_matches(&mut self, m: &ArgMatches) {
        fn given(m: &ArgMatches, id: &str) -> bool {
            m.value_source(id) == Some(ValueSource::CommandLine)
        }
        fn set<T: Clone + Send + Sync + 'static>(key: &mut T, m: &ArgMatches, id: &str) {
            if given(m, id)
                && let Some(v) = m.get_one::<T>(id)
            {
                key.clone_from(v);
            }
        }
        fn on(key: &mut bool, m: &ArgMatches, id: &str) {
            if given(m, id) && m.get_flag(id) {
                *key = true;
            }
        }
        fn off(key: &mut bool, m: &ArgMatches, id: &str) {
            if given(m, id) && m.get_flag(id) {
                *key = false;
            }
        }

        let api = &mut self.api;
        set(&mut api.host, m, "host");
        set(&mut api.port, m, "port");
        set(
            &mut api.session_idle_timeout_mins,
            m,
            "session_idle_timeout_mins",
        );
        set(&mut api.session_ttl_hours, m, "session_ttl_hours");
        on(&mut api.enable_auth, m, "enable_auth");
        on(&mut api.enable_shutdown, m, "enable_shutdown");
        off(&mut api.enabled, m, "no_api");
        off(&mut api.dashboard, m, "no_dashboard");

        let trackers = &mut self.trackers;
        if given(m, "pid") {
            trackers.pids = m
                .get_many::<u32>("pid")
                .into_iter()
                .flatten()
                .copied()
                .collect();
        }
        set(&mut trackers.limit_processes, m, "limit_processes");
        on(&mut trackers.system_resources, m, "system_resources");
        on(&mut trackers.top_processes, m, "top_processes");
        on(&mut trackers.docker, m, "docker");
        #[cfg(target_os = "linux")]
        on(&mut trackers.systemd, m, "systemd");
        #[cfg(feature = "screenshot")]
        off(&mut trackers.screen_capture, m, "blind");

        let commands = &mut self.commands;
        on(&mut commands.process, m, "allow_process_commands");
        on(
            &mut commands.system_resources,
            m,
            "allow_system_resources_commands",
        );
        on(&mut commands.docker, m, "allow_docker_commands");
        #[cfg(target_os = "linux")]
        on(&mut commands.systemd, m, "allow_systemd_commands");
        #[cfg(feature = "screenshot")]
        on(&mut commands.screen, m, "allow_screen_commands");

        let (tcp, ws) = (&mut self.sockets.tcp, &mut self.sockets.ws);
        on(&mut tcp.enabled, m, "tcp_socket");
        set(&mut tcp.host, m, "tcp_host");
        set(&mut tcp.port, m, "tcp_port");
        on(&mut ws.enabled, m, "ws_socket");
        set(&mut ws.host, m, "ws_host");
        set(&mut ws.port, m, "ws_port");

        on(&mut self.bots.telegram, m, "telegram");
        on(&mut self.bots.slack, m, "slack");
        on(&mut self.bots.alert_logs, m, "alert_logs");
        on(&mut self.webhooks.enabled, m, "with_webhook");
        // passing a webhook url turns webhooks on, as before
        if given(m, "webhook_urls") {
            self.webhooks.enabled = true;
        }
    }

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
