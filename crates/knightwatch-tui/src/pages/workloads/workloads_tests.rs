#![allow(
    clippy::assert_is_empty,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui_image::picker::Picker;

use kw_types::docker::{ContainerHealth as H, ContainerStatus as S};

use super::*;
use crate::{
    actions::{Action, ContainerAction},
    app::App,
    data::Store,
    events::AppEvent,
    test_fixtures::{container, draw, info_all_off, info_all_on, key, store_with},
};

fn id(name: &str) -> String {
    container(name, S::Running, H::Healthy).id
}

fn store(list: Vec<ContainerSnapshot>) -> Store {
    let mut s = store_with(info_all_on());
    s.containers.set(list);
    s
}

fn one() -> Store {
    store(vec![container("web", S::Running, H::Healthy)])
}

fn ctx(s: &Store, can_act: bool) -> Ctx<'_> {
    Ctx { store: s, can_act }
}

fn press(p: &mut WorkloadsPage, s: &Store, code: KeyCode) -> Outcome {
    p.key(key(code), &ctx(s, true))
}

fn type_str(p: &mut WorkloadsPage, s: &Store, text: &str) {
    for c in text.chars() {
        press(p, s, KeyCode::Char(c));
    }
}

fn screen(p: &mut WorkloadsPage, s: &Store, w: u16, h: u16) -> String {
    let cx = ctx(s, true);
    draw(w, h, |f| p.render(f, f.area(), &cx))
}

fn click(p: &mut WorkloadsPage, s: &Store, column: u16, row: u16) -> Outcome {
    let mouse = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column,
        row,
        modifiers: KeyModifiers::NONE,
    };
    p.mouse(mouse, &ctx(s, true))
}

fn run_kind(outcome: &Outcome) -> Option<ContainerAction> {
    match outcome {
        Outcome::Run(Action::Container { kind, .. }) => Some(*kind),
        _ => None,
    }
}

fn confirm_kind(outcome: &Outcome) -> Option<(ContainerAction, String)> {
    match outcome {
        Outcome::Confirm {
            action: Action::Container { kind, id },
            ..
        } => Some((*kind, id.clone())),
        _ => None,
    }
}

fn keys(rows: &[TableRow]) -> Vec<&str> {
    rows.iter().map(|r| r.key.as_str()).collect()
}

#[test]
fn problems_sort_first_and_exited_is_not_a_problem() {
    let list = vec![
        container("web", S::Running, H::Healthy),
        container("old", S::Exited, H::None),
        container("sick", S::Running, H::Unhealthy),
        container("dead", S::Dead, H::None),
    ];
    let rows = containers::rows(&list, "", false);
    assert_eq!(
        keys(&rows),
        [id("sick"), id("dead"), id("web"), id("old")]
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
    );
    assert!(!rows.iter().find(|r| r.key == id("old")).unwrap().problem);
}

#[test]
fn highlight_follows_the_item_after_a_resort() {
    let mut s = store(vec![
        container("a", S::Running, H::Healthy),
        container("b", S::Running, H::Healthy),
    ]);
    let mut p = WorkloadsPage::default();
    press(&mut p, &s, KeyCode::Down);
    assert_eq!(p.containers.selected, Some(id("b")));
    s.containers.set(vec![
        container("a", S::Running, H::Healthy),
        container("b", S::Running, H::Unhealthy),
    ]);
    let rows = containers::rows(s.containers.value.as_ref().unwrap(), "", false);
    assert_eq!(p.containers.resolve(&rows), Some(0));
    let out = screen(&mut p, &s, 80, 20);
    let line = out.lines().find(|l| l.contains('▸')).unwrap();
    assert!(line.contains('b'), "{out}");
}

