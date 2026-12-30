use std::fmt::Write;

use super::display::SlackDisplay;
use crate::{
    bots::{
        logs::{LogLines, fit},
        mutes::MuteNote,
    },
    docker_tracker::{ContainerHealth, ContainerStatus, DockerTrackerEvent},
    process_tracker::{ProcessTrackerEvent, ProcessUsage},
    screen_capture::ScreenCaptureEvent,
    system_resources::{BatteryState, SystemHealth, SystemResourcesEvent},
    systemd::{SystemdEvent, UnitActiveState},
    utils::cut,
};

pub fn format_screen_capture_event(event: &ScreenCaptureEvent) -> String {
    match event {
        ScreenCaptureEvent::CommandExecuted {
            user,
            action,
            success,
            error,
        } => {
            let user_str = escape_mrkdwn(&user.to_string());
            let action_str = escape_mrkdwn(&action.to_string());

            if *success {
                format!(
                    "⚙️ *Command Executed*\n\
                     ├ User: `{user_str}`\n\
                     └ Action: `{action_str}`"
                )
            } else {
                let err_str = escape_mrkdwn(error.as_deref().unwrap_or("unknown error"));
                format!(
                    "⚠️ *Command Failed*\n\
                     ├ User: `{user_str}`\n\
                     ├ Action: `{action_str}`\n\
                     └ Error: `{err_str}`"
                )
            }
        }
    }
}

pub fn format_process_tracker_event(event: &ProcessTrackerEvent) -> String {
    match event {
        ProcessTrackerEvent::InitialSnapshot { root, children } => {
            let mut msg = root.as_ref().map_or_else(
                || "🟢 *Initial Snapshot*\n\n*Root:*\n_none_".to_string(),
                |root| {
                    let root_info = SlackDisplay(root);
                    format!("🟢 *Initial Snapshot*\n\n*Root:*\n{root_info}")
                },
            );
            if children.is_empty() {
                msg.push_str("\n\n*Children:* _none_");
            } else {
                let _ = write!(msg, "\n\n*Children* ({}):", children.len());
                for child in children {
                    let child_info = SlackDisplay(child);
                    let _ = write!(msg, "\n{child_info}\n");
                }
            }
            msg
        }
        ProcessTrackerEvent::ChildrenAppeared { pid, children } => {
            let mut msg = format!(
                "🆕 *New Children Appeared* ({})\n*Root:* `{pid}`",
                children.len()
            );
            for child in children {
                let info = SlackDisplay(child);
                let _ = write!(msg, "\n{info}\n");
            }
            msg
        }
        ProcessTrackerEvent::ChildrenExited { pid, children } => {
            let pid_list = children
                .iter()
                .map(|p| format!("`{p}`"))
                .collect::<Vec<_>>()
                .join(", ");
            format!("🔴 *Children Exited*\n*Root:* `{pid}`\nchildren PIDs: {pid_list}")
        }
        ProcessTrackerEvent::AllChildrenGone { pid } => {
            format!(
                "✅ *All children have exited*\n*Root:* `{pid}`\nThe root process may still be running."
            )
        }
        ProcessTrackerEvent::RootExited { pid } => {
            format!("💀 *Root Process Exited*\nPID: `{pid}`")
        }
        ProcessTrackerEvent::WorkComplete { pid } => {
            format!("✅ *Work Complete*\nPID: `{pid}`")
        }
        ProcessTrackerEvent::ProcessKilled { pid, success } => {
            if *success {
                format!("✅ *Successfully killed process*\nPID: `{pid}`")
            } else {
                format!("❌ *Failed to kill process*\nPID: `{pid}`")
            }
        }
        ProcessTrackerEvent::CommandExecuted {
            user,
            action,
            success,
            error,
        } => {
            let user_str = escape_mrkdwn(&user.to_string());
            let action_str = escape_mrkdwn(&action.to_string());

            if *success {
                format!(
                    "⚙️ *Command Executed*\n\
                     ├ User: `{user_str}`\n\
                     └ Action: `{action_str}`"
                )
            } else {
                let err_str = escape_mrkdwn(error.as_deref().unwrap_or("unknown error"));
                format!(
                    "⚠️ *Command Failed*\n\
                     ├ User: `{user_str}`\n\
                     ├ Action: `{action_str}`\n\
                     └ Error: `{err_str}`"
                )
            }
        }
    }
}

