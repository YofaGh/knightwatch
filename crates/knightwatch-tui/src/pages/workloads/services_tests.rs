#![allow(
    clippy::assert_is_empty,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use crossterm::event::KeyCode;

use kw_types::systemd::UnitActiveState as A;

use super::{
    super::{Kind, WorkloadsPage},
    *,
};
use crate::{
    actions::service_label,
    attention::Target,
    data::Store,
    events::{CommandOutcome, RequestError},
    pages::{Ctx, Outcome, Page},
    test_fixtures::{draw, info_all_on, key, store_with, unit},
    widgets::theme,
};

fn snapshot(units: Vec<UnitSnapshot>) -> SystemdSnapshot {
    SystemdSnapshot {
        timestamp: "2026-11-04T12:00:00+00:00".to_string(),
        failed_count: u32::try_from(units.iter().filter(|u| u.active_state == A::Failed).count())
            .unwrap(),
        active_count: u32::try_from(units.iter().filter(|u| u.active_state == A::Active).count())
            .unwrap(),
        inactive_count: u32::try_from(
            units
                .iter()
                .filter(|u| u.active_state == A::Inactive)
                .count(),
        )
        .unwrap(),
        units,
    }
}

fn store(units: Vec<UnitSnapshot>) -> Store {
    let mut s = store_with(info_all_on());
    s.systemd.set(snapshot(units));
    s
}

fn page() -> WorkloadsPage {
    WorkloadsPage {
        kind: Kind::Services,
        ..WorkloadsPage::default()
    }
}

fn press(p: &mut WorkloadsPage, s: &Store, code: KeyCode) -> Outcome {
    p.key(
        key(code),
        &Ctx {
            store: s,
            can_act: true,
        },
    )
}

fn screen(p: &mut WorkloadsPage, s: &Store, w: u16, h: u16) -> String {
    let cx = Ctx {
        store: s,
        can_act: true,
    };
    draw(w, h, |f| p.render(f, f.area(), &cx))
}

fn of_type(name: &str, kind: UnitType) -> UnitSnapshot {
    UnitSnapshot {
        unit_type: kind,
        ..unit(name, A::Active)
    }
}

fn all_rows(units: &[UnitSnapshot], search: &str) -> Vec<TableRow> {
    rows(units, search, StateFilter::All, TypeFilter::All, true)
}

fn names(rows: &[TableRow]) -> Vec<&str> {
    rows.iter().map(|r| r.key.as_str()).collect()
}

fn err(message: &str) -> Result<CommandOutcome, RequestError> {
    Err(RequestError {
        message: message.to_string(),
        unauthorized: false,
    })
}

#[test]
fn type_filter_starts_on_service() {
    let units = vec![
        unit("a.service", A::Active),
        of_type("b.socket", UnitType::Socket),
        of_type("c.slice", UnitType::Other("slice".into())),
    ];
    let shown = rows(
        &units,
        "",
        StateFilter::default(),
        TypeFilter::default(),
        true,
    );
    assert_eq!(names(&shown), ["a.service"]);
    // Other types only show under All.
    assert_eq!(names(&all_rows(&units, "")).len(), 3);
    let sockets = rows(&units, "", StateFilter::All, TypeFilter::Socket, true);
    assert_eq!(names(&sockets), ["b.socket"]);
}

#[test]
fn f_cycles_state_and_u_cycles_type() {
    let s = store(vec![unit("a.service", A::Active)]);
    let mut p = page();
    assert_eq!(p.type_filter, TypeFilter::Service);
    assert!(screen(&mut p, &s, 100, 24).contains("type: service   state: all"));
    press(&mut p, &s, KeyCode::Char('f'));
    press(&mut p, &s, KeyCode::Char('u'));
    assert_eq!(p.state_filter, StateFilter::Active);
    assert_eq!(p.type_filter, TypeFilter::Socket);
    assert!(screen(&mut p, &s, 100, 24).contains("type: socket   state: active"));
    for _ in 0..6 {
        press(&mut p, &s, KeyCode::Char('u'));
    }
    assert_eq!(p.type_filter, TypeFilter::Service);
    // Only the list has these keys, and only for services.
    press(&mut p, &s, KeyCode::Enter);
    assert!(matches!(
        press(&mut p, &s, KeyCode::Char('f')),
        Outcome::Ignored
    ));
    let mut c = WorkloadsPage::default();
    assert!(matches!(
        press(&mut c, &s, KeyCode::Char('f')),
        Outcome::Ignored
    ));
}

#[test]
fn failed_sorts_first() {
    let units = vec![
        unit("a.service", A::Active),
        unit("b.service", A::Failed),
        unit("c.service", A::Inactive),
    ];
    let shown = all_rows(&units, "");
    assert_eq!(names(&shown), ["b.service", "a.service", "c.service"]);
    assert!(shown[0].problem && !shown[1].problem);
}