#[test]
fn left_right_switch_type_and_skip_disabled_types() {
    let mut info = info_all_on();
    info.systemd = false;
    let mut s = store_with(info);
    s.containers.set(vec![]);
    let mut p = WorkloadsPage::default();
    assert!(matches!(
        press(&mut p, &s, KeyCode::Right),
        Outcome::Handled
    ));
    assert_eq!(p.kind, Kind::Processes);
    assert!(matches!(
        press(&mut p, &s, KeyCode::Right),
        Outcome::Ignored
    ));
    assert!(matches!(press(&mut p, &s, KeyCode::Left), Outcome::Handled));
    assert_eq!(p.kind, Kind::Containers);
    assert!(matches!(press(&mut p, &s, KeyCode::Left), Outcome::Ignored));
    let out = screen(&mut p, &s, 80, 20);
    assert!(
        out.contains("[Containers]") && !out.contains("Services"),
        "{out}"
    );
}

#[test]
fn letters_in_the_list_do_nothing() {
    let s = one();
    let mut p = WorkloadsPage::default();
    for c in ['s', 'k', 'r', 'a', 'p', 'u'] {
        let out = press(&mut p, &s, KeyCode::Char(c));
        assert!(
            !matches!(out, Outcome::Run(_) | Outcome::Confirm { .. }),
            "{c}"
        );
    }
}

#[test]
fn enter_then_a_runs_start_without_confirm() {
    let s = one();
    let mut p = WorkloadsPage::default();
    press(&mut p, &s, KeyCode::Enter);
    let out = press(&mut p, &s, KeyCode::Char('a'));
    assert_eq!(run_kind(&out), Some(ContainerAction::Start));
}

#[test]
fn enter_then_s_asks_first() {
    let s = one();
    let mut p = WorkloadsPage::default();
    press(&mut p, &s, KeyCode::Enter);
    let out = press(&mut p, &s, KeyCode::Char('s'));
    assert_eq!(confirm_kind(&out), Some((ContainerAction::Stop, id("web"))));
    for (c, kind) in [
        ('k', ContainerAction::Kill),
        ('r', ContainerAction::Restart),
    ] {
        let out = press(&mut p, &s, KeyCode::Char(c));
        assert_eq!(confirm_kind(&out).map(|x| x.0), Some(kind));
    }
    for c in ['p', 'u'] {
        assert!(run_kind(&press(&mut p, &s, KeyCode::Char(c))).is_some());
    }
}

#[test]
fn arrows_and_enter_run_the_highlighted_action() {
    let s = one();
    let mut p = WorkloadsPage::default();
    press(&mut p, &s, KeyCode::Enter);
    // Nothing is picked yet: the first Down picks the first action.
    press(&mut p, &s, KeyCode::Down);
    assert_eq!(p.action, Some('s'));
    press(&mut p, &s, KeyCode::Down);
    let out = press(&mut p, &s, KeyCode::Enter);
    assert_eq!(confirm_kind(&out).map(|x| x.0), Some(ContainerAction::Kill));
    for _ in 0..10 {
        press(&mut p, &s, KeyCode::Down);
    }
    let out = press(&mut p, &s, KeyCode::Enter);
    assert_eq!(run_kind(&out), Some(ContainerAction::Unpause));
    for _ in 0..10 {
        press(&mut p, &s, KeyCode::Up);
    }
    let out = press(&mut p, &s, KeyCode::Enter);
    assert_eq!(confirm_kind(&out).map(|x| x.0), Some(ContainerAction::Stop));
}

#[test]
fn enter_pressed_twice_or_held_runs_nothing() {
    let s = one();
    let mut p = WorkloadsPage::default();
    for _ in 0..3 {
        let out = press(&mut p, &s, KeyCode::Enter);
        assert!(run_kind(&out).is_none() && confirm_kind(&out).is_none());
    }
    assert!(p.open.is_some());
    assert_eq!(p.action, None);
    assert!(p.hints(&ctx(&s, true)).contains(&Hint("↑↓", "pick action")));
}

#[test]
fn first_up_picks_the_last_action() {
    let s = one();
    let mut p = WorkloadsPage::default();
    press(&mut p, &s, KeyCode::Enter);
    press(&mut p, &s, KeyCode::Up);
    assert_eq!(p.action, Some('u'));
}

