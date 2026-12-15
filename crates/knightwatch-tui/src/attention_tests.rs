#![allow(
    clippy::assert_is_empty,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use std::time::{Duration, SystemTime};

use kw_types::{
    docker::{ContainerHealth as H, ContainerStatus as S},
    process::ProcessState,
    resources::AlarmSnapshot,
    systemd::{SystemdSnapshot, UnitActiveState as U},
};

use super::*;
use crate::{
    data::FeedId,
    events::{AppEvent, RequestError},
    test_fixtures::{alarms_clear, container, info_all_off, info_all_on, store_with, tree, unit},
};

fn systemd(units: Vec<kw_types::systemd::UnitSnapshot>) -> SystemdSnapshot {
    SystemdSnapshot {
        timestamp: "2026-11-04T12:00:00+00:00".to_string(),
        units,
        failed_count: 0,
        active_count: 0,
        inactive_count: 0,
    }
}

/// Every monitor on and every feed loaded with healthy data.
fn healthy() -> Store {
    let mut s = store_with(info_all_on());
    s.systemd.set(systemd(vec![unit("ok.service", U::Active)]));
    s.containers
        .set(vec![container("web", S::Running, H::Healthy)]);
    s.trees.set(vec![tree(1234, Some(ProcessState::Running))]);
    s.alarms.set(alarms_clear());
    s
}

fn pause(s: &Store, m: Monitor) {
    s.controls.get(m).lock().unwrap().paused = true;
}

#[test]
fn failed_unit_is_a_row() {
    let mut s = healthy();
    s.systemd.set(systemd(vec![
        unit("nginx.service", U::Failed),
        unit("ok.service", U::Active),
        unit("idle.service", U::Inactive),
    ]));
    let a = build(&s);
    assert_eq!(a.rows.len(), 1);
    let r = &a.rows[0];
    assert_eq!(r.target, Target::Service("nginx.service".to_string()));
    assert_eq!(
        (r.kind, r.reason, r.name.as_str()),
        ("service", "failed", "nginx.service")
    );
    assert_eq!(r.since, None);
}

#[test]
fn dead_restarting_unhealthy_containers_are_rows() {
    let mut s = healthy();
    let dead = container("dead", S::Dead, H::None);
    let restarting = container("loop", S::Restarting, H::None);
    let sick = container("sick", S::Running, H::Unhealthy);
    let ids = [dead.id.clone(), restarting.id.clone(), sick.id.clone()];
    s.containers.set(vec![
        dead,
        restarting,
        sick,
        container("web", S::Running, H::Healthy),
    ]);
    let a = build(&s);
    let got: Vec<_> = a
        .rows
        .iter()
        .map(|r| (r.kind, r.name.as_str(), r.reason))
        .collect();
    assert_eq!(
        got,
        [
            ("container", "dead", "dead"),
            ("container", "loop", "restarting"),
            ("container", "sick", "unhealthy"),
        ]
    );
    assert_eq!(a.rows[0].target, Target::Container(ids[0].clone()));
    assert_eq!(a.rows[2].target, Target::Container(ids[2].clone()));
}

#[test]
fn exited_container_is_not_a_row() {
    let mut s = healthy();
    s.containers.set(vec![container("job", S::Exited, H::None)]);
    assert!(build(&s).rows.is_empty());
}

#[test]
fn tracked_root_missing_or_gone_is_a_row() {
    let mut s = healthy();
    s.trees
        .set(vec![tree(10, None), tree(20, Some(ProcessState::Gone))]);
    let a = build(&s);
    assert_eq!(a.rows.len(), 2);
    assert_eq!(a.rows[0].target, Target::Process(10));
    assert_eq!(a.rows[0].name, "PID 10");
    assert_eq!(a.rows[1].target, Target::Process(20));
    assert_eq!(a.rows[1].name, "proc20");
    assert!(
        a.rows
            .iter()
            .all(|r| r.kind == "process" && r.reason == "gone")
    );
}

#[test]
fn running_tracked_root_is_not_a_row() {
    let s = healthy();
    assert!(build(&s).rows.is_empty());
}

#[test]
fn each_active_alarm_is_a_row_with_since() {
    let t = SystemTime::UNIX_EPOCH + Duration::from_secs(1000);
    let on = serde_json::json!({"active": true, "since": t});
    let off = serde_json::json!({"active": false, "since": null});
    let alarms: AlarmSnapshot = serde_json::from_value(serde_json::json!({
        "cpu": on, "memory": on, "disks": [["/data", on], ["/", off]], "battery_low": on
    }))
    .unwrap();
    let mut s = healthy();
    s.alarms.set(alarms);
    let a = build(&s);
    let got: Vec<_> = a.rows.iter().map(|r| (r.name.as_str(), r.reason)).collect();
    assert_eq!(
        got,
        [
            ("CPU", "over limit"),
            ("Memory", "over limit"),
            ("Disk /data", "over limit"),
            ("Battery", "low"),
        ]
    );
    assert!(
        a.rows
            .iter()
            .all(|r| r.kind == "alarm" && r.target == Target::Machine)
    );
    assert!(a.rows.iter().all(|r| r.since == Some(t)));
}

