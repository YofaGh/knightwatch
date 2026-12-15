#![allow(
    clippy::assert_is_empty,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use crossterm::event::{KeyCode, KeyModifiers};
use serde_json::json;
use std::{
    collections::VecDeque,
    time::{Duration, SystemTime},
};

use kw_types::resources::AlarmSnapshot;

use super::*;
use crate::{
    data::{Monitor, Store},
    test_fixtures::{draw, info_all_on, key, snapshot, store_with},
};

fn loaded() -> Store {
    let mut s = store_with(info_all_on());
    let mut snap = snapshot();
    snap.gpus = vec![
        serde_json::from_value(json!({
            "name": "Sample GPU", "usage_percent": 12.0, "vram_used_bytes": 1024,
            "vram_total_bytes": 4096, "vram_used_percent": 25.0, "temperature_celsius": 50.0,
            "power_draw_watts": 30.0, "power_limit_watts": 120.0, "fan_speed_percent": [40.0]
        }))
        .unwrap(),
    ];
    snap.battery = Some(
        serde_json::from_value(json!({
            "charge_percent": 80.0, "state": "Charging", "time_to_empty_secs": null,
            "time_to_full_secs": 3600, "power_draw_watts": null, "cycle_count": null,
            "health_percent": null
        }))
        .unwrap(),
    );
    s.system.set(snap);
    s
}

fn ctx(s: &Store) -> Ctx<'_> {
    Ctx {
        store: s,
        can_act: true,
    }
}

fn page_screen(page: &mut MachinePage, s: &Store, w: u16, h: u16) -> String {
    draw(w, h, |f| page.render(f, f.area(), &ctx(s)))
}

fn screen(s: &Store, w: u16, h: u16) -> String {
    page_screen(&mut MachinePage::default(), s, w, h)
}

fn press(page: &mut MachinePage, s: &Store, code: KeyCode) -> Outcome {
    page.key(key(code), &ctx(s))
}

fn section_text(secs: &[Section], title: &str) -> String {
    secs.iter()
        .filter(|s| s.title == title)
        .flat_map(|s| s.lines.iter().map(ToString::to_string))
        .collect::<Vec<_>>()
        .join("\n")
}

fn all_text(secs: &[Section]) -> String {
    secs.iter()
        .map(|s| section_text(secs, s.title))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn every_section_appears_when_reported() {
    let secs = sections(&loaded(), 80);
    let titles: Vec<_> = secs.iter().map(|s| s.title).collect();
    assert_eq!(
        titles,
        [
            "Host", "CPU", "Memory", "Disks", "Network", "GPU", "Battery", "Thermals"
        ]
    );
    let out = all_text(&secs);
    for want in [
        "atlas-01",
        "eth0",
        "Sample GPU",
        "fans 40%",
        "full in 1h",
        "coretemp",
    ] {
        assert!(out.contains(want), "{want}: {out}");
    }
}

#[test]
fn unreported_sections_are_left_out() {
    let mut s = store_with(info_all_on());
    let mut snap = snapshot();
    snap.temperatures.clear();
    snap.disks.clear();
    snap.networks.clear();
    s.system.set(snap);
    let titles: Vec<_> = sections(&s, 80).iter().map(|s| s.title).collect();
    assert_eq!(titles, ["Host", "CPU", "Memory"]);
}

#[test]
fn host_shows_health_cpu_shows_load_and_memory_shows_swap() {
    let secs = sections(&loaded(), 80);
    assert!(section_text(&secs, "Host").contains("warning"));
    assert!(section_text(&secs, "CPU").contains("2.70 2.10 1.80"));
    let mem = section_text(&secs, "Memory");
    assert!(mem.contains("Swap"), "{mem}");
    assert!(mem.contains("512.0 MB"), "{mem}");
}

#[test]
fn history_rows_show_a_full_and_an_empty_value() {
    let v: VecDeque<u64> = [0, 100].into();
    assert_eq!(history_rows(&v, 2, 3), [" █", " █", "▁█"]);
}

#[test]
fn history_rows_with_no_values_are_blank() {
    assert_eq!(history_rows(&VecDeque::new(), 4, 3), ["    "; 3]);
}

#[test]
fn two_columns_at_120_one_at_119() {
    let s = loaded();
    let right = ["Disks", "Network", "GPU", "Battery", "Thermals"];
    let first_row = |out: &str| out.lines().next().unwrap().to_string();
    let wide = first_row(&screen(&s, 120, 40));
    assert!(right.iter().any(|t| wide.contains(t)), "{wide}");
    let narrow = first_row(&screen(&s, 119, 60));
    assert!(!right.iter().any(|t| narrow.contains(t)), "{narrow}");
}

#[test]
fn arrows_and_wheel_scroll_and_stop_at_the_end() {
    let s = loaded();
    let mut p = MachinePage::default();
    assert!(p.hints(&ctx(&s)).is_empty());
    assert!(page_screen(&mut p, &s, 80, 10).contains("Host"));
    assert!(!p.hints(&ctx(&s)).is_empty());
    for _ in 0..200 {
        press(&mut p, &s, KeyCode::Down);
    }
    let end = page_screen(&mut p, &s, 80, 10);
    assert!(!end.contains("Host"), "{end}");
    assert!(end.contains("coretemp"), "{end}");
    press(&mut p, &s, KeyCode::Home);
    assert!(page_screen(&mut p, &s, 80, 10).contains("Host"));
    let wheel = MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 0,
        row: 0,
        modifiers: KeyModifiers::NONE,
    };
    p.mouse(wheel, &ctx(&s));
    assert_eq!(p.scroll, 1);
}