#[test]
fn esc_leaves_the_item_then_does_nothing() {
    let s = one();
    let mut p = WorkloadsPage::default();
    press(&mut p, &s, KeyCode::Enter);
    assert!(p.open.is_some());
    assert!(matches!(press(&mut p, &s, KeyCode::Esc), Outcome::Handled));
    assert!(p.open.is_none());
    assert!(matches!(press(&mut p, &s, KeyCode::Esc), Outcome::Ignored));
}

#[test]
fn not_signed_in_shows_notice_and_keys_do_nothing() {
    let s = one();
    let mut p = WorkloadsPage::default();
    let c = ctx(&s, false);
    p.key(key(KeyCode::Enter), &c);
    let out = draw(120, 24, |f| p.render(f, f.area(), &c));
    assert!(out.contains("Sign in to use actions (Ctrl+L)"), "{out}");
    assert!(!out.contains("Restart"), "{out}");
    for code in [KeyCode::Char('a'), KeyCode::Char('s')] {
        assert!(matches!(p.key(key(code), &c), Outcome::Ignored));
    }
    assert!(matches!(p.key(key(KeyCode::Enter), &c), Outcome::Handled));
}

#[test]
fn commands_not_allowed_hides_actions() {
    let mut info = info_all_on();
    info.allow_docker_commands = false;
    let mut s = store_with(info);
    s.containers
        .set(vec![container("web", S::Running, H::Healthy)]);
    let mut p = WorkloadsPage::default();
    press(&mut p, &s, KeyCode::Enter);
    let out = screen(&mut p, &s, 120, 24);
    assert!(out.contains("web:latest"), "{out}");
    assert!(
        !out.contains("Restart") && !out.contains("Sign in"),
        "{out}"
    );
    assert!(matches!(
        press(&mut p, &s, KeyCode::Char('a')),
        Outcome::Ignored
    ));
}

#[test]
fn item_gone_says_so_and_actions_turn_off() {
    let mut s = one();
    let mut p = WorkloadsPage::default();
    press(&mut p, &s, KeyCode::Enter);
    s.containers.set(vec![]);
    let out = screen(&mut p, &s, 120, 24);
    assert!(out.contains("gone"), "{out}");
    assert!(!out.contains("Restart"), "{out}");
    assert!(matches!(
        press(&mut p, &s, KeyCode::Char('a')),
        Outcome::Ignored
    ));
    assert!(matches!(press(&mut p, &s, KeyCode::Esc), Outcome::Handled));
}

#[test]
fn panel_at_100_columns_none_at_99() {
    let s = one();
    let mut p = WorkloadsPage::default();
    assert!(screen(&mut p, &s, 100, 24).contains("Enter to choose an action"));
    assert!(!screen(&mut p, &s, 99, 24).contains("Enter to choose an action"));
}

#[test]
fn enter_at_99_opens_full_screen_with_every_field() {
    let s = one();
    let mut p = WorkloadsPage::default();
    press(&mut p, &s, KeyCode::Enter);
    let out = screen(&mut p, &s, 99, 24);
    for field in ["web:latest", "healthy", "running", "256", "PIDs", "Restart"] {
        assert!(out.contains(field), "{field}\n{out}");
    }
    assert!(!out.contains("Containers"), "{out}");
}

#[test]
fn resize_keeps_the_item_open_across_100_columns() {
    let s = one();
    let mut p = WorkloadsPage::default();
    press(&mut p, &s, KeyCode::Enter);
    assert!(screen(&mut p, &s, 120, 24).contains("[Containers]"));
    assert!(p.open.is_some());
    assert!(screen(&mut p, &s, 80, 24).contains("web:latest"));
    assert!(p.open.is_some());
    assert!(screen(&mut p, &s, 120, 24).contains("[Containers]"));
    assert!(matches!(press(&mut p, &s, KeyCode::Esc), Outcome::Handled));
}

