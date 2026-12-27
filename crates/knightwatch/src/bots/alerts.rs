use super::mutes::{self, MuteTarget};
use crate::{
    docker_tracker::{ContainerHealth, ContainerStatus, DockerTrackerEvent},
    prelude::*,
    process_tracker::{ProcessSignal, ProcessUsage},
    system_resources::SystemResourcesEvent,
    systemd::SystemdEvent,
};

/// Which commands the config allows. A button for any other would only fail.
#[derive(Clone, Copy)]
pub struct Allowed {
    pub process: bool,
    pub systemd: bool,
    pub docker: bool,
}

impl Allowed {
    pub fn from_settings() -> Self {
        let settings = get_settings();
        Self {
            process: settings.commands.process,
            systemd: settings.systemd_commands_active(),
            docker: settings.docker_commands_active(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlertButton {
    Kill {
        pid: u32,
        start_time: u64,
        name: String,
    },
    RestartUnit(String),
    /// Takes the 12-character short ID: the full one does not fit a Telegram button.
    RestartContainer(String),
    Mute(MuteTarget),
}

impl AlertButton {
    /// Names repeat, so the label carries the PID too.
    pub fn kill_label(name: &str, pid: u32) -> String {
        format!("Kill {} ({pid})", crate::utils::cut(name, 25))
    }
}

pub trait AlertEvent {
    /// What a mute has to cover to silence this event. `None` if nothing can.
    fn mute_target(&self) -> Option<MuteTarget>;

    /// The buttons besides Mute. `None` for an event that needs no action, which gets no
    /// Mute either.
    fn commands(&self, allowed: Allowed) -> Option<Vec<AlertButton>>;

    fn buttons(&self, allowed: Allowed) -> Vec<AlertButton> {
        let Some(mut buttons) = self.commands(allowed) else {
            return Vec::new();
        };
        buttons.extend(self.mute_target().map(AlertButton::Mute));
        buttons
    }
}

/// The buttons to send the event with, or `None` if it is muted and should not be sent.
pub fn to_send(event: &impl AlertEvent, allowed: Allowed) -> Option<Vec<AlertButton>> {
    if event.mute_target().is_some_and(|t| mutes::is_muted(&t)) {
        return None;
    }
    Some(event.buttons(allowed))
}

/// Lets the process shut down cleanly where the OS can ask it to.
pub const fn alert_kill_signal() -> ProcessSignal {
    if cfg!(windows) {
        ProcessSignal::Kill
    } else {
        ProcessSignal::Term
    }
}

impl AlertEvent for SystemResourcesEvent {
    fn mute_target(&self) -> Option<MuteTarget> {
        match self {
            Self::CpuThresholdExceeded { .. } => Some(MuteTarget::Cpu),
            Self::MemoryThresholdExceeded { .. } => Some(MuteTarget::Memory),
            Self::DiskThresholdExceeded { mount_point, .. } => {
                Some(MuteTarget::Disk(mount_point.clone()))
            }
            Self::BatteryLow { .. } | Self::BatteryStateChanged { .. } => Some(MuteTarget::Battery),
            Self::InitialSnapshot { .. } | Self::Tick { .. } | Self::CommandExecuted { .. } => None,
        }
    }

    fn commands(&self, allowed: Allowed) -> Option<Vec<AlertButton>> {
        match self {
            Self::CpuThresholdExceeded { top_processes, .. }
            | Self::MemoryThresholdExceeded { top_processes, .. } => Some(if allowed.process {
                top_processes.iter().map(kill_button).collect()
            } else {
                Vec::new()
            }),
            Self::DiskThresholdExceeded { .. } | Self::BatteryLow { .. } => Some(Vec::new()),
            Self::BatteryStateChanged { .. }
            | Self::InitialSnapshot { .. }
            | Self::Tick { .. }
            | Self::CommandExecuted { .. } => None,
        }
    }
}

fn kill_button(p: &ProcessUsage) -> AlertButton {
    AlertButton::Kill {
        pid: p.pid,
        start_time: p.start_time,
        name: p.name.clone(),
    }
}

impl AlertEvent for SystemdEvent {
    fn mute_target(&self) -> Option<MuteTarget> {
        match self {
            Self::UnitFailed { unit_name, .. }
            | Self::UnitRecovered { unit_name }
            | Self::UnitDisappeared { unit_name } => Some(MuteTarget::Unit(unit_name.clone())),
            Self::UnitAppeared { unit } => Some(MuteTarget::Unit(unit.unit_name.clone())),
            Self::InitialSnapshot { .. } | Self::Tick { .. } | Self::CommandExecuted { .. } => None,
        }
    }

    fn commands(&self, allowed: Allowed) -> Option<Vec<AlertButton>> {
        let Self::UnitFailed { unit_name, .. } = self else {
            return None;
        };
        let restart = AlertButton::RestartUnit(unit_name.clone());
        Some(allowed.systemd.then_some(restart).into_iter().collect())
    }
}

impl AlertEvent for DockerTrackerEvent {
    fn mute_target(&self) -> Option<MuteTarget> {
        match self {
            Self::ContainerStatusChanged { container, .. }
            | Self::ContainerHealthChanged { container, .. } => {
                Some(MuteTarget::Container(container.name.clone()))
            }
            Self::ContainerOomKilled { name, .. } => Some(MuteTarget::Container(name.clone())),
            Self::InitialSnapshot { .. }
            | Self::ContainersAppeared { .. }
            | Self::ContainersDisappeared { .. }
            | Self::CommandExecuted { .. } => None,
        }
    }

    fn commands(&self, allowed: Allowed) -> Option<Vec<AlertButton>> {
        let short_id = match self {
            Self::ContainerStatusChanged { container, .. }
                if matches!(
                    container.status,
                    ContainerStatus::Exited | ContainerStatus::Dead
                ) =>
            {
                container.short_id.clone()
            }
            Self::ContainerHealthChanged { container, .. }
                if container.health == ContainerHealth::Unhealthy =>
            {
                container.short_id.clone()
            }
            Self::ContainerOomKilled { id, .. } => id.chars().take(12).collect(),
            _ => return None,
        };
        let restart = AlertButton::RestartContainer(short_id);
        Some(allowed.docker.then_some(restart).into_iter().collect())
    }
}

#[cfg(test)]
#[path = "alerts_tests.rs"]
mod tests;
