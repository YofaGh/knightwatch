use serde_json::json;

use kw_types::{event, resources::SystemSnapshot};

use crate::process_tracker::ProcessUsage;

#[derive(Debug, Clone, serde::Serialize)]
pub enum SystemResourcesEvent {
    /// Emitted on the very first tick; establishes a baseline for all metrics.
    InitialSnapshot { snapshot: SystemSnapshot },

    /// Emitted every tick with fresh readings for all subsystems.
    Tick { snapshot: SystemSnapshot },

    /// CPU usage crossed a threshold (aggregate across all cores).
    CpuThresholdExceeded {
        usage_percent: f32,
        threshold: f32,
        /// By CPU. Empty when the process tracker had no fresh list.
        top_processes: Vec<ProcessUsage>,
    },

    /// Memory usage crossed a threshold.
    MemoryThresholdExceeded {
        used_percent: f32,
        threshold: f32,
        /// By memory. Empty when the process tracker had no fresh list.
        top_processes: Vec<ProcessUsage>,
    },

    /// A disk's used percentage crossed a threshold.
    DiskThresholdExceeded {
        mount_point: String,
        used_percent: f32,
        threshold: f32,
    },

    /// Battery is discharging and has fallen below a threshold.
    BatteryLow { charge_percent: f32, threshold: f32 },

    /// Battery state changed (e.g. plugged in / unplugged).
    BatteryStateChanged {
        state: kw_types::resources::BatteryState,
    },
    /// A user issued a mutating command (action or poll-control),
    /// along with whether it succeeded.
    CommandExecuted {
        user: crate::prelude::DisplayUser,
        action: super::commands::SystemResourcesCommandAction,
        success: bool,
        error: Option<String>,
    },
}

/// Leaves `top_processes` out when there is no list.
fn usage_alert_data(
    usage_percent: f32,
    threshold: f32,
    top_processes: &[ProcessUsage],
) -> serde_json::Value {
    let mut data = json!({ "usage_percent": usage_percent, "threshold": threshold });
    if !top_processes.is_empty()
        && let Some(data) = data.as_object_mut()
    {
        data.insert("top_processes".to_string(), json!(top_processes));
    }
    data
}

impl From<&SystemResourcesEvent> for event::EventPayload {
    fn from(event: &SystemResourcesEvent) -> Self {
        let (event_name, data) = match event {
            SystemResourcesEvent::InitialSnapshot { snapshot } => (
                "resources.initial_snapshot",
                json!({ "snapshot": snapshot }),
            ),
            SystemResourcesEvent::Tick { snapshot } => {
                ("resources.tick", json!({ "snapshot": snapshot }))
            }
            SystemResourcesEvent::CpuThresholdExceeded {
                usage_percent,
                threshold,
                top_processes,
            } => (
                "resources.cpu_threshold_exceeded",
                usage_alert_data(*usage_percent, *threshold, top_processes),
            ),
            SystemResourcesEvent::MemoryThresholdExceeded {
                used_percent,
                threshold,
                top_processes,
            } => (
                "resources.memory_threshold_exceeded",
                usage_alert_data(*used_percent, *threshold, top_processes),
            ),
            SystemResourcesEvent::DiskThresholdExceeded {
                mount_point,
                used_percent,
                threshold,
            } => (
                "resources.disk_threshold_exceeded",
                json!({ "mount_point": mount_point, "usage_percent": used_percent, "threshold": threshold }),
            ),
            SystemResourcesEvent::BatteryLow {
                charge_percent,
                threshold,
            } => (
                "resources.battery_low",
                json!({ "charge_percent": charge_percent, "threshold": threshold }),
            ),
            SystemResourcesEvent::BatteryStateChanged { state } => {
                ("resources.battery_state_changed", json!({ "state": state }))
            }
            SystemResourcesEvent::CommandExecuted {
                user,
                action,
                success,
                error,
            } => (
                "resources.command_executed",
                json!({
                    "user": format!("{user:?}"),
                    "action": action.name(),
                    "action_detail": format!("{action:?}"),
                    "success": success,
                    "error": error,
                }),
            ),
        };
        Self::new(
            crate::utils::get_version().to_string(),
            event::EventSource::SystemResources,
            event_name,
            crate::utils::now_rfc3339(),
            data,
        )
    }
}