#[test]
fn slash_filters_and_typed_q_does_not_quit() {
    let mut app = App::new(info_all_on(), Picker::halfblocks());
    app.store
        .containers
        .set(vec![container("web", S::Running, H::Healthy)]);
    let send = |app: &mut App, code| {
        app.handle_app_event(AppEvent::Input(Event::Key(key(code))));
    };
    for c in ['3', '/', 'q', '3'] {
        send(&mut app, KeyCode::Char(c));
    }
    assert!(!app.should_quit);
    let out = draw(100, 24, |f| app.render(f));
    assert!(out.contains("No containers match \"q3\""), "{out}");
    send(&mut app, KeyCode::Esc);
    send(&mut app, KeyCode::Char('q'));
    assert!(app.should_quit);
}

#[test]
fn esc_clears_search_and_no_match_says_so() {
    let s = store(vec![
        container("web", S::Running, H::Healthy),
        container("db", S::Running, H::Healthy),
    ]);
    let mut p = WorkloadsPage::default();
    press(&mut p, &s, KeyCode::Char('/'));
    assert!(p.typing());
    type_str(&mut p, &s, "WEB");
    let out = screen(&mut p, &s, 80, 20);
    assert!(out.contains("web") && !out.contains(" db "), "{out}");
    press(&mut p, &s, KeyCode::Enter);
    assert!(!p.typing());
    assert!(screen(&mut p, &s, 80, 20).contains("/ WEB"));
    press(&mut p, &s, KeyCode::Esc);
    assert!(p.search.is_empty());
    assert!(screen(&mut p, &s, 80, 20).contains("db"));
    type_str(&mut p, &s, "/zzz");
    let out = screen(&mut p, &s, 80, 20);
    assert!(out.contains("No containers match \"zzz\""), "{out}");
    press(&mut p, &s, KeyCode::Esc);
    assert!(!p.typing() && p.search.is_empty());
}

#[test]
fn long_wide_and_control_char_names_do_not_panic() {
    let mut odd = vec![
        container(&"x".repeat(300), S::Running, H::Healthy),
        container("日本語のコンテナ名前", S::Running, H::Healthy),
        container(
            "line\nbreak\u{1b}[31m",
            S::Unknown("odd\nstate".into()),
            H::None,
        ),
    ];
    odd[0].image = "i".repeat(300);
    let s = store(odd);
    for (w, h) in [(80, 24), (120, 30), (50, 14)] {
        let mut p = WorkloadsPage::default();
        screen(&mut p, &s, w, h);
        press(&mut p, &s, KeyCode::Down);
        press(&mut p, &s, KeyCode::Enter);
        let out = screen(&mut p, &s, w, h);
        assert!(!out.contains('\u{1b}'), "{out}");
        press(&mut p, &s, KeyCode::PageDown);
        screen(&mut p, &s, w, h);
    }
}

#[test]
fn empty_failed_and_waiting_states_show_text() {
    let mut s = store_with(info_all_on());
    let mut p = WorkloadsPage::default();
    assert!(screen(&mut p, &s, 80, 20).contains("Waiting for data"));
    s.containers.fail("boom".to_string());
    let out = screen(&mut p, &s, 80, 20);
    assert!(
        out.contains("Update failed") && out.contains("boom"),
        "{out}"
    );
    s.containers.set(vec![]);
    assert!(screen(&mut p, &s, 80, 20).contains("No containers"));
}

#[test]
fn summary_shows_running_total_cpu_memory_unhealthy() {
    let list = vec![
        container("a", S::Running, H::Healthy),
        container("b", S::Exited, H::Unhealthy),
    ];
    let line: String = containers::summary(&list)
        .spans
        .iter()
        .map(|s| s.content.as_ref())
        .collect();
    assert!(line.contains("1/2 running"), "{line}");
    assert!(line.contains("cpu 7.0%"), "{line}");
    assert!(line.contains(&format!(
        "mem {}",
        kw_utils::format_bytes(512 * 1024 * 1024)
    )));
    assert!(line.contains("1 unhealthy"), "{line}");
}