#[test]
fn search_matches_name_and_description() {
    let mut b = unit("b.service", A::Active);
    b.description = "Postgres database".to_string();
    let units = vec![unit("web.service", A::Active), b];
    assert_eq!(names(&all_rows(&units, "WEB")), ["web.service"]);
    assert_eq!(names(&all_rows(&units, "postgres")), ["b.service"]);
    assert!(all_rows(&units, "zzz").is_empty());
}

#[test]
fn missing_memory_prints_dashes_and_zero_prints_zero() {
    let none = unit("a.service", A::Inactive);
    let mut zero = unit("b.service", A::Active);
    zero.memory_bytes = Some(0);
    let shown = all_rows(&[none, zero], "");
    // Wide cells: unit, description, state, memory, restarts.
    assert_eq!(shown[0].cells[3], "--");
    assert_eq!(shown[1].cells[3], kw_utils::format_bytes(0));
    assert_eq!(shown[1].cells[4], "0");
    let mut unknown = unit("c.service", A::Active);
    unknown.restart_count = None;
    assert_eq!(all_rows(&[unknown], "")[0].cells[4], "--");
    let lines = |u: &UnitSnapshot| -> String {
        detail(u)
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    };
    let text = lines(&unit("a.service", A::Inactive));
    assert!(
        text.contains("PID      --") && text.contains("CPU time --"),
        "{text}"
    );
    let mut busy = unit("b.service", A::Active);
    busy.cpu_usage_ns = Some(0);
    busy.main_pid = Some(0);
    let text = lines(&busy);
    assert!(
        text.contains("CPU time 0ms") && text.contains("PID      0"),
        "{text}"
    );
}

#[test]
fn detail_has_type_states_pid_memory_cpu_time_restarts_since_and_path() {
    let mut u = unit("web.service", A::Active);
    u.cpu_usage_ns = Some(2_500_000_000);
    u.restart_count = Some(3);
    let text = detail(&u)
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    for want in [
        "Sample unit",
        "Type     service",
        "State    active  running",
        "Load     loaded",
        "PID      4321",
        "CPU time 2.50s",
        "Restarts 3",
        "Since    2026-11-03T12:00:00+00:00",
        "Path     /lib/systemd/system/web.service",
    ] {
        assert!(text.contains(want), "missing {want:?} in\n{text}");
    }
    assert!(text.contains(&format!(
        "Memory   {}",
        kw_utils::format_bytes(48 * 1024 * 1024)
    )));
    // Server text with control characters stays on its line.
    u.description = "a\nb".to_string();
    assert_eq!(detail(&u)[0].to_string(), "a b");
}

#[test]
fn stop_and_restart_ask_first_start_and_reload_do_not() {
    let s = store(vec![unit("web.service", A::Active)]);
    let mut p = page();
    press(&mut p, &s, KeyCode::Enter);
    for (c, risky) in [('s', true), ('r', true), ('a', false), ('l', false)] {
        let out = press(&mut p, &s, KeyCode::Char(c));
        match out {
            Outcome::Confirm {
                ref message,
                action: Action::Service { ref unit, .. },
                ..
            } => {
                assert!(risky, "{c}");
                assert_eq!(unit, "web.service");
                assert!(message.contains("web.service"), "{message}");
            }
            Outcome::Run(Action::Service { .. }) => assert!(!risky, "{c}"),
            _ => panic!("unexpected outcome for {c}"),
        }
    }
    // Without command permission, no key works.
    let mut s = store(vec![unit("web.service", A::Active)]);
    s.info.allow_systemd_commands = false;
    let mut p = page();
    press(&mut p, &s, KeyCode::Enter);
    assert!(matches!(
        press(&mut p, &s, KeyCode::Char('s')),
        Outcome::Ignored
    ));
}

#[test]
fn goto_failed_socket_clears_filters_and_search_and_lands_on_it() {
    let s = store(vec![
        unit("x.service", A::Active),
        UnitSnapshot {
            unit_type: UnitType::Socket,
            ..unit("db.socket", A::Failed)
        },
    ]);
    let mut p = page();
    press(&mut p, &s, KeyCode::Char('/'));
    press(&mut p, &s, KeyCode::Char('x'));
    press(&mut p, &s, KeyCode::Enter);
    press(&mut p, &s, KeyCode::Char('f'));
    p.focus(&Target::Service("db.socket".into()));
    assert_eq!(p.state_filter, StateFilter::All);
    assert_eq!(p.type_filter, TypeFilter::All);
    assert!(p.search.is_empty());
    assert_eq!(p.services.selected.as_deref(), Some("db.socket"));
    assert_eq!(p.open.as_deref(), Some("db.socket"));
    let out = screen(&mut p, &s, 120, 24);
    assert!(out.contains("Type     socket"), "{out}");
    // Its actions are live, and act on it.
    assert!(matches!(
        press(&mut p, &s, KeyCode::Char('a')),
        Outcome::Run(Action::Service { unit, .. }) if unit == "db.socket"
    ));
    // A unit that is not there is gone, and nothing else is touched.
    p.focus(&Target::Service("nope.service".into()));
    assert!(screen(&mut p, &s, 120, 24).contains("gone"));
    assert!(matches!(
        press(&mut p, &s, KeyCode::Char('a')),
        Outcome::Ignored
    ));
    // Filters reset for containers too.
    p.state_filter = StateFilter::Failed;
    p.focus(&Target::Container("c".into()));
    assert_eq!(p.state_filter, StateFilter::All);
}

