#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use crossterm::event::KeyCode;
use serde_json::json;
use std::time::{Duration, SystemTime};

use kw_types::{
    docker::{ContainerHealth as H, ContainerStatus as S},
    event::{EventSource, StoredEvent},
    process::ProcessState,
    systemd::{SystemdSnapshot, UnitActiveState as U},
};

use super::*;
use crate::{
    attention::Target,
    data::Store,
    test_fixtures::{
        alarms_clear, container, draw, info_all_off, info_all_on, key, snapshot, store_with, tree,
        unit,
    },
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

/// Every monitor on, every feed loaded and healthy.
fn healthy() -> Store {
    let mut s = store_with(info_all_on());
    s.system.set(snapshot());
    s.systemd.set(systemd(vec![unit("ok.service", U::Active)]));
    s.containers
        .set(vec![container("web", S::Running, H::Healthy)]);
    s.trees.set(vec![tree(1234, Some(ProcessState::Running))]);
    s.alarms.set(alarms_clear());
    s.latest_events.set(vec![]);
    s
}

fn event(n: usize) -> StoredEvent {
    StoredEvent {
        event: format!("event.{n}"),
        timestamp: format!("2026-11-04T12:00:{n:02}+00:00"),
        source: EventSource::Systemd,
        data: json!({}),
    }
}

fn screen(s: &Store, w: u16, h: u16) -> String {
    screen_of(&mut OverviewPage::default(), s, w, h)
}

fn screen_of(page: &mut OverviewPage, s: &Store, w: u16, h: u16) -> String {
    let ctx = Ctx {
        store: s,
        can_act: true,
    };
    draw(w, h, |f| page.render(f, f.area(), &ctx))
}

fn press(page: &mut OverviewPage, s: &Store, code: KeyCode) -> Outcome {
    let ctx = Ctx {
        store: s,
        can_act: true,
    };
    page.key(key(code), &ctx)
}

fn failed_unit(s: &mut Store, name: &str) {
    s.systemd.set(systemd(vec![unit(name, U::Failed)]));
}

#[test]
fn figures_show_cpu_memory_fullest_disk_and_network() {
    let out = screen(&healthy(), 80, 24);
    assert!(out.contains("34%"), "{out}");
    assert!(out.contains("70%"), "{out}");
    assert!(out.contains("92%"), "{out}");
    assert!(out.contains("4.0 MB/s"), "{out}");
    assert!(out.contains("1.0 MB/s"), "{out}");
}

#[test]
fn figures_left_out_when_system_monitoring_off() {
    let mut s = store_with(info_all_off());
    s.latest_events.set(vec![]);
    let out = screen(&s, 80, 24);
    assert!(!out.contains("CPU"), "{out}");
    assert!(!out.contains("Waiting for data"), "{out}");
}

#[test]
fn figures_waiting_before_first_snapshot() {
    let mut s = healthy();
    s.system = crate::data::Feed::default();
    assert!(screen(&s, 80, 24).contains("Waiting for data"));
}

#[test]
fn nothing_needs_attention_only_when_clear() {
    let mut s = healthy();
    assert!(screen(&s, 80, 24).contains("Nothing needs attention"));
    failed_unit(&mut s, "nginx.service");
    assert!(!screen(&s, 80, 24).contains("Nothing needs attention"));
}

#[test]
fn gaps_are_shown_with_rows() {
    let mut s = healthy();
    failed_unit(&mut s, "nginx.service");
    s.containers.fail("boom".to_string());
    let out = screen(&s, 80, 24);
    assert!(out.contains("nginx.service"), "{out}");
    assert!(out.contains("Couldn't check containers"), "{out}");
}

#[test]
fn enter_on_service_row_goes_to_service() {
    let mut s = healthy();
    failed_unit(&mut s, "nginx.service");
    let mut p = OverviewPage::default();
    assert!(matches!(
        press(&mut p, &s, KeyCode::Enter),
        Outcome::Goto(Target::Service(n)) if n == "nginx.service"
    ));
}

#[test]
fn enter_on_alarm_goes_to_machine() {
    let mut s = healthy();
    let mut a = alarms_clear();
    a.cpu.active = true;
    s.alarms.set(a);
    let mut p = OverviewPage::default();
    assert!(matches!(
        press(&mut p, &s, KeyCode::Enter),
        Outcome::Goto(Target::Machine)
    ));
}

#[test]
fn enter_with_nothing_listed_does_nothing() {
    let mut p = OverviewPage::default();
    assert!(matches!(
        press(&mut p, &healthy(), KeyCode::Enter),
        Outcome::Ignored
    ));
}

#[test]
fn action_letters_do_nothing_here() {
    let mut s = healthy();
    failed_unit(&mut s, "nginx.service");
    let mut p = OverviewPage::default();
    for c in ['s', 'r', 'k'] {
        assert!(!matches!(
            press(&mut p, &s, KeyCode::Char(c)),
            Outcome::Run(_)
        ));
    }
}

#[test]
fn alarm_shows_how_long_it_has_been_active() {
    let mut s = healthy();
    let mut a = alarms_clear();
    a.memory.active = true;
    a.memory.since = Some(SystemTime::now() - Duration::from_mins(5));
    s.alarms.set(a);
    let out = screen(&s, 80, 24);
    assert!(out.contains("for 5m"), "{out}");
}

#[test]
fn latest_events_show_five_at_80_by_24_and_more_when_tall() {
    let mut s = healthy();
    s.latest_events.set((0..20).map(event).collect());
    let count = |out: &str| out.matches("event.").count();
    let short = screen(&s, 80, 24);
    assert_eq!(count(&short), 5, "{short}");
    assert!(short.contains("Time (UTC)"), "{short}");
    assert!(short.contains("12:00:03"), "{short}");
    assert!(count(&screen(&s, 80, 50)) > 5);
}

#[test]
fn empty_events_say_so() {
    assert!(screen(&healthy(), 80, 24).contains("No events yet"));
}

#[test]
fn long_list_scrolls_with_selection() {
    let mut s = healthy();
    let units = (0..30)
        .map(|i| unit(&format!("svc{i:02}.service"), U::Failed))
        .collect();
    s.systemd.set(systemd(units));
    let mut p = OverviewPage::default();
    assert!(!screen_of(&mut p, &s, 80, 24).contains("svc29.service"));
    for _ in 0..40 {
        press(&mut p, &s, KeyCode::Down);
    }
    let out = screen_of(&mut p, &s, 80, 24);
    assert!(out.contains("svc29.service"), "{out}");
    assert!(!out.contains("svc00.service"), "{out}");
    assert!(matches!(
        press(&mut p, &s, KeyCode::Enter),
        Outcome::Goto(Target::Service(n)) if n == "svc29.service"
    ));
}

#[test]
fn with_every_monitor_off_the_list_says_so() {
    let s = store_with(info_all_off());
    let out = screen(&s, 80, 24);
    assert!(out.contains("No monitors are on"), "{out}");
    assert!(!screen(&healthy(), 80, 24).contains("No monitors are on"));
}

fn figure_colors(s: &Store) -> Vec<Option<ratatui::style::Color>> {
    let ctx = Ctx {
        store: s,
        can_act: true,
    };
    figures(&ctx)
        .iter()
        .take(3)
        .map(|l| l.spans[1].style.fg)
        .collect()
}

// drift D3: the fixture's 34% CPU, 70% memory, 92% disk against the server's default 90
#[test]
fn figures_are_coloured_by_the_server_thresholds() {
    let mut s = healthy();
    assert_eq!(
        figure_colors(&s),
        vec![
            Some(theme::SUCCESS),
            Some(theme::SUCCESS),
            Some(theme::WARNING)
        ]
    );
    s.thresholds.set(kw_types::resources::Thresholds {
        cpu_warn: 30.0,
        memory_warn: 60.0,
        disk_warn: 92.0,
        battery_low: 20.0,
    });
    assert_eq!(
        figure_colors(&s),
        vec![
            Some(theme::WARNING),
            Some(theme::WARNING),
            Some(theme::WARNING)
        ]
    );
}
