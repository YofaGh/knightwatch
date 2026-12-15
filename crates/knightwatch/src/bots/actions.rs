use std::sync::Mutex;

use crate::{
    process_tracker::ProcessSignal,
    system_resources::{RefreshMask, Thresholds},
    systemd::ServiceAction,
};

/// Inline-button callback actions, encoded as `"action:payload"` strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessCallbackAction {
    /// `"track:1234"`
    Track { pid: u32 },
    /// `"untrack:1234"`
    Untrack { pid: u32 },
    /// `"killtree:1234"`
    KillTree { pid: u32 },
    /// `"signal:1234:kill"` / `"signal:1234:term"` etc. — uses `ProcessSignal`'s Display/TryFrom
    Signal { pid: u32, signal: ProcessSignal },
}

impl ProcessCallbackAction {
    pub fn encode(&self) -> String {
        match self {
            Self::Track { pid } => format!("track:{pid}"),
            Self::Untrack { pid } => format!("untrack:{pid}"),
            Self::KillTree { pid } => format!("killtree:{pid}"),
            Self::Signal { pid, signal } => format!("signal:{pid}:{signal}"),
        }
    }

    pub fn decode(s: &str) -> Option<Self> {
        let parts: Vec<&str> = s.splitn(3, ':').collect();
        match parts.as_slice() {
            ["track", pid] => Some(Self::Track {
                pid: pid.parse().ok()?,
            }),
            ["untrack", pid] => Some(Self::Untrack {
                pid: pid.parse().ok()?,
            }),
            ["killtree", pid] => Some(Self::KillTree {
                pid: pid.parse().ok()?,
            }),
            ["signal", pid, sig] => {
                let signal = ProcessSignal::try_from(*sig).ok()?;
                Some(Self::Signal {
                    pid: pid.parse().ok()?,
                    signal,
                })
            }
            _ => None,
        }
    }
}

/// Inline-button callback actions for system resources commands.
#[derive(Debug, Clone, PartialEq)]
pub enum SystemResourcesCallbackAction {
    /// `"sr_set_thresholds:cpu_warn:memory_warn:disk_warn:battery_low"`
    SetThresholds(Thresholds),
    /// `"sr_set_refresh_mask:cpu:memory:disks:networks:temperatures:gpus"`
    SetRefreshMask(RefreshMask),
}

impl SystemResourcesCallbackAction {
    pub fn encode(&self) -> String {
        match self {
            Self::SetThresholds(t) => format!(
                "sr_set_thresholds:{}:{}:{}:{}",
                t.cpu_warn, t.memory_warn, t.disk_warn, t.battery_low
            ),
            Self::SetRefreshMask(m) => format!(
                "sr_set_refresh_mask:{}:{}:{}:{}:{}:{}",
                u8::from(m.cpu),
                u8::from(m.memory),
                u8::from(m.disks),
                u8::from(m.networks),
                u8::from(m.temperatures),
                u8::from(m.gpus),
            ),
        }
    }

    pub fn decode(s: &str) -> Option<Self> {
        let parts: Vec<&str> = s.splitn(7, ':').collect();
        match parts.as_slice() {
            [
                "sr_set_thresholds",
                cpu_warn,
                memory_warn,
                disk_warn,
                battery_low,
            ] => Some(Self::SetThresholds(Thresholds {
                cpu_warn: cpu_warn.parse().ok()?,
                memory_warn: memory_warn.parse().ok()?,
                disk_warn: disk_warn.parse().ok()?,
                battery_low: battery_low.parse().ok()?,
            })),
            [
                "sr_set_refresh_mask",
                cpu,
                memory,
                disks,
                networks,
                temperatures,
                gpus,
            ] => Some(Self::SetRefreshMask(RefreshMask {
                cpu: *cpu != "0",
                memory: *memory != "0",
                disks: *disks != "0",
                networks: *networks != "0",
                temperatures: *temperatures != "0",
                gpus: *gpus != "0",
            })),
            _ => None,
        }
    }
}

