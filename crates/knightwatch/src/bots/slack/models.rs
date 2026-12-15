use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, OnceLock},
};

use slack_morphism::prelude::{SlackChannelId, SlackTeamId, SlackUserId};

use crate::{
    bots::actions::Subsystem, docker_tracker::DockerSortKey, process_tracker::ProcessesSortKey,
};

pub const USAGE: &str = "Usage: `/kw [menu | help | auth <token> | screenshot | process | \
top-processes [cpu|memory|disk] | system-snapshot | system-alarms | systemd | systemd-overview | \
systemd-failed | unit <name> | docker | docker-list | docker-top <cpu|memory> | settings | \
polling [<subsystem>] | pause <subsystem> | resume <subsystem> | poll-interval <subsystem> <secs> | stop]`\n\
Subsystems: `process-tracker`, `screen-capture`, `system-resources`, `systemd`, `docker-tracker`";

/// One `/kw` subcommand. Button `kw:` action ids carry `to_text()` and go back through `parse`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KwCommand {
    Menu,
    Help,
    Auth { token: String },
    Screenshot,
    Process,
    TopProcesses,
    TopProcessesBy(ProcessesSortKey),
    SystemSnapshot,
    SystemAlarms,
    Systemd,
    SystemdOverview,
    SystemdFailed,
    Unit { name: String },
    Docker,
    DockerList,
    DockerTop(DockerSortKey),
    Settings,
    Polling,
    SubsystemPolling(Subsystem),
    PausePolling(Subsystem),
    ResumePolling(Subsystem),
    PollInterval { subsystem: Subsystem, secs: u64 },
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    Unknown(String),
    Usage(&'static str),
}

pub const fn subsystem_slug(s: &Subsystem) -> &'static str {
    match s {
        Subsystem::ProcessTracker => "process-tracker",
        Subsystem::ScreenCapture => "screen-capture",
        Subsystem::SystemResources => "system-resources",
        Subsystem::Systemd => "systemd",
        Subsystem::DockerTracker => "docker-tracker",
    }
}

fn subsystem_from_slug(s: &str) -> Option<Subsystem> {
    match s {
        "process-tracker" => Some(Subsystem::ProcessTracker),
        "screen-capture" => Some(Subsystem::ScreenCapture),
        "system-resources" => Some(Subsystem::SystemResources),
        "systemd" => Some(Subsystem::Systemd),
        "docker-tracker" => Some(Subsystem::DockerTracker),
        _ => None,
    }
}

impl KwCommand {
    pub fn parse(text: &str) -> Result<Self, ParseError> {
        let mut words = text.split_whitespace();
        let Some(sub) = words.next() else {
            return Ok(Self::Menu);
        };
        let arg = words.next();
        let subsystem = |usage| {
            arg.map(str::to_lowercase)
                .as_deref()
                .and_then(subsystem_from_slug)
                .ok_or(ParseError::Usage(usage))
        };
        Ok(match sub.to_lowercase().as_str() {
            "menu" => Self::Menu,
            "help" => Self::Help,
            "auth" => {
                const U: &str = "Usage: `/kw auth <token>` (6–8 digits)";
                let token = arg.ok_or(ParseError::Usage(U))?;
                if !(6..=8).contains(&token.len()) || !token.chars().all(|c| c.is_ascii_digit()) {
                    return Err(ParseError::Usage(U));
                }
                Self::Auth {
                    token: token.to_string(),
                }
            }
            "screenshot" => Self::Screenshot,
            "process" => Self::Process,
            "top-processes" => match arg {
                None => Self::TopProcesses,
                Some(k) => Self::TopProcessesBy(ProcessesSortKey::try_from(k).map_err(|_| {
                    ParseError::Usage("Usage: `/kw top-processes [cpu|memory|disk]`")
                })?),
            },
            "system-snapshot" => Self::SystemSnapshot,
            "system-alarms" => Self::SystemAlarms,
            "systemd" => Self::Systemd,
            "systemd-overview" => Self::SystemdOverview,
            "systemd-failed" => Self::SystemdFailed,
            "unit" => Self::Unit {
                name: arg
                    .ok_or(ParseError::Usage("Usage: `/kw unit <name>`"))?
                    .to_string(),
            },
            "docker" => Self::Docker,
            "docker-list" => Self::DockerList,
            "docker-top" => Self::DockerTop(
                arg.and_then(|k| DockerSortKey::try_from(k).ok())
                    .ok_or(ParseError::Usage("Usage: `/kw docker-top <cpu|memory>`"))?,
            ),
            "settings" => Self::Settings,
            "polling" => match arg {
                None => Self::Polling,
                Some(_) => Self::SubsystemPolling(subsystem("Usage: `/kw polling [<subsystem>]`")?),
            },
            "pause" => Self::PausePolling(subsystem("Usage: `/kw pause <subsystem>`")?),
            "resume" => Self::ResumePolling(subsystem("Usage: `/kw resume <subsystem>`")?),
            "poll-interval" => {
                const U: &str = "Usage: `/kw poll-interval <subsystem> <secs>`";
                let subsystem = subsystem(U)?;
                let secs = words
                    .next()
                    .and_then(|s| s.parse().ok())
                    .ok_or(ParseError::Usage(U))?;
                Self::PollInterval { subsystem, secs }
            }
            "stop" => Self::Stop,
            other => return Err(ParseError::Unknown(other.to_string())),
        })
    }