#[test]
fn goto_container_selects_and_focuses_it() {
    let s = store(vec![
        container("sick", S::Running, H::Unhealthy),
        container("dead", S::Dead, H::None),
    ]);
    let mut p = WorkloadsPage {
        kind: Kind::Services,
        ..WorkloadsPage::default()
    };
    p.focus(&Target::Container(id("dead")));
    assert_eq!(p.kind, Kind::Containers);
    assert_eq!(p.open, Some(id("dead")));
    let out = screen(&mut p, &s, 120, 24);
    assert!(out.contains("Image    dead:latest"), "{out}");
    // Focused means its actions are ready, not the first row's.
    let out = press(&mut p, &s, KeyCode::Char('a'));
    assert!(
        matches!(out, Outcome::Run(Action::Container { id: i, kind: ContainerAction::Start }) if i == id("dead"))
    );
    // An item that is not in the list is gone, and no other row is touched.
    p.focus(&Target::Container("nope".into()));
    assert!(screen(&mut p, &s, 120, 24).contains("gone"));
    assert!(matches!(
        press(&mut p, &s, KeyCode::Char('a')),
        Outcome::Ignored
    ));
    p.focus(&Target::Container(id("dead")));
    p.focus(&Target::Service("a.service".into()));
    assert_eq!(p.kind, Kind::Services);
    p.focus(&Target::Process(7));
    assert_eq!(p.processes.selected.as_deref(), Some("7"));
}

#[test]
fn goto_from_overview_through_the_app() {
    let mut app = App::new(info_all_on(), Picker::halfblocks());
    app.authenticated = true;
    app.store.containers.set(vec![
        container("sick", S::Running, H::Unhealthy),
        container("dead", S::Dead, H::None),
    ]);
    for code in [KeyCode::Down, KeyCode::Enter] {
        app.handle_app_event(AppEvent::Input(Event::Key(key(code))));
    }
    assert_eq!(app.current, crate::pages::PageId::Workloads);
    let out = draw(80, 24, |f| app.render(f));
    assert!(out.contains("Image    dead:latest"), "{out}");
    let actions = app.handle_app_event(AppEvent::Input(Event::Key(key(KeyCode::Char('a')))));
    assert!(
        matches!(&actions[..], [Action::Container { id: i, kind: ContainerAction::Start }] if *i == id("dead")),
        "{actions:?}"
    );
}

#[test]
fn clicking_a_row_selects_it() {
    let s = store(vec![
        container("a", S::Running, H::Healthy),
        container("b", S::Running, H::Healthy),
    ]);
    let mut p = WorkloadsPage::default();
    screen(&mut p, &s, 120, 24);
    let (rect, _) = p.containers.hits[1].clone();
    assert!(matches!(
        click(&mut p, &s, rect.x + 2, rect.y),
        Outcome::Handled
    ));
    assert_eq!(p.containers.selected, Some(id("b")));
    assert!(matches!(click(&mut p, &s, 119, 23), Outcome::Ignored));
}

#[test]
fn clicking_an_action_runs_it_with_the_same_confirmation() {
    let s = one();
    let mut p = WorkloadsPage::default();
    screen(&mut p, &s, 120, 24);
    let stop = p.action_hits[0];
    let out = click(&mut p, &s, stop.x + 2, stop.y);
    assert_eq!(confirm_kind(&out), Some((ContainerAction::Stop, id("web"))));
    screen(&mut p, &s, 120, 24);
    let start = p.action_hits[3];
    let out = click(&mut p, &s, start.x + 2, start.y);
    assert_eq!(run_kind(&out), Some(ContainerAction::Start));
}