/// Inline-button callback actions for systemd unit control.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SystemdCallbackAction {
    /// `"sd_control:nginx.service:restart"`
    Control {
        unit_name: String,
        action: ServiceAction,
    },
}

impl SystemdCallbackAction {
    pub fn encode(&self) -> String {
        match self {
            Self::Control { unit_name, action } => {
                let data = format!("sd_control:{}:{}", unit_name, action.as_str());
                if data.len() <= MAX_CALLBACK_DATA_BYTES {
                    return data;
                }
                // too long for Telegram: send a reference instead ('#' can't appear in unit names)
                format!(
                    "sd_control:#{}:{}",
                    long_unit_ref(unit_name),
                    action.as_str()
                )
            }
        }
    }

    pub fn decode(s: &str) -> Option<Self> {
        // the action is last and has no ':', so the unit name keeps any ':' it has
        let (unit_name, action) = s.strip_prefix("sd_control:")?.rsplit_once(':')?;
        let action = ServiceAction::try_from(action).ok()?;
        let unit_name = match unit_name.strip_prefix('#') {
            Some(n) => long_unit_name(n.parse().ok()?)?,
            None => unit_name.to_string(),
        };
        Some(Self::Control { unit_name, action })
    }
}

/// Telegram rejects a message whose button callback data is longer than this.
const MAX_CALLBACK_DATA_BYTES: usize = 64;

// shortcut: unit names too long for callback data live here until restart, so
// their buttons stop working after one; it only grows with distinct long names
static LONG_UNIT_NAMES: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn long_unit_ref(name: &str) -> usize {
    let mut names = LONG_UNIT_NAMES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    names.iter().position(|n| n == name).unwrap_or_else(|| {
        let i = names.len();
        names.push(name.to_string());
        i
    })
}

fn long_unit_name(n: usize) -> Option<String> {
    let names = LONG_UNIT_NAMES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    names.get(n).cloned()
}

/// Inline-button callback actions for docker container commands.
/// Encoded as `"dc_<action>:<id>"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DockerCallbackAction {
    Stop { id: String },
    Start { id: String },
    Kill { id: String },
    Restart { id: String },
    Pause { id: String },
    Unpause { id: String },
}

impl DockerCallbackAction {
    pub fn encode(&self) -> String {
        match self {
            Self::Stop { id } => format!("dc_stop:{id}"),
            Self::Start { id } => format!("dc_start:{id}"),
            Self::Kill { id } => format!("dc_kill:{id}"),
            Self::Restart { id } => format!("dc_restart:{id}"),
            Self::Pause { id } => format!("dc_pause:{id}"),
            Self::Unpause { id } => format!("dc_unpause:{id}"),
        }
    }

    pub fn decode(s: &str) -> Option<Self> {
        let (prefix, id) = s.split_once(':')?;
        let id = id.to_string();
        match prefix {
            "dc_stop" => Some(Self::Stop { id }),
            "dc_start" => Some(Self::Start { id }),
            "dc_kill" => Some(Self::Kill { id }),
            "dc_restart" => Some(Self::Restart { id }),
            "dc_pause" => Some(Self::Pause { id }),
            "dc_unpause" => Some(Self::Unpause { id }),
            _ => None,
        }
    }
}

/// A pollable subsystem, shared by the Telegram and Slack settings menus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subsystem {
    ProcessTracker,
    ScreenCapture,
    SystemResources,
    Systemd,
    DockerTracker,
}

impl Subsystem {
    pub const fn label(&self) -> &'static str {
        match self {
            Self::ProcessTracker => "Process Tracker",
            Self::ScreenCapture => "Screen Capture",
            Self::SystemResources => "System Resources",
            Self::Systemd => "Systemd",
            Self::DockerTracker => "Docker Tracker",
        }
    }
}