#[test]
fn five_thousand_units_render_at_80_by_24() {
    let mut units: Vec<UnitSnapshot> = (0..5000)
        .map(|n| unit(&format!("svc{n:04}.service"), A::Active))
        .collect();
    units[4321].active_state = A::Failed;
    let s = store(units);
    let mut p = page();
    let out = screen(&mut p, &s, 80, 24);
    // The failed one is first, with its state in words, though it is last in the server's order.
    assert!(out.contains("svc4321.service"), "{out}");
    assert!(out.contains("failed"), "{out}");
    press(&mut p, &s, KeyCode::PageDown);
    press(&mut p, &s, KeyCode::Char('/'));
    for c in "svc0042".chars() {
        press(&mut p, &s, KeyCode::Char(c));
    }
    assert!(screen(&mut p, &s, 80, 24).contains("svc0042.service"));
}

#[test]
fn summary_shows_active_inactive_failed() {
    let snap = snapshot(vec![
        unit("a.service", A::Active),
        unit("b.service", A::Failed),
        unit("c.service", A::Inactive),
    ]);
    let line = summary(&snap);
    assert_eq!(line.to_string(), "1 active   1 inactive   1 failed");
    assert_eq!(line.spans[1].style.fg, Some(theme::DANGER));
    let clear = summary(&snapshot(vec![unit("a.service", A::Active)]));
    assert_eq!(clear.spans[1].style.fg, Some(theme::TEXT_DIM));
}

#[test]
fn a_result_shows_only_on_the_unit_it_was_for() {
    let s = store(vec![
        unit("a.service", A::Active),
        unit("b.service", A::Active),
    ]);
    let mut p = page();
    press(&mut p, &s, KeyCode::Enter);
    press(&mut p, &s, KeyCode::Char('s'));
    press(&mut p, &s, KeyCode::Esc);
    press(&mut p, &s, KeyCode::Down);
    press(&mut p, &s, KeyCode::Enter);
    p.note_result(service_label(ServiceAction::Stop), &err("late"));
    assert!(!screen(&mut p, &s, 120, 24).contains("late"));
    press(&mut p, &s, KeyCode::Char('l'));
    p.note_result(service_label(ServiceAction::Reload), &err("really failed"));
    let out = screen(&mut p, &s, 120, 24);
    assert!(out.contains("reload-unit failed: really failed"), "{out}");
    // A container's label never lands on a unit.
    p.note_result("stop", &err("container"));
    assert!(!screen(&mut p, &s, 120, 24).contains("container"));
}

#[test]
fn narrow_list_says_failed_and_long_text_is_in_the_detail() {
    let mut u = unit("bad.service", A::Failed);
    u.description = "A very long\ndescription".to_string();
    u.sub_state = "start-limit-hit".to_string();
    let s = store(vec![u]);
    let mut p = page();
    let out = screen(&mut p, &s, 60, 24);
    assert!(out.contains("failed"), "{out}");
    press(&mut p, &s, KeyCode::Enter);
    let out = screen(&mut p, &s, 60, 24);
    assert!(
        out.contains("start-limit-hit") && out.contains("A very long description"),
        "{out}"
    );
}

#[test]
fn hints_list_f_and_u_only_in_the_list() {
    let s = store(vec![unit("a.service", A::Active)]);
    let mut p = page();
    let cx = Ctx {
        store: &s,
        can_act: true,
    };
    let keys = |p: &WorkloadsPage| p.hints(&cx).iter().map(|h| h.0).collect::<Vec<_>>();
    assert!(keys(&p).contains(&"f") && keys(&p).contains(&"u"));
    press(&mut p, &s, KeyCode::Enter);
    assert!(!keys(&p).contains(&"f"));
}

#[test]
fn failed_units_hidden_by_a_filter_are_flagged_and_empty_text_blames_filters() {
    let s = store(vec![
        unit("a.service", A::Active),
        UnitSnapshot {
            unit_type: UnitType::Socket,
            ..unit("db.socket", A::Failed)
        },
    ]);
    let mut p = page();
    let out = screen(&mut p, &s, 100, 24);
    assert!(out.contains("1 failed hidden by filter"), "{out}");
    assert!(out.contains("Unit") && out.contains("Restarts"), "{out}");
    press(&mut p, &s, KeyCode::Char('u'));
    // Socket filter shows it, so nothing is hidden.
    assert!(!screen(&mut p, &s, 100, 24).contains("hidden by filter"));
    press(&mut p, &s, KeyCode::Char('u'));
    assert!(screen(&mut p, &s, 100, 24).contains("No services match the filters"));
}