#[test]
fn wheel_moves_the_selection() {
    let s = store(vec![
        container("a", S::Running, H::Healthy),
        container("b", S::Running, H::Healthy),
    ]);
    let mut p = WorkloadsPage::default();
    let wheel = |kind| MouseEvent {
        kind,
        column: 0,
        row: 0,
        modifiers: KeyModifiers::NONE,
    };
    p.mouse(wheel(MouseEventKind::ScrollDown), &ctx(&s, true));
    assert_eq!(p.containers.selected, Some(id("b")));
    p.mouse(wheel(MouseEventKind::ScrollUp), &ctx(&s, true));
    assert_eq!(p.containers.selected, Some(id("a")));
}

#[test]
fn bottom_line_changes_between_list_and_item() {
    let s = one();
    let mut p = WorkloadsPage::default();
    let c = ctx(&s, true);
    assert!(p.hints(&c).contains(&Hint("Enter", "open")));
    press(&mut p, &s, KeyCode::Enter);
    let hints = p.hints(&c);
    assert!(hints.contains(&Hint("↑↓", "pick action")) && hints.contains(&Hint("Esc", "back")));
    assert!(!hints.contains(&Hint("Enter", "run")));
    press(&mut p, &s, KeyCode::Down);
    let hints = p.hints(&c);
    assert!(hints.contains(&Hint("Enter", "run")));
    assert!(!hints.contains(&Hint("Enter", "open")));
    press(&mut p, &s, KeyCode::Esc);
    press(&mut p, &s, KeyCode::Char('/'));
    assert!(p.hints(&c).contains(&Hint("Esc", "clear")));
}

#[test]
fn action_error_shows_in_the_panel() {
    let s = one();
    let mut p = WorkloadsPage::default();
    press(&mut p, &s, KeyCode::Enter);
    press(&mut p, &s, KeyCode::Char('a'));
    let err = Err(RequestError {
        message: "no such\ncontainer".to_string(),
        unauthorized: false,
    });
    p.note_result("start", &err);
    assert!(screen(&mut p, &s, 120, 24).contains("start failed: no such container"));
    press(&mut p, &s, KeyCode::Char('a'));
    p.note_result("start", &Ok(CommandOutcome::Ack));
    assert!(!screen(&mut p, &s, 120, 24).contains("start failed"));
}

#[test]
fn all_monitors_off_does_not_panic() {
    let s = store_with(info_all_off());
    let mut p = WorkloadsPage::default();
    screen(&mut p, &s, 80, 20);
    press(&mut p, &s, KeyCode::Enter);
}

fn err(message: &str) -> Result<CommandOutcome, RequestError> {
    Err(RequestError {
        message: message.to_string(),
        unauthorized: false,
    })
}

fn two() -> Store {
    store(vec![
        container("a", S::Running, H::Healthy),
        container("b", S::Running, H::Healthy),
    ])
}

fn b_unhealthy() -> Vec<ContainerSnapshot> {
    vec![
        container("a", S::Running, H::Healthy),
        container("b", S::Running, H::Unhealthy),
    ]
}

#[test]
fn highlight_stays_on_its_item_when_a_resort_comes_without_a_key() {
    let mut s = two();
    let mut p = WorkloadsPage::default();
    screen(&mut p, &s, 120, 24);
    s.containers.set(b_unhealthy());
    let out = screen(&mut p, &s, 120, 24);
    let line = out.lines().find(|l| l.contains('▸')).unwrap();
    assert!(line.contains("▸a"), "{out}");
    assert!(out.contains("a:latest"), "{out}");
}

#[test]
fn preview_click_after_a_resort_acts_on_the_item_shown() {
    let mut s = two();
    let mut p = WorkloadsPage::default();
    screen(&mut p, &s, 120, 24);
    let start = p.action_hits[3];
    s.containers.set(b_unhealthy());
    let out = click(&mut p, &s, start.x + 2, start.y);
    assert!(matches!(
        out,
        Outcome::Run(Action::Container { id: i, kind: ContainerAction::Start }) if i == id("a")
    ));
}