    pub fn to_text(&self) -> String {
        match self {
            Self::Menu => "menu".into(),
            Self::Help => "help".into(),
            Self::Auth { token } => format!("auth {token}"),
            Self::Screenshot => "screenshot".into(),
            Self::Process => "process".into(),
            Self::TopProcesses => "top-processes".into(),
            Self::TopProcessesBy(k) => format!("top-processes {}", k.to_string().to_lowercase()),
            Self::SystemSnapshot => "system-snapshot".into(),
            Self::SystemAlarms => "system-alarms".into(),
            Self::Systemd => "systemd".into(),
            Self::SystemdOverview => "systemd-overview".into(),
            Self::SystemdFailed => "systemd-failed".into(),
            Self::Unit { name } => format!("unit {name}"),
            Self::Docker => "docker".into(),
            Self::DockerList => "docker-list".into(),
            Self::DockerTop(k) => format!("docker-top {}", k.to_string().to_lowercase()),
            Self::Settings => "settings".into(),
            Self::Polling => "polling".into(),
            Self::SubsystemPolling(s) => format!("polling {}", subsystem_slug(s)),
            Self::PausePolling(s) => format!("pause {}", subsystem_slug(s)),
            Self::ResumePolling(s) => format!("resume {}", subsystem_slug(s)),
            Self::PollInterval { subsystem, secs } => {
                format!("poll-interval {} {secs}", subsystem_slug(subsystem))
            }
            Self::Stop => "stop".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    Drop,
    AuthFirst,
    Allow,
}

/// Wrong workspace is refused; `auth` always passes; otherwise auth only matters when enabled.
pub const fn gate(team_ok: bool, auth_enabled: bool, linked: bool, cmd_is_auth: bool) -> Gate {
    if !team_ok {
        Gate::Drop
    } else if !auth_enabled || cmd_is_auth || linked {
        Gate::Allow
    } else {
        Gate::AuthFirst
    }
}

#[derive(Debug, Clone)]
pub struct SlackState {
    pub team_id: Arc<OnceLock<SlackTeamId>>,
    pub auth_enabled: bool,
    /// With auth off, anyone who used `/kw`; linked users are added from users.json when sending.
    pub recipients: Arc<Mutex<HashSet<SlackUserId>>>,
    pub dm_channels: Arc<Mutex<HashMap<SlackUserId, SlackChannelId>>>,
}

impl SlackState {
    pub fn new() -> Self {
        Self {
            team_id: Arc::new(OnceLock::new()),
            auth_enabled: crate::config::get_config().args.enable_auth,
            recipients: Arc::new(Mutex::new(HashSet::new())),
            dm_channels: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn team_ok(&self, team: &SlackTeamId) -> bool {
        self.team_id.get() == Some(team)
    }

    pub fn add_recipient(&self, user: SlackUserId) {
        if let Ok(mut r) = self.recipients.lock() {
            r.insert(user);
        }
    }

    pub fn remove_recipient(&self, user: &SlackUserId) {
        if let Ok(mut r) = self.recipients.lock() {
            r.remove(user);
        }
        if let Ok(mut d) = self.dm_channels.lock() {
            d.remove(user);
        }
    }

    /// Linked users plus, with auth off, anyone who used `/kw`.
    pub fn recipients(&self) -> Vec<SlackUserId> {
        let mut all: HashSet<SlackUserId> = crate::config::get_users()
            .map(|u| {
                u.get_slack_user_ids()
                    .into_iter()
                    .map(SlackUserId::new)
                    .collect()
            })
            .unwrap_or_default();
        if let Ok(r) = self.recipients.lock() {
            all.extend(r.iter().cloned());
        }
        all.into_iter().collect()
    }
}

/// The knightwatch user linked to this Slack id, read from the live users.json
/// copy so a user removed in the CLI loses access right away.
pub fn linked_user(user_id: &SlackUserId) -> Option<crate::config::DisplayUser> {
    crate::config::get_users()?
        .find_by_slack_user_id(&user_id.0)
        .map(Into::into)
}