#[test]
fn no_scroll_hints_when_everything_fits() {
    let s = loaded();
    let mut p = MachinePage::default();
    page_screen(&mut p, &s, 80, 80);
    assert!(p.hints(&ctx(&s)).is_empty());
    press(&mut p, &s, KeyCode::Down);
    assert_eq!(p.scroll, 0);
}

#[test]
fn scroll_clamps_when_content_shrinks() {
    let mut s = loaded();
    let mut p = MachinePage::default();
    page_screen(&mut p, &s, 80, 10);
    press(&mut p, &s, KeyCode::End);
    let was = p.scroll;
    assert!(was > 0);
    s.system.value.as_mut().unwrap().gpus.clear();
    s.system.value.as_mut().unwrap().battery = None;
    page_screen(&mut p, &s, 80, 10);
    assert!(p.scroll < was);
    assert_eq!(p.scroll, p.max_scroll);
}

#[test]
fn active_alarm_section_appears_with_duration() {
    let mut s = loaded();
    let since = SystemTime::now() - Duration::from_secs(125);
    let on = json!({"active": true, "since": since});
    let off = json!({"active": false, "since": null});
    let alarms: AlarmSnapshot = serde_json::from_value(
        json!({"cpu": on, "memory": off, "disks": [["/", off]], "battery_low": off}),
    )
    .unwrap();
    s.alarms.set(alarms);
    assert_eq!(sections(&s, 80)[0].title, "Active alarms");
    let out = screen(&s, 80, 30);
    assert!(out.contains("CPU  over limit for 2m"), "{out}");
    assert!(
        out.lines().next().unwrap().contains("Active alarms"),
        "{out}"
    );
}

#[test]
fn failure_keeps_values_and_says_what_failed() {
    let mut s = loaded();
    s.system.fail("connection refused".to_string());
    let out = screen(&s, 100, 40);
    assert!(out.contains("Update failed"), "{out}");
    assert!(out.contains("connection refused"), "{out}");
    assert!(out.contains("atlas-01"), "{out}");
}

#[test]
fn paused_is_labeled_possibly_out_of_date() {
    let s = loaded();
    s.controls.get(Monitor::System).lock().unwrap().paused = true;
    assert!(screen(&s, 100, 40).contains("data may be out of date"));
}

#[test]
fn waiting_before_first_snapshot() {
    let s = store_with(info_all_on());
    assert!(screen(&s, 80, 20).contains("Waiting for data"));
}

