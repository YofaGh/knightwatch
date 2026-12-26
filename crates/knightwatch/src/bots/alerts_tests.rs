use kw_types::systemd::{SystemdSnapshot, UnitActiveState, UnitLoadState, UnitSnapshot, UnitType};

use super::*;
use crate::{
    docker_tracker::{ContainerHealth, ContainerSnapshot, ContainerStatus},
    process_tracker::ProcessUsage,
    system_resources::BatteryState,
};

const ALL: Allowed = Allowed {
    process: true,
    systemd: true,
    docker: true,
};
const NONE: Allowed = Allowed {
    process: false,
    systemd: false,
    docker: false,
};
const FULL_ID: &str = "abc123def4567890abc123def4567890abc123def4567890abc123def4567890";

fn usage(pid: u32, name: &str) -> ProcessUsage {
    ProcessUsage {
        pid,
        name: name.into(),
        cpu_usage: 50.0,
        memory_bytes: 1024,
        start_time: 100,
    }
}

fn kill(pid: u32, name: &str) -> AlertButton {
    AlertButton::Kill {
        pid,
        start_time: 100,
        name: name.into(),
    }
}

fn container(id: &str, status: ContainerStatus, health: ContainerHealth) -> ContainerSnapshot {
    ContainerSnapshot {
        id: id.into(),
        short_id: id.chars().take(12).collect(),
        name: "web".into(),
        image: "nginx".into(),
        status,
        health,
        stats: None,
    }
}

fn status_changed(id: &str, status: ContainerStatus) -> DockerTrackerEvent {
    DockerTrackerEvent::ContainerStatusChanged {
        container: container(id, status, ContainerHealth::None),
        previous: ContainerStatus::Running,
    }
}

fn health_changed(health: ContainerHealth) -> DockerTrackerEvent {
    DockerTrackerEvent::ContainerHealthChanged {
        container: container(FULL_ID, ContainerStatus::Running, health),
        previous: ContainerHealth::Starting,
    }
}

/// An alert has its own buttons plus Mute, and Mute alone when commands are off.
fn assert_alert(event: &impl AlertEvent, target: MuteTarget, own: Vec<AlertButton>) {
    assert_eq!(event.mute_target(), Some(target.clone()));
    let mute = AlertButton::Mute(target);
    let mut all = own;
    all.push(mute.clone());
    assert_eq!(event.buttons(ALL), all);
    assert_eq!(event.buttons(NONE), [mute]);
}

fn assert_no_buttons(event: &impl AlertEvent, target: Option<&MuteTarget>) {
    assert_eq!(event.mute_target().as_ref(), target);
    assert_eq!(event.buttons(ALL), []);
}

#[test]
fn cpu_and_memory_alerts_can_kill_each_listed_process() {
    let top_processes = vec![usage(1, "ffmpeg"), usage(2, "node")];
    let kills = || vec![kill(1, "ffmpeg"), kill(2, "node")];
    assert_alert(
        &SystemResourcesEvent::CpuThresholdExceeded {
            usage_percent: 95.0,
            threshold: 90.0,
            top_processes: top_processes.clone(),
        },
        MuteTarget::Cpu,
        kills(),
    );
    assert_alert(
        &SystemResourcesEvent::MemoryThresholdExceeded {
            used_percent: 95.0,
            threshold: 90.0,
            top_processes,
        },
        MuteTarget::Memory,
        kills(),
    );
}

#[test]
fn disk_and_battery_alerts_can_only_be_muted() {
    assert_alert(
        &SystemResourcesEvent::DiskThresholdExceeded {
            mount_point: "/data".into(),
            used_percent: 95.0,
            threshold: 90.0,
        },
        MuteTarget::Disk("/data".into()),
        vec![],
    );
    assert_alert(
        &SystemResourcesEvent::BatteryLow {
            charge_percent: 5.0,
            threshold: 15.0,
        },
        MuteTarget::Battery,
        vec![],
    );
    assert_no_buttons(
        &SystemResourcesEvent::BatteryStateChanged {
            state: BatteryState::Charging,
        },
        Some(&MuteTarget::Battery),
    );
}

#[test]
fn a_failed_unit_can_be_restarted() {
    let name = || "nginx.service".to_string();
    let target = || MuteTarget::Unit(name());
    assert_alert(
        &SystemdEvent::UnitFailed {
            unit_name: name(),
            previous_state: UnitActiveState::Active,
        },
        target(),
        vec![AlertButton::RestartUnit(name())],
    );
    for event in [
        SystemdEvent::UnitRecovered { unit_name: name() },
        SystemdEvent::UnitDisappeared { unit_name: name() },
        SystemdEvent::UnitAppeared {
            unit: UnitSnapshot {
                unit_name: name(),
                unit_type: UnitType::Service,
                load_state: UnitLoadState::Loaded,
                active_state: UnitActiveState::Active,
                sub_state: "running".into(),
                description: String::new(),
                main_pid: None,
                memory_bytes: None,
                cpu_usage_ns: None,
                restart_count: None,
                since: None,
                fragment_path: None,
            },
        },
    ] {
        assert_no_buttons(&event, Some(&target()));
    }
}

#[test]
fn a_stopped_unhealthy_or_oom_killed_container_can_be_restarted() {
    let target = || MuteTarget::Container("web".into());
    // the out-of-memory event has only the full ID, too long for a Telegram button
    for event in [
        status_changed(FULL_ID, ContainerStatus::Exited),
        status_changed(FULL_ID, ContainerStatus::Dead),
        health_changed(ContainerHealth::Unhealthy),
        DockerTrackerEvent::ContainerOomKilled {
            id: FULL_ID.into(),
            name: "web".into(),
        },
    ] {
        assert_alert(
            &event,
            target(),
            vec![AlertButton::RestartContainer("abc123def456".into())],
        );
    }
    for event in [
        status_changed(FULL_ID, ContainerStatus::Running),
        status_changed(FULL_ID, ContainerStatus::Paused),
        health_changed(ContainerHealth::Healthy),
    ] {
        assert_no_buttons(&event, Some(&target()));
    }
}

#[test]
fn a_recreated_container_keeps_its_mute() {
    assert_eq!(
        status_changed("aaaaaaaaaaaaaaaa", ContainerStatus::Exited).mute_target(),
        status_changed("bbbbbbbbbbbbbbbb", ContainerStatus::Exited).mute_target(),
    );
}

#[test]
fn snapshots_and_container_lists_cannot_be_muted() {
    let snapshot = SystemdSnapshot {
        units: vec![],
        timestamp: String::new(),
        failed_count: 0,
        active_count: 0,
        inactive_count: 0,
    };
    assert_no_buttons(
        &SystemdEvent::InitialSnapshot {
            snapshot: snapshot.clone(),
        },
        None,
    );
    assert_no_buttons(&SystemdEvent::Tick { snapshot }, None);
    let containers = vec![container(
        FULL_ID,
        ContainerStatus::Exited,
        ContainerHealth::None,
    )];
    for event in [
        DockerTrackerEvent::InitialSnapshot {
            containers: containers.clone(),
        },
        DockerTrackerEvent::ContainersAppeared {
            containers: containers.clone(),
        },
        DockerTrackerEvent::ContainersDisappeared { containers },
    ] {
        assert_no_buttons(&event, None);
    }
}