/// The list a CPU or memory alert ends with; nothing when it is empty.
fn top_processes(
    note: &str,
    list: &[ProcessUsage],
    value: impl Fn(&ProcessUsage) -> String,
) -> String {
    if list.is_empty() {
        return String::new();
    }
    let mut out = format!("\n\n*Top processes*{note}");
    for (n, p) in (1_usize..).zip(list) {
        let _ = write!(
            out,
            "\n{n}. `{}` ({})  `{}`",
            escape_mrkdwn(&cut(&p.name, 40)),
            p.pid,
            escape_mrkdwn(&value(p)),
        );
    }
    out
}

pub fn format_system_resources_event(event: &SystemResourcesEvent) -> Option<String> {
    match event {
        SystemResourcesEvent::InitialSnapshot { snapshot } => {
            let display = SlackDisplay(snapshot);
            Some(format!("🟢 *System Resources Started*\n\n{display}"))
        }
        SystemResourcesEvent::Tick { .. } => None,
        SystemResourcesEvent::CpuThresholdExceeded {
            usage_percent,
            threshold,
            top_processes: list,
        } => Some(format!(
            "⚠️ *CPU Threshold Exceeded*\n\
                 ├ Usage: `{usage_percent:.1}%`\n\
                 └ Threshold: `{threshold:.1}%`{}",
            top_processes(" (100% = one core)", list, |p| format!(
                "{:.1}%",
                p.cpu_usage
            )),
        )),
        SystemResourcesEvent::MemoryThresholdExceeded {
            used_percent,
            threshold,
            top_processes: list,
        } => Some(format!(
            "⚠️ *Memory Threshold Exceeded*\n\
                 ├ Usage: `{used_percent:.1}%`\n\
                 └ Threshold: `{threshold:.1}%`{}",
            top_processes("", list, |p| kw_utils::format_bytes(p.memory_bytes)),
        )),
        SystemResourcesEvent::DiskThresholdExceeded {
            mount_point,
            used_percent,
            threshold,
        } => Some(format!(
            "⚠️ *Disk Threshold Exceeded*\n\
                 ├ Mount: `{mount}`\n\
                 ├ Usage: `{used_percent:.1}%`\n\
                 └ Threshold: `{threshold:.1}%`",
            mount = escape_mrkdwn(mount_point),
        )),
        SystemResourcesEvent::BatteryLow {
            charge_percent,
            threshold,
        } => Some(format!(
            "🪫 *Battery Low*\n\
                 ├ Charge: `{charge_percent:.1}%`\n\
                 └ Threshold: `{threshold:.1}%`"
        )),
        SystemResourcesEvent::BatteryStateChanged { state } => {
            let (emoji, label) = match state {
                BatteryState::Charging => ("⚡", "Charging"),
                BatteryState::Discharging => ("🔋", "Discharging"),
                BatteryState::Full => ("✅", "Full"),
                BatteryState::Unknown => ("🔌", "Unknown"),
            };
            Some(format!(
                "{emoji} *Battery State Changed*\n└ State: `{label}`"
            ))
        }
        SystemResourcesEvent::CommandExecuted {
            user,
            action,
            success,
            error,
        } => {
            let user_str = escape_mrkdwn(&user.to_string());
            let action_str = escape_mrkdwn(&action.to_string());

            if *success {
                Some(format!(
                    "⚙️ *Command Executed*\n\
                     ├ User: `{user_str}`\n\
                     └ Action: `{action_str}`"
                ))
            } else {
                let err_str = escape_mrkdwn(error.as_deref().unwrap_or("unknown error"));
                Some(format!(
                    "⚠️ *Command Failed*\n\
                     ├ User: `{user_str}`\n\
                     ├ Action: `{action_str}`\n\
                     └ Error: `{err_str}`"
                ))
            }
        }
    }
}