#[test]
fn rows_are_ordered_services_containers_processes_alarms() {
    let mut s = healthy();
    s.systemd.set(systemd(vec![unit("a.service", U::Failed)]));
    s.containers.set(vec![container("c", S::Dead, H::None)]);
    s.trees.set(vec![tree(5, None)]);
    let mut alarms = alarms_clear();
    alarms.cpu.active = true;
    s.alarms.set(alarms);
    let kinds: Vec<_> = build(&s).rows.iter().map(|r| r.kind).collect();
    assert_eq!(kinds, ["service", "container", "process", "alarm"]);
}

#[test]
fn workload_count_excludes_alarms() {
    let mut s = healthy();
    s.systemd.set(systemd(vec![unit("a.service", U::Failed)]));
    let mut alarms = alarms_clear();
    alarms.cpu.active = true;
    alarms.memory.active = true;
    s.alarms.set(alarms);
    let a = build(&s);
    assert_eq!(a.rows.len(), 3);
    assert_eq!(a.workload_count, 1);
}

#[test]
fn clear_only_when_every_enabled_check_succeeded() {
    let a = build(&healthy());
    assert!(a.clear && a.rows.is_empty() && a.gaps.is_empty());
}

#[test]
fn failed_check_is_a_gap_not_clear() {
    let mut s = healthy();
    s.containers.fail("boom".to_string());
    let a = build(&s);
    assert!(!a.clear);
    assert_eq!(a.gaps.len(), 1);
    assert_eq!(a.gaps[0].reason, GapReason::Failed);
    assert_eq!(a.gaps[0].message(), "Couldn't check containers");
}

#[test]
fn an_empty_list_with_a_failed_poll_status_is_not_clear() {
    for (monitor, name) in [
        (Monitor::Docker, "containers"),
        (Monitor::Processes, "processes"),
    ] {
        let mut s = healthy();
        s.containers.set(vec![]);
        s.trees.set(vec![]);
        assert!(build(&s).clear);
        s.apply(&AppEvent::FetchFailed {
            feed: FeedId::PollStatus(monitor),
            error: RequestError {
                message: "Docker tracker is not running".to_string(),
                unauthorized: false,
            },
        });
        let a = build(&s);
        assert!(!a.clear, "{name}");
        assert_eq!(a.gaps.len(), 1, "{name}");
        assert_eq!(a.gaps[0].message(), format!("Couldn't check {name}"));
    }
}

#[test]
fn paused_check_is_a_gap() {
    let s = healthy();
    pause(&s, Monitor::Systemd);
    let a = build(&s);
    assert!(!a.clear);
    assert_eq!(a.gaps.len(), 1);
    assert_eq!(a.gaps[0].message(), "Services paused, not being checked");
}

#[test]
fn loading_check_is_a_gap_not_clear() {
    let mut s = healthy();
    s.trees = Feed::default();
    let a = build(&s);
    assert!(!a.clear);
    assert_eq!(a.gaps.len(), 1);
    assert_eq!(a.gaps[0].message(), "Waiting for processes");
}

#[test]
fn stale_rows_stay_when_a_check_then_fails() {
    let mut s = healthy();
    s.containers.set(vec![container("dead", S::Dead, H::None)]);
    s.containers.fail("boom".to_string());
    let a = build(&s);
    assert_eq!(a.rows.len(), 1);
    assert_eq!(a.gaps.len(), 1);
    assert!(!a.clear);
}

#[test]
fn disabled_monitor_is_not_checked() {
    let mut s = healthy();
    s.info.docker = false;
    s.containers = Feed::default();
    let a = build(&s);
    assert!(a.gaps.is_empty());
    assert!(a.clear);
}

#[test]
fn nothing_enabled_is_not_clear() {
    let a = build(&store_with(info_all_off()));
    assert!(a.rows.is_empty() && a.gaps.is_empty());
    assert!(!a.clear);
}

#[test]
fn processes_are_checked_only_with_roots_or_commands() {
    let mut s = healthy();
    s.info.pid.clear();
    s.info.allow_process_commands = false;
    s.trees = Feed::default();
    assert!(build(&s).clear);
}
