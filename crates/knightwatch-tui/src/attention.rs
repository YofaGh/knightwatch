//! Rules for the Overview page's Needs attention list.
use std::time::SystemTime;

use kw_types::{
    docker::{ContainerHealth, ContainerSnapshot, ContainerStatus},
    process::{ProcessState, ProcessTree},
    resources::AlarmStatus,
    systemd::{UnitActiveState, UnitSnapshot},
};

use crate::data::{Feed, Monitor, Store};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Machine,
    /// Container id.
    Container(String),
    /// Unit name.
    Service(String),
    Process(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub target: Target,
    pub kind: &'static str,
    pub name: String,
    pub reason: &'static str,
    pub since: Option<SystemTime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapReason {
    Failed,
    Paused,
    Loading,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gap {
    pub source: &'static str,
    pub reason: GapReason,
}

impl Gap {
    pub fn message(&self) -> String {
        match self.reason {
            GapReason::Failed => format!("Couldn't check {}", self.source),
            GapReason::Paused => {
                let mut chars = self.source.chars();
                let first = chars.next().map(|c| c.to_ascii_uppercase());
                let head: String = first.into_iter().chain(chars).collect();
                format!("{head} paused, not being checked")
            }
            GapReason::Loading => format!("Waiting for {}", self.source),
        }
    }
}

#[derive(Debug, Default)]
pub struct Attention {
    pub rows: Vec<Row>,
    pub gaps: Vec<Gap>,
    pub clear: bool,
    pub workload_count: usize,
}

fn row(target: Target, kind: &'static str, name: &str, reason: &'static str) -> Row {
    Row {
        target,
        kind,
        name: name.to_string(),
        reason,
        since: None,
    }
}

fn alarm_row(rows: &mut Vec<Row>, name: &str, reason: &'static str, status: &AlarmStatus) {
    if status.active {
        rows.push(Row {
            since: status.since,
            ..row(Target::Machine, "alarm", name, reason)
        });
    }
}

/// Files one check's gap (if any) and returns its feed value for row building.
/// `unchecked` is true when the monitor reports it is not running, though its list still
/// answers (empty): that list proves nothing.
fn check<'a, T>(
    gaps: &mut Vec<Gap>,
    source: &'static str,
    feed: &'a Feed<T>,
    paused: bool,
    unchecked: bool,
) -> Option<&'a T> {
    let reason = if feed.error.is_some() || unchecked {
        Some(GapReason::Failed)
    } else if paused {
        Some(GapReason::Paused)
    } else if feed.value.is_none() {
        Some(GapReason::Loading)
    } else {
        None
    };
    gaps.extend(reason.map(|reason| Gap { source, reason }));
    feed.value.as_ref()
}

/// Why a container needs attention, if it does. The Workloads list marks the same ones.
pub const fn container_problem(c: &ContainerSnapshot) -> Option<&'static str> {
    match (&c.status, &c.health) {
        (ContainerStatus::Dead, _) => Some("dead"),
        (ContainerStatus::Restarting, _) => Some("restarting"),
        (_, ContainerHealth::Unhealthy) => Some("unhealthy"),
        _ => None,
    }
}

/// Why a unit needs attention, if it does. The Workloads list marks the same ones.
pub const fn unit_problem(u: &UnitSnapshot) -> Option<&'static str> {
    match u.active_state {
        UnitActiveState::Failed => Some("failed"),
        _ => None,
    }
}

/// Why a tracked tree needs attention, if it does: its root is missing or `Gone`.
/// The Workloads list marks the same ones.
pub const fn tree_problem(t: &ProcessTree) -> Option<&'static str> {
    match &t.root {
        Some(p) if !matches!(p.state, ProcessState::Gone) => None,
        _ => Some("gone"),
    }
}

pub fn build(store: &Store) -> Attention {
    let info = &store.info;
    let mut rows = vec![];
    let mut gaps = vec![];
    let mut checked = false;

    if Monitor::Systemd.enabled(info) {
        checked = true;
        let paused = store.paused(Monitor::Systemd);
        if let Some(s) = check(&mut gaps, "services", &store.systemd, paused, false) {
            rows.extend(s.units.iter().filter_map(|u| {
                let reason = unit_problem(u)?;
                Some(row(
                    Target::Service(u.unit_name.clone()),
                    "service",
                    &u.unit_name,
                    reason,
                ))
            }));
        }
    }

    if Monitor::Docker.enabled(info) {
        checked = true;
        let paused = store.paused(Monitor::Docker);
        if let Some(list) = check(
            &mut gaps,
            "containers",
            &store.containers,
            paused,
            store.poll_status(Monitor::Docker).error.is_some(),
        ) {
            for c in list {
                let Some(reason) = container_problem(c) else {
                    continue;
                };
                rows.push(row(
                    Target::Container(c.id.clone()),
                    "container",
                    &c.name,
                    reason,
                ));
            }
        }
    }

    // Tracked roots are only checked when some are configured or can be added.
    if !info.pid.is_empty() || info.allow_process_commands {
        checked = true;
        let paused = store.paused(Monitor::Processes);
        if let Some(trees) = check(
            &mut gaps,
            "processes",
            &store.trees,
            paused,
            store.poll_status(Monitor::Processes).error.is_some(),
        ) {
            for t in trees {
                let Some(reason) = tree_problem(t) else {
                    continue;
                };
                let name = t
                    .root
                    .as_ref()
                    .map_or_else(|| format!("PID {}", t.root_pid), |p| p.name.clone());
                rows.push(row(Target::Process(t.root_pid), "process", &name, reason));
            }
        }
    }

    if Monitor::System.enabled(info) {
        checked = true;
        let paused = store.paused(Monitor::System);
        if let Some(a) = check(&mut gaps, "alarms", &store.alarms, paused, false) {
            alarm_row(&mut rows, "CPU", "over limit", &a.cpu);
            alarm_row(&mut rows, "Memory", "over limit", &a.memory);
            for (mount, status) in &a.disks {
                alarm_row(&mut rows, &format!("Disk {mount}"), "over limit", status);
            }
            alarm_row(&mut rows, "Battery", "low", &a.battery_low);
        }
    }

    let workload_count = rows.iter().filter(|r| r.kind != "alarm").count();
    Attention {
        clear: checked && rows.is_empty() && gaps.is_empty(),
        rows,
        gaps,
        workload_count,
    }
}

#[cfg(test)]
#[path = "attention_tests.rs"]
mod tests;