pub fn format_systemd_event(event: &SystemdEvent) -> Option<String> {
    match event {
        SystemdEvent::Tick { .. } => None,
        SystemdEvent::InitialSnapshot { snapshot } => {
            let display = SlackDisplay(snapshot);
            Some(format!("🟢 *Systemd Started*\n\n{display}"))
        }
        SystemdEvent::UnitFailed {
            unit_name,
            previous_state,
        } => {
            let prev = previous_state.as_str();
            Some(format!(
                "🔴 *Unit Failed*\n\
                 ├ Unit: `{unit}`\n\
                 └ Was: `{prev}`",
                unit = escape_mrkdwn(unit_name),
            ))
        }
        SystemdEvent::UnitRecovered { unit_name } => Some(format!(
            "✅ *Unit Recovered*\n\
             └ Unit: `{unit}`",
            unit = escape_mrkdwn(unit_name),
        )),
        SystemdEvent::UnitAppeared { unit } => {
            Some(format!("🆕 *Unit Appeared*\n{}", SlackDisplay(unit)))
        }
        SystemdEvent::UnitDisappeared { unit_name } => Some(format!(
            "👻 *Unit Disappeared*\n\
             └ Unit: `{unit}`",
            unit = escape_mrkdwn(unit_name),
        )),
        SystemdEvent::CommandExecuted {
            user,
            action,
            success,
            error,
        } => {
            let user_str = escape_mrkdwn(&user.to_string());
            let action_str = escape_mrkdwn(&action.to_string());

            if *success {
                Some(format!(
                    "⚙️ *Command Executed*\n\
                     ├ User: `{user_str}`\n\
                     └ Action: `{action_str}`"
                ))
            } else {
                let err_str = escape_mrkdwn(error.as_deref().unwrap_or("unknown error"));
                Some(format!(
                    "⚠️ *Command Failed*\n\
                     ├ User: `{user_str}`\n\
                     ├ Action: `{action_str}`\n\
                     └ Error: `{err_str}`"
                ))
            }
        }
    }
}

pub fn format_mute_note(note: &MuteNote) -> String {
    let user = escape_mrkdwn(&note.user);
    let target = escape_mrkdwn(&note.target.to_string());
    if note.muted {
        format!("🔕 {user} muted {target} alerts for 1h")
    } else {
        format!("🔔 {user} unmuted {target} alerts")
    }
}