#[test]
fn server_text_is_one_row_and_cut_to_width() {
    let mut s = store_with(info_all_on());
    let mut snap = snapshot();
    snap.host.hostname = Some(format!("evil\nhost{}", "x".repeat(200)));
    snap.disks[0].mount_point = format!("/mnt\n/very/long{}", "y".repeat(200));
    s.system.set(snap);
    let secs = sections(&s, 40);
    for l in secs.iter().flat_map(|s| &s.lines) {
        assert!(l.width() <= 40, "{l}");
        assert!(
            l.spans
                .iter()
                .all(|sp| !sp.content.contains(char::from(10)))
        );
    }
}

#[test]
fn two_columns_scroll_to_the_end_of_a_tall_section() {
    let mut s = loaded();
    let snap = s.system.value.as_mut().unwrap();
    let disk = snap.disks[0].clone();
    snap.disks = (0..30)
        .map(|i| kw_types::resources::DiskSnapshot {
            mount_point: format!("/mnt/d{i}"),
            ..disk.clone()
        })
        .collect();
    let mut p = MachinePage::default();
    assert!(!page_screen(&mut p, &s, 120, 20).contains("/mnt/d29"));
    press(&mut p, &s, KeyCode::End);
    let end = page_screen(&mut p, &s, 120, 20);
    assert!(end.contains("/mnt/d29"), "{end}");
}

#[test]
fn scroll_clamps_when_the_window_grows() {
    let s = loaded();
    let mut p = MachinePage::default();
    page_screen(&mut p, &s, 80, 10);
    press(&mut p, &s, KeyCode::End);
    assert!(p.scroll > 0);
    assert!(page_screen(&mut p, &s, 80, 80).contains("Host"));
    assert_eq!(p.scroll, 0);
}

#[test]
fn zero_critical_temperature_is_not_flagged() {
    let mut s = loaded();
    s.system.value.as_mut().unwrap().temperatures[0].temperature_critical_celsius = Some(0.0);
    let out = all_text(&sections(&s, 80));
    assert!(out.contains("61°C ok"), "{out}");
}

#[test]
fn a_rule_goes_between_items_but_not_around_them() {
    let mut s = loaded();
    let snap = s.system.value.as_mut().unwrap();
    let disk = snap.disks[0].clone();
    snap.disks = vec![disk.clone(), disk];
    let secs = sections(&s, 40);
    let lines: Vec<_> = secs
        .iter()
        .find(|s| s.title == "Disks")
        .unwrap()
        .lines
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(lines.len(), 5, "{lines:?}");
    assert_eq!(lines[2], "─".repeat(40));
    let one_item = section_text(&secs, "GPU");
    assert!(!one_item.contains('─'), "{one_item}");
}

#[test]
fn headings_are_ruled_to_the_column_and_columns_get_a_divider() {
    let s = loaded();
    let first = screen(&s, 120, 40);
    let first = first.lines().next().unwrap().to_string();
    let chars: Vec<char> = first.chars().collect();
    assert!(first.starts_with("Host ─"), "{first}");
    assert_eq!(chars[58], '─', "{first}");
    assert_eq!(chars[59], '│', "{first}");
    assert_eq!(chars[60], ' ', "{first}");
    assert!(!screen(&s, 119, 40).contains('│'));
}

// drift D3: the CPU and RAM bars follow the server's warn levels
#[test]
fn usage_bars_are_coloured_by_the_server_thresholds() {
    let first_color = |s: &Store, title: &str| {
        let all = sections(s, 120);
        let section = all.iter().find(|x| x.title == title).unwrap();
        section.lines[0].spans[1].style.fg
    };
    let mut s = loaded();
    assert_eq!(first_color(&s, "CPU"), Some(theme::SUCCESS));
    assert_eq!(first_color(&s, "Memory"), Some(theme::SUCCESS));
    s.thresholds.set(kw_types::resources::Thresholds {
        cpu_warn: 30.0,
        memory_warn: 60.0,
        disk_warn: 90.0,
        battery_low: 20.0,
    });
    assert_eq!(first_color(&s, "CPU"), Some(theme::WARNING));
    assert_eq!(first_color(&s, "Memory"), Some(theme::WARNING));
}