#[test]
fn opened_item_keeps_its_id_through_a_resort() {
    let mut s = two();
    let mut p = WorkloadsPage::default();
    screen(&mut p, &s, 80, 24);
    press(&mut p, &s, KeyCode::Down);
    press(&mut p, &s, KeyCode::Enter);
    s.containers.set(b_unhealthy());
    let out = press(&mut p, &s, KeyCode::Char('s'));
    assert_eq!(confirm_kind(&out), Some((ContainerAction::Stop, id("b"))));
}

#[test]
fn a_result_shows_only_on_the_item_it_was_for() {
    let s = two();
    let mut p = WorkloadsPage::default();
    press(&mut p, &s, KeyCode::Enter);
    press(&mut p, &s, KeyCode::Char('a'));
    press(&mut p, &s, KeyCode::Esc);
    press(&mut p, &s, KeyCode::Down);
    press(&mut p, &s, KeyCode::Enter);
    p.note_result("start", &err("late failure"));
    assert!(!screen(&mut p, &s, 120, 24).contains("late failure"));
    // A failure for the open item shows, and results from other pages change nothing.
    press(&mut p, &s, KeyCode::Char('a'));
    p.note_result("start", &err("really failed"));
    assert!(screen(&mut p, &s, 120, 24).contains("start failed: really failed"));
    p.note_result("pause", &Ok(CommandOutcome::Ack));
    p.note_result("interval", &err("other page"));
    let out = screen(&mut p, &s, 120, 24);
    assert!(
        out.contains("really failed") && !out.contains("other page"),
        "{out}"
    );
}

#[test]
fn full_screen_item_keeps_the_failure_notice() {
    let mut s = one();
    let mut p = WorkloadsPage::default();
    press(&mut p, &s, KeyCode::Enter);
    s.containers.fail("boom".to_string());
    let out = screen(&mut p, &s, 99, 24);
    assert!(
        out.contains("Update failed") && out.contains("web:latest"),
        "{out}"
    );
}

#[test]
fn type_tabs_can_be_clicked() {
    let s = store_with(info_all_on());
    let mut p = WorkloadsPage::default();
    screen(&mut p, &s, 80, 20);
    let (rect, kind) = p.tab_hits[1];
    assert_eq!(kind, Kind::Services);
    click(&mut p, &s, rect.x + 1, rect.y);
    assert_eq!(p.kind, Kind::Services);
}

#[test]
fn big_cpu_figures_keep_every_digit() {
    let mut c = container("busy", S::Running, H::Healthy);
    c.stats.as_mut().unwrap().cpu_percent = 1234.5;
    let s = store(vec![c]);
    let out = screen(&mut WorkloadsPage::default(), &s, 80, 20);
    assert!(out.contains("1234.5%"), "{out}");
}

#[test]
fn short_windows_can_reach_every_detail_and_see_the_chosen_action() {
    let s = one();
    let mut p = WorkloadsPage::default();
    press(&mut p, &s, KeyCode::Enter);
    let mut seen = String::new();
    for _ in 0..8 {
        seen += &screen(&mut p, &s, 99, 14);
        press(&mut p, &s, KeyCode::PageDown);
    }
    for field in ["Image", "Status", "Memory", "Network", "PIDs"] {
        assert!(seen.contains(field), "{field}\n{seen}");
    }
    let wheel = MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 5,
        row: 5,
        modifiers: KeyModifiers::NONE,
    };
    for _ in 0..50 {
        p.mouse(wheel, &ctx(&s, true));
    }
    assert!(p.scroll <= p.detail_lines.saturating_sub(p.detail_view));
    assert!(screen(&mut p, &s, 99, 14).contains("PIDs"));
    for _ in 0..6 {
        press(&mut p, &s, KeyCode::Down);
    }
    let out = screen(&mut p, &s, 100, 14);
    let line = out.lines().find(|l| l.contains("Unpause")).unwrap();
    assert!(line.contains('▸'), "{out}");
}

#[test]
fn searching_ends_when_an_action_is_clicked() {
    let s = one();
    let mut p = WorkloadsPage::default();
    screen(&mut p, &s, 120, 24);
    press(&mut p, &s, KeyCode::Char('/'));
    let start = p.action_hits[3];
    click(&mut p, &s, start.x + 2, start.y);
    assert!(!p.typing());
}