pub fn format_docker_tracker_event(event: &DockerTrackerEvent) -> String {
    match event {
        DockerTrackerEvent::InitialSnapshot { containers } => {
            if containers.is_empty() {
                return "🐳 *Docker Started* — no containers found.".to_string();
            }
            let body = containers
                .iter()
                .map(|c| SlackDisplay(c).to_string())
                .collect::<Vec<_>>()
                .join("\n\n");
            format!("🐳 *Docker Started* ({})\n\n{body}", containers.len())
        }
        DockerTrackerEvent::ContainersAppeared { containers } => {
            let body = containers
                .iter()
                .map(|c| SlackDisplay(c).to_string())
                .collect::<Vec<_>>()
                .join("\n\n");
            format!("🆕 *Containers Appeared* ({})\n\n{body}", containers.len())
        }
        DockerTrackerEvent::ContainersDisappeared { containers } => {
            let lines = containers
                .iter()
                .map(|c| {
                    format!(
                        "• `{}` `{}`",
                        escape_mrkdwn(&c.name),
                        escape_mrkdwn(&c.short_id)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            format!(
                "👻 *Containers Disappeared* ({})\n{lines}",
                containers.len()
            )
        }
        DockerTrackerEvent::ContainerStatusChanged {
            container,
            previous,
        } => {
            let prev = escape_mrkdwn(&previous.to_string());
            let now = escape_mrkdwn(&container.status.to_string());
            format!(
                "🔄 *Container Status Changed*\n\
                 ├ Name: `{name}`\n\
                 ├ Was: `{prev}`\n\
                 └ Now: `{now}`",
                name = escape_mrkdwn(&container.name),
            )
        }
        DockerTrackerEvent::ContainerHealthChanged {
            container,
            previous,
        } => {
            let prev = escape_mrkdwn(&previous.to_string());
            let now = escape_mrkdwn(&container.health.to_string());
            format!(
                "🏥 *Container Health Changed*\n\
                 ├ Name: `{name}`\n\
                 ├ Was: `{prev}`\n\
                 └ Now: `{now}`",
                name = escape_mrkdwn(&container.name),
            )
        }
        DockerTrackerEvent::ContainerOomKilled { id, name } => format!(
            "💥 *Container OOM Killed*\n\
             ├ Name: `{name}`\n\
             └ ID: `{id}`",
            name = escape_mrkdwn(name),
            id = escape_mrkdwn(id),
        ),
        DockerTrackerEvent::CommandExecuted {
            user,
            action,
            success,
            error,
        } => {
            let user_str = escape_mrkdwn(&user.to_string());
            let action_str = escape_mrkdwn(&action.to_string());

            if *success {
                format!(
                    "⚙️ *Command Executed*\n\
                     ├ User: `{user_str}`\n\
                     └ Action: `{action_str}`"
                )
            } else {
                let err_str = escape_mrkdwn(error.as_deref().unwrap_or("unknown error"));
                format!(
                    "⚠️ *Command Failed*\n\
                     ├ User: `{user_str}`\n\
                     ├ Action: `{action_str}`\n\
                     └ Error: `{err_str}`"
                )
            }
        }
    }
}

pub const fn unit_state_emoji(state: &UnitActiveState) -> &'static str {
    match state {
        UnitActiveState::Active => "🟢",
        UnitActiveState::Reloading => "🔄",
        UnitActiveState::Inactive => "⚫",
        UnitActiveState::Failed => "🔴",
        UnitActiveState::Activating => "🟡",
        UnitActiveState::Deactivating => "🟠",
        UnitActiveState::Maintenance => "🔧",
        UnitActiveState::Refreshing => "🔃",
    }
}

pub const fn container_status_emoji(status: &ContainerStatus) -> &'static str {
    match status {
        ContainerStatus::Running => "🟢",
        ContainerStatus::Paused => "🟡",
        ContainerStatus::Restarting => "🔄",
        ContainerStatus::Exited => "⚫",
        ContainerStatus::Dead => "🔴",
        ContainerStatus::Created => "🔵",
        ContainerStatus::Removing | ContainerStatus::Stopping => "🟠",
        ContainerStatus::Unknown(_) => "❓",
    }
}

pub const fn container_health_emoji(health: &ContainerHealth) -> &'static str {
    match health {
        ContainerHealth::Healthy => "💚",
        ContainerHealth::Unhealthy => "❤️",
        ContainerHealth::Starting => "🤍",
        ContainerHealth::None | ContainerHealth::Unknown => "🩶",
    }
}

/// The log lines of an alert, or why there are none.
pub fn format_log_lines(logs: &LogLines) -> String {
    let LogLines::Lines(lines) = logs else {
        return format!("{}.", logs.missing());
    };
    // Slack cannot escape a backtick, so a zero-width space keeps three from closing the block
    let text = fit(lines, |l| escape_mrkdwn(l).replace("``", "`\u{200b}`"));
    format!("*Last log lines*\n```\n{text}\n```")
}

pub fn escape_mrkdwn(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub const fn health_emoji(health: &SystemHealth) -> &'static str {
    match health {
        SystemHealth::Healthy => "✅",
        SystemHealth::Warning => "⚠️",
        SystemHealth::Critical => "🔴",
        SystemHealth::Unknown => "❔",
    }
}
