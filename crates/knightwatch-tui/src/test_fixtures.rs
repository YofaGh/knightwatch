//! Sample data shared by unit tests. Shapes follow `scripts/simulation/dashboard_api.py`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Frame, Terminal, backend::TestBackend, buffer::Cell};
use serde_json::json;

use kw_types::{
    Info,
    docker::{ContainerHealth, ContainerSnapshot, ContainerStats, ContainerStatus},
    process::{ProcessSnapshot, ProcessState, ProcessTree},
    resources::{AlarmSnapshot, SystemSnapshot},
    systemd::{UnitActiveState, UnitLoadState, UnitSnapshot, UnitType},
};

use crate::data::{Controls, Store};

const MB: u64 = 1024 * 1024;
const GB: u64 = 1024 * MB;

fn info(on: bool) -> Info {
    Info {
        auth_enabled: false,
        shutdown_enabled: on,
        blind: !on,
        pid: if on { vec![1234] } else { vec![] },
        top_processes: on,
        limit_processes: 5,
        telegram_bot: on,
        slack_bot: on,
        system_resources: on,
        systemd: on,
        docker: on,
        allow_process_commands: on,
        allow_screen_commands: on,
        allow_system_resources_commands: on,
        allow_systemd_commands: on,
        allow_docker_commands: on,
    }
}

/// Every monitor on, every command allowed, auth off.
pub fn info_all_on() -> Info {
    info(true)
}

/// Every monitor off (blind), no commands.
pub fn info_all_off() -> Info {
    info(false)
}

pub fn container(
    name: &str,
    status: ContainerStatus,
    health: ContainerHealth,
) -> ContainerSnapshot {
    let id = format!("{name:0<64}");
    ContainerSnapshot {
        short_id: id.chars().take(12).collect(),
        id,
        name: name.to_string(),
        image: format!("{name}:latest"),
        status,
        health,
        stats: Some(ContainerStats {
            cpu_percent: 3.5,
            memory_bytes: 256 * MB,
            memory_limit_bytes: GB,
            memory_percent: Some(0.25),
            net_rx_bytes: 48 * MB,
            net_tx_bytes: 12 * MB,
            block_read_bytes: 96 * MB,
            block_write_bytes: 24 * MB,
            pid_count: 7,
        }),
    }
}

pub fn unit(name: &str, state: UnitActiveState) -> UnitSnapshot {
    let active = state == UnitActiveState::Active;
    UnitSnapshot {
        unit_name: name.to_string(),
        unit_type: UnitType::Service,
        load_state: UnitLoadState::Loaded,
        active_state: state,
        sub_state: if active { "running" } else { "dead" }.to_string(),
        description: "Sample unit".to_string(),
        main_pid: active.then_some(4321),
        memory_bytes: active.then_some(48 * MB),
        cpu_usage_ns: None,
        restart_count: Some(0),
        since: active.then(|| "2026-11-03T12:00:00+00:00".to_string()),
        fragment_path: Some(format!("/lib/systemd/system/{name}")),
    }
}

fn process(pid: u32, state: ProcessState) -> ProcessSnapshot {
    ProcessSnapshot {
        pid,
        name: format!("proc{pid}"),
        state,
        cpu_usage: 1.2,
        memory_bytes: 48 * MB,
        disk_usage: 4096,
        cwd: None,
        cmdline: vec![],
        open_files: vec![],
        io_stats: None,
    }
}

/// A tree rooted at `pid` with one child; `root_state: None` means the root has exited.
pub fn tree(pid: u32, root_state: Option<ProcessState>) -> ProcessTree {
    ProcessTree {
        root_pid: pid,
        root: root_state.map(|s| process(pid, s)),
        children: vec![process(pid.saturating_add(1), ProcessState::Sleeping)],
        child_count: 1,
        work_done: false,
        timestamp: "2026-11-04T12:00:00+00:00".to_string(),
    }
}

pub fn snapshot() -> SystemSnapshot {
    serde_json::from_value(json!({
        "timestamp": "2026-11-04T12:00:00+00:00",
        "cpu": {
            "usage_percent": 34.0,
            "cores": [
                {"name": "cpu0", "usage_percent": 22.0, "frequency_mhz": 3200},
                {"name": "cpu1", "usage_percent": 41.0, "frequency_mhz": 3200}
            ],
            "frequency_mhz": 3200,
            "brand": "Sample CPU",
            "physical_core_count": 2,
            "load_avg": {"one": 2.7, "five": 2.1, "fifteen": 1.8}
        },
        "memory": {
            "total_bytes": 16 * GB,
            "used_bytes": 11 * GB,
            "available_bytes": 5 * GB,
            "free_bytes": GB,
            "used_percent": 70.0,
            "swap_total_bytes": 4 * GB,
            "swap_used_bytes": GB / 2,
            "swap_free_bytes": 3 * GB,
            "swap_used_percent": 10.0
        },
        "disks": [
            {"name": "/dev/sda1", "mount_point": "/", "file_system": "ext4", "kind": "Ssd",
             "is_removable": false, "total_bytes": 200 * GB, "used_bytes": 184 * GB,
             "available_bytes": 16 * GB, "used_percent": 92.0}
        ],
        "networks": [
            {"interface": "eth0", "rx_bytes_per_sec": 4 * MB, "tx_bytes_per_sec": MB,
             "rx_total_bytes": 18 * GB, "tx_total_bytes": 3 * GB,
             "rx_packets_per_sec": 900, "tx_packets_per_sec": 400, "rx_errors": 0, "tx_errors": 0}
        ],
        "gpus": [],
        "battery": null,
        "temperatures": [
            {"label": "coretemp Package id 0", "temperature_celsius": 61.0,
             "temperature_max_celsius": 79.0, "temperature_critical_celsius": 100.0}
        ],
        "host": {"hostname": "atlas-01", "os_name": "Debian GNU/Linux 12",
                 "kernel_version": "6.1.0-18-amd64", "cpu_arch": "x86_64",
                 "uptime_secs": 1_036_800, "process_count": 214},
        "health": "Warning"
    }))
    .unwrap()
}

pub fn alarms_clear() -> AlarmSnapshot {
    let clear = json!({"active": false, "since": null});
    serde_json::from_value(json!({
        "cpu": clear,
        "memory": clear,
        "disks": [["/", clear]],
        "battery_low": clear
    }))
    .unwrap()
}

pub fn store_with(info: Info) -> Store {
    Store::new(info, Controls::default())
}

/// Draws `f` on a `w` by `h` test terminal and returns the screen, one row per line.
pub fn draw(w: u16, h: u16, f: impl FnOnce(&mut Frame)) -> String {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(f).unwrap();
    terminal
        .backend()
        .buffer()
        .content()
        .chunks(usize::from(w.max(1)))
        .map(|row| row.iter().map(Cell::symbol).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

pub fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}