#[test]
fn search_takes_altgr_characters() {
    let s = one();
    let mut p = WorkloadsPage::default();
    press(&mut p, &s, KeyCode::Char('/'));
    let altgr = KeyEvent::new(
        KeyCode::Char('@'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    );
    p.key(altgr, &ctx(&s, true));
    let ctrl_only = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL);
    p.key(ctrl_only, &ctx(&s, true));
    assert_eq!(p.search, "@");
}

#[test]
fn empty_list_offers_no_move_or_open_hint() {
    let s = store(vec![]);
    let p = WorkloadsPage::default();
    let hints = p.hints(&ctx(&s, true));
    assert!(!hints.contains(&Hint("Enter", "open")), "{hints:?}");
}

#[test]
fn narrow_status_says_unhealthy() {
    let list = vec![container("sick", S::Running, H::Unhealthy)];
    let rows = containers::rows(&list, "", false);
    assert_eq!(rows[0].cells[1], "unhealthy");
}

#[test]
fn long_errors_wrap_and_the_panel_has_a_divider_not_a_box() {
    let s = one();
    let mut p = WorkloadsPage::default();
    press(&mut p, &s, KeyCode::Enter);
    press(&mut p, &s, KeyCode::Char('a'));
    p.note_result(
        "start",
        &err(&format!("{} the-very-end", "word ".repeat(18))),
    );
    let out = screen(&mut p, &s, 120, 30);
    assert!(out.contains("the-very-end"), "{out}");
    assert!(!out.contains('┐') && !out.contains('┌'), "{out}");
    assert!(out.contains('│'), "{out}");
}

#[test]
fn picked_action_returns_to_none_when_actions_go_away() {
    let s = one();
    let mut p = WorkloadsPage::default();
    press(&mut p, &s, KeyCode::Enter);
    for _ in 0..5 {
        press(&mut p, &s, KeyCode::Down);
    }
    assert_eq!(p.action, Some('p'));
    // Signed out: no actions, so the pick goes back to none on the next key.
    p.key(key(KeyCode::Down), &ctx(&s, false));
    assert_eq!(p.action, None);
}

#[test]
fn page_keys_move_the_list_by_a_screenful() {
    let list = (0..40)
        .map(|i| container(&format!("c{i:02}"), S::Running, H::Healthy))
        .collect();
    let s = store(list);
    let mut p = WorkloadsPage::default();
    screen(&mut p, &s, 80, 20);
    let step = p.containers.view;
    press(&mut p, &s, KeyCode::PageDown);
    assert_eq!(p.containers.selected, Some(id(&format!("c{step:02}"))));
    press(&mut p, &s, KeyCode::PageUp);
    assert_eq!(p.containers.selected, Some(id("c00")));
}

#[test]
fn container_selection_moves_to_the_highlighted_row_when_its_item_leaves() {
    let mut p = WorkloadsPage::default();
    let s = store(vec![
        container("a", S::Running, H::Healthy),
        container("b", S::Running, H::Healthy),
    ]);
    press(&mut p, &s, KeyCode::Down);
    assert_eq!(p.containers.selected, Some(id("b")));
    let s = store(vec![
        container("a", S::Running, H::Healthy),
        container("c", S::Running, H::Healthy),
    ]);
    press(&mut p, &s, KeyCode::Enter);
    assert_eq!(p.containers.selected, Some(id("a")));
    assert_eq!(p.open, Some(id("a")));
    assert!(!screen(&mut p, &s, 120, 24).contains("This item is gone"));
}

#[test]
fn empty_summary_prints_zero_cpu_not_negative_zero() {
    let line: String = containers::summary(&[])
        .spans
        .iter()
        .map(|s| s.content.as_ref())
        .collect();
    assert!(line.contains("cpu 0.0%"), "{line}");
}
