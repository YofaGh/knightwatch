#![allow(
    clippy::assert_is_empty,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use crossterm::event::{KeyModifiers, MouseEvent};
use std::{cell::RefCell, rc::Rc, sync::atomic::Ordering};

use kw_types::{
    Info,
    docker::{ContainerHealth, ContainerStatus},
};

use super::*;
use crate::{
    connect::{ConnectOutcome, ConnectState},
    data::FeedId,
    events::{CommandOutcome, RequestError},
    pages::Hint,
    test_fixtures::{
        alarms_clear, container, ctrl, draw, info_all_off, info_all_on, key, snapshot,
    },
};

fn app() -> App {
    App::new(info_all_on(), Picker::halfblocks())
}

fn app_with(info: Info) -> App {
    App::new(info, Picker::halfblocks())
}

fn auth_app() -> App {
    let mut info = info_all_on();
    info.auth_enabled = true;
    app_with(info)
}

fn press(app: &mut App, k: KeyEvent) -> Vec<Action> {
    app.handle_app_event(AppEvent::Input(Event::Key(k)))
}

fn press_char(app: &mut App, c: char) -> Vec<Action> {
    press(app, key(KeyCode::Char(c)))
}

fn screen(app: &mut App, w: u16, h: u16) -> String {
    draw(w, h, |f| app.render(f))
}

fn top_line(app: &mut App) -> String {
    screen(app, 80, 24).lines().next().unwrap().to_string()
}

fn page_line(app: &mut App, w: u16) -> String {
    screen(app, w, 24).lines().nth(1).unwrap().to_string()
}

fn fetch_failed(unauthorized: bool) -> AppEvent {
    AppEvent::FetchFailed {
        feed: FeedId::System,
        error: RequestError {
            message: "boom".to_string(),
            unauthorized,
        },
    }
}

fn pause(app: &App, monitor: Monitor) {
    app.store.controls.get(monitor).lock().unwrap().paused = true;
}

/// A page that records the keys it gets and answers with a set outcome.
#[derive(Default)]
struct Stub {
    typing: bool,
    outcome: Option<Outcome>,
    keys: Rc<RefCell<Vec<KeyCode>>>,
    mice: Rc<RefCell<usize>>,
}

impl Page for Stub {
    fn key(&mut self, key: KeyEvent, _: &Ctx) -> Outcome {
        self.keys.borrow_mut().push(key.code);
        self.outcome.take().unwrap_or(Outcome::Ignored)
    }
    fn mouse(&mut self, _: MouseEvent, _: &Ctx) -> Outcome {
        *self.mice.borrow_mut() += 1;
        Outcome::Ignored
    }
    fn render(&mut self, _: &mut Frame, _: Rect, _: &Ctx) {}
    fn hints(&self, _: &Ctx) -> Vec<Hint> {
        vec![Hint("x", "stub hint")]
    }
    fn help(&self) -> &'static [Hint] {
        &[Hint("x", "stub help")]
    }
    fn typing(&self) -> bool {
        self.typing
    }
}

/// A signed-in app whose sign-in happened `secs` seconds ago.
fn signed_in_ago(secs: u64) -> App {
    let mut a = auth_app();
    a.handle_app_event(AppEvent::LoginResult(Ok(())));
    a.last_login = Instant::now().checked_sub(Duration::from_secs(secs));
    a
}

fn click(column: u16, row: u16) -> AppEvent {
    AppEvent::Input(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }))
}

/// An app whose current page (Settings) answers the next key with `outcome`.
fn app_answering(outcome: Outcome) -> App {
    let mut app = app();
    app.current = PageId::Settings;
    app.pages.settings = Box::new(Stub {
        outcome: Some(outcome),
        ..Stub::default()
    });
    app
}

#[test]
fn esc_never_quits() {
    for page in PageId::ALL {
        let mut app = app();
        app.current = page;
        press(&mut app, key(KeyCode::Esc));
        assert!(!app.should_quit, "{page:?}");
        assert_eq!(app.current, page);
    }
}

#[test]
fn esc_is_passed_to_the_page() {
    let keys = Rc::new(RefCell::new(vec![]));
    let mut app = app();
    app.current = PageId::Settings;
    app.pages.settings = Box::new(Stub {
        keys: keys.clone(),
        ..Stub::default()
    });
    press(&mut app, key(KeyCode::Esc));
    assert_eq!(*keys.borrow(), vec![KeyCode::Esc]);
}

#[test]
fn q_and_ctrl_c_quit() {
    let mut a = app();
    press_char(&mut a, 'q');
    assert!(a.should_quit);

    let mut a = app();
    press(&mut a, ctrl('c'));
    assert!(a.should_quit);

    let mut a = app();
    press(&mut a, ctrl('q'));
    assert!(!a.should_quit);
}

#[test]
fn key_release_is_ignored() {
    let mut a = app();
    let mut release = key(KeyCode::Char('q'));
    release.kind = crossterm::event::KeyEventKind::Release;
    press(&mut a, release);
    assert!(!a.should_quit);
}

#[test]
fn digit_changes_page_and_hidden_page_is_ignored() {
    let mut a = app_with(info_all_off());
    press_char(&mut a, '2');
    assert_eq!(a.current, PageId::Overview);
    press_char(&mut a, '5');
    assert_eq!(a.current, PageId::Events);
    press_char(&mut a, '6');
    assert_eq!(a.current, PageId::Settings);

    let mut a = app();
    for page in PageId::ALL {
        press_char(&mut a, char::from(b'0' + page.number()));
        assert_eq!(a.current, page);
    }
}

#[test]
fn digits_outside_one_to_six_reach_the_page() {
    let keys = Rc::new(RefCell::new(vec![]));
    let mut a = app();
    a.current = PageId::Settings;
    a.pages.settings = Box::new(Stub {
        keys: keys.clone(),
        ..Stub::default()
    });
    press_char(&mut a, '0');
    press_char(&mut a, '7');
    assert_eq!(*keys.borrow(), vec![KeyCode::Char('0'), KeyCode::Char('7')]);
    assert_eq!(a.current, PageId::Settings);
}

#[test]
fn tab_and_backtab_wrap_and_skip_hidden_pages() {
    let mut a = app_with(info_all_off());
    press(&mut a, key(KeyCode::Tab));
    assert_eq!(a.current, PageId::Events);
    press(&mut a, key(KeyCode::Tab));
    assert_eq!(a.current, PageId::Settings);
    press(&mut a, key(KeyCode::Tab));
    assert_eq!(a.current, PageId::Overview);
    press(&mut a, key(KeyCode::BackTab));
    assert_eq!(a.current, PageId::Settings);
    press(&mut a, key(KeyCode::BackTab));
    assert_eq!(a.current, PageId::Events);
}

#[test]
fn page_numbers_stay_put_when_a_page_is_hidden() {
    let mut info = info_all_on();
    info.blind = true;
    let mut a = app_with(info);
    let line = page_line(&mut a, 80);
    assert!(line.contains("5 Events"), "{line}");
    assert!(line.contains("6 Settings"), "{line}");
    assert!(!line.contains("4 "), "{line}");
}

#[test]
fn pages_are_shown_as_the_server_info_says() {
    let on = info_all_on();
    assert!(PageId::ALL.into_iter().all(|p| p.visible(&on)));

    let off = info_all_off();
    let shown: Vec<_> = PageId::ALL
        .into_iter()
        .filter(|p| p.visible(&off))
        .collect();
    assert_eq!(
        shown,
        vec![PageId::Overview, PageId::Events, PageId::Settings]
    );

    let mut info = info_all_off();
    info.docker = true;
    assert!(PageId::Workloads.visible(&info));
    assert!(!PageId::Machine.visible(&info));
}

#[test]
fn arrow_keys_do_not_change_page() {
    let mut a = app();
    press_char(&mut a, '3');
    press(&mut a, key(KeyCode::Left));
    press(&mut a, key(KeyCode::Right));
    assert_eq!(a.current, PageId::Workloads);
}

#[test]
fn ctrl_x_does_nothing() {
    let mut a = app();
    let actions = press(&mut a, ctrl('x'));
    assert!(actions.is_empty());
    assert!(a.confirm.is_none());
    assert!(!a.should_quit);
}

#[test]
fn ctrl_and_alt_letters_never_reach_a_page() {
    let keys = Rc::new(RefCell::new(vec![]));
    let mut a = app();
    a.current = PageId::Settings;
    a.pages.settings = Box::new(Stub {
        keys: keys.clone(),
        ..Stub::default()
    });
    press(&mut a, ctrl('k'));
    press(&mut a, KeyEvent::new(KeyCode::Char('k'), KeyModifiers::ALT));
    assert!(keys.borrow().is_empty());

    // Non-character keys and plain or shifted letters still arrive.
    press(&mut a, KeyEvent::new(KeyCode::Up, KeyModifiers::CONTROL));
    press_char(&mut a, 'k');
    press(
        &mut a,
        KeyEvent::new(KeyCode::Char('K'), KeyModifiers::SHIFT),
    );
    assert_eq!(
        *keys.borrow(),
        vec![KeyCode::Up, KeyCode::Char('k'), KeyCode::Char('K')]
    );
}

#[test]
fn shifted_question_mark_opens_help() {
    let mut a = app();
    press(
        &mut a,
        KeyEvent::new(KeyCode::Char('?'), KeyModifiers::SHIFT),
    );
    assert!(a.help_open);
}

#[test]
fn altgr_characters_reach_the_page() {
    let keys = Rc::new(RefCell::new(vec![]));
    let mut a = app();
    a.current = PageId::Settings;
    a.pages.settings = Box::new(Stub {
        keys: keys.clone(),
        ..Stub::default()
    });
    // How crossterm reports AltGr+8 on a German layout on Windows.
    let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
    press(&mut a, KeyEvent::new(KeyCode::Char('['), altgr));
    assert_eq!(*keys.borrow(), vec![KeyCode::Char('[')]);
}

#[test]
fn question_mark_opens_help_and_esc_closes_it() {
    let mut a = app();
    press_char(&mut a, '?');
    assert!(a.help_open);
    let s = screen(&mut a, 80, 24);
    assert!(s.contains("Ctrl+L"), "{s}");
    press(&mut a, key(KeyCode::Esc));
    assert!(!a.help_open);
    press_char(&mut a, '?');
    press_char(&mut a, '?');
    assert!(!a.help_open);
}

#[test]
fn help_lists_the_current_pages_keys() {
    let mut a = app_answering(Outcome::Ignored);
    press_char(&mut a, '?');
    let s = screen(&mut a, 80, 24);
    assert!(s.contains("stub help"), "{s}");
}

#[test]
fn help_swallows_keys_but_ctrl_c_quits() {
    let mut a = app();
    press_char(&mut a, '?');
    press_char(&mut a, 'q');
    press_char(&mut a, '5');
    press(&mut a, key(KeyCode::Tab));
    assert!(!a.should_quit);
    assert_eq!(a.current, PageId::Overview);
    assert!(a.help_open);
    press(&mut a, ctrl('c'));
    assert!(a.should_quit);
}

#[test]
fn typing_page_gets_every_key_except_ctrl_c() {
    let keys = Rc::new(RefCell::new(vec![]));
    let mut a = app();
    a.current = PageId::Settings;
    a.pages.settings = Box::new(Stub {
        typing: true,
        keys: keys.clone(),
        ..Stub::default()
    });
    for c in ['q', '1', '?'] {
        press_char(&mut a, c);
    }
    press(&mut a, key(KeyCode::Tab));
    assert!(!a.should_quit);
    assert!(!a.help_open);
    assert_eq!(a.current, PageId::Settings);
    assert_eq!(keys.borrow().len(), 4);

    let s = screen(&mut a, 80, 24);
    assert!(s.contains("stub hint"), "{s}");
    assert!(!s.contains("q quit"), "{s}");

    press(&mut a, ctrl('c'));
    assert!(a.should_quit);
    assert_eq!(keys.borrow().len(), 4);
}

#[test]
fn can_act_needs_a_sign_in_on_every_server() {
    // The server wants a token on every command route, whatever `--enable-auth` says.
    let mut a = app();
    assert!(!a.can_act());
    assert!(a.login.is_none());
    a.login = Some(LoginState::new(true));
    a.handle_app_event(AppEvent::LoginResult(Ok(())));
    assert!(a.can_act());

    let mut a = auth_app();
    assert!(!a.can_act());
    assert!(a.login.is_some());
    a.handle_app_event(AppEvent::LoginResult(Ok(())));
    assert!(a.can_act());
    assert!(a.login.is_none());
}

#[test]
fn opens_on_overview() {
    let a = app();
    assert_eq!(a.current, PageId::Overview);
    assert!(a.wanted.latest_events.load(Ordering::Relaxed));
}

#[test]
fn wanted_flags_follow_the_page() {
    let mut a = app();
    press_char(&mut a, '4');
    assert!(a.wanted.screens.load(Ordering::Relaxed));
    assert!(!a.wanted.latest_events.load(Ordering::Relaxed));
    press_char(&mut a, '5');
    assert!(a.wanted.events.load(Ordering::Relaxed));
    assert!(!a.wanted.screens.load(Ordering::Relaxed));
}

#[test]
fn status_shows_live_paused_offline_and_alarm_marker() {
    let mut a = app();
    assert!(top_line(&mut a).contains("Live"));

    pause(&a, Monitor::Docker);
    pause(&a, Monitor::Systemd);
    assert!(top_line(&mut a).contains("2 paused"));

    let mut a = app();
    a.handle_app_event(fetch_failed(false));
    assert!(top_line(&mut a).contains("Offline"));

    let mut a = app();
    let mut alarms = alarms_clear();
    alarms.cpu.active = true;
    a.handle_app_event(AppEvent::AlarmSnapshot(alarms));
    assert!(top_line(&mut a).contains("Live · 1 alarm"));
}

#[test]
fn hostname_left_out_without_snapshot() {
    let mut a = app();
    assert!(top_line(&mut a).contains("Knightwatch · Live"));
    a.handle_app_event(AppEvent::SystemSnapshot(Box::new(snapshot())));
    assert!(top_line(&mut a).contains("Knightwatch · atlas-01 · Live"));
}

#[test]
fn long_hostname_cannot_push_the_status_off_the_line() {
    let mut a = app();
    let mut snap = snapshot();
    snap.host.hostname = Some("h".repeat(200));
    a.handle_app_event(AppEvent::SystemSnapshot(Box::new(snap)));
    let mut alarms = alarms_clear();
    alarms.cpu.active = true;
    a.handle_app_event(AppEvent::AlarmSnapshot(alarms));
    let top = screen(&mut a, 50, 14).lines().next().unwrap().to_string();
    assert!(top.contains("Live · 1 alarm"), "{top}");
}

#[test]
fn workloads_count_shown_only_when_nonzero_and_excludes_alarms() {
    let mut a = app();
    let mut alarms = alarms_clear();
    alarms.cpu.active = true;
    a.handle_app_event(AppEvent::AlarmSnapshot(alarms));
    let line = page_line(&mut a, 80);
    assert!(
        line.contains("3 Workloads") && !line.contains('('),
        "{line}"
    );

    a.handle_app_event(AppEvent::DockerContainers(vec![
        container("a", ContainerStatus::Running, ContainerHealth::Unhealthy),
        container("b", ContainerStatus::Running, ContainerHealth::Healthy),
    ]));
    assert!(page_line(&mut a, 80).contains("3 Workloads (1)"));
}

#[test]
fn short_names_below_72_columns() {
    let mut a = app();
    a.handle_app_event(AppEvent::DockerContainers(vec![container(
        "a",
        ContainerStatus::Dead,
        ContainerHealth::Healthy,
    )]));

    let line = page_line(&mut a, 72);
    assert!(line.contains("2 Machine"), "{line}");
    assert!(line.contains("6 Settings"), "{line}");

    let line = page_line(&mut a, 71);
    assert!(line.contains("2 Mach"), "{line}");
    assert!(!line.contains("2 Machine"), "{line}");

    let line = page_line(&mut a, 50);
    assert!(line.contains("3 Work (1)"), "{line}");
    assert!(line.contains('6'), "{line}");
}

#[test]
fn too_small_message_below_50_by_14() {
    let mut a = app();
    assert!(screen(&mut a, 49, 14).contains("too small"));
    assert!(screen(&mut a, 50, 13).contains("too small"));
    assert!(!screen(&mut a, 50, 14).contains("too small"));

    let mut a = auth_app();
    assert!(screen(&mut a, 49, 14).contains("too small"));
}

#[test]
fn every_page_draws_at_80x24_and_120x40_with_empty_data_and_failed_monitors() {
    for (w, h) in [(80, 24), (120, 40)] {
        for failed in [false, true] {
            for info in [info_all_on, info_all_off] {
                for page in PageId::ALL {
                    let mut a = app_with(info());
                    if failed {
                        let s = &mut a.store;
                        s.system.fail("down".into());
                        s.alarms.fail("down".into());
                        s.thresholds.fail("down".into());
                        s.refresh_mask.fail("down".into());
                        s.systemd.fail("down".into());
                        s.containers.fail("down".into());
                        s.trees.fail("down".into());
                        s.top.fail("down".into());
                        s.latest_events.fail("down".into());
                    }
                    a.current = page;
                    let out = screen(&mut a, w, h);
                    assert!(out.contains("Knightwatch"), "{page:?} {w}x{h}\n{out}");
                }
            }
        }
    }
}

#[test]
fn no_panic_at_any_small_size_on_any_page() {
    let connect = ConnectState::new("http://localhost:8083".to_string());
    for w in (0..=60).step_by(3) {
        for h in 0..=20 {
            for page in PageId::ALL {
                let mut a = app();
                a.current = page;
                screen(&mut a, w, h);
                a.help_open = true;
                screen(&mut a, w, h);
            }
            let mut a = auth_app();
            screen(&mut a, w, h);
            let mut a = app_answering(Outcome::Confirm {
                title: "Stop",
                message: "Stop it?".to_string(),
                action: Action::Shutdown,
            });
            press_char(&mut a, 'x');
            screen(&mut a, w, h);
            draw(w, h, |f| {
                let area = f.area();
                connect.render(f, area);
            });
        }
    }
}

#[test]
fn unauthorized_failure_reopens_uncancellable_login_when_auth_on() {
    let mut a = signed_in_ago(6);
    a.handle_app_event(fetch_failed(true));
    assert!(a.login.is_some());
    assert!(!a.can_act());
    press(&mut a, key(KeyCode::Esc));
    assert!(a.login.is_some());
}

#[test]
fn unauthorized_command_result_also_reopens_login() {
    let mut a = signed_in_ago(6);
    a.handle_app_event(AppEvent::CommandResult {
        label: "stop",
        result: Err(RequestError {
            message: "401".to_string(),
            unauthorized: true,
        }),
    });
    assert!(a.login.is_some());
}

#[test]
fn unauthorized_failure_is_ignored_only_inside_the_five_second_window() {
    let mut a = signed_in_ago(4);
    a.handle_app_event(fetch_failed(true));
    assert!(a.login.is_none());
    assert!(a.can_act());

    let mut a = signed_in_ago(6);
    a.handle_app_event(fetch_failed(true));
    assert!(a.login.is_some());
    assert!(!a.can_act());
}

#[test]
fn unauthorized_failure_keeps_what_was_typed_in_an_open_login() {
    let mut a = auth_app();
    press_char(&mut a, 'x');
    a.handle_app_event(fetch_failed(true));
    let s = screen(&mut a, 80, 24);
    assert!(s.contains("  x"), "{s}");
}

#[test]
fn unauthorized_failure_when_auth_off_opens_a_login_that_can_be_closed() {
    let mut a = app();
    a.authenticated = true;
    a.handle_app_event(fetch_failed(true));
    assert!(a.login.is_some());
    assert!(!a.can_act());
    press(&mut a, key(KeyCode::Esc));
    assert!(a.login.is_none());
}

#[test]
fn unauthorized_failure_just_after_login_is_ignored() {
    let mut a = auth_app();
    a.handle_app_event(AppEvent::LoginResult(Ok(())));
    a.handle_app_event(fetch_failed(true));
    assert!(a.login.is_none());
    assert!(a.can_act());
}

#[test]
fn command_result_sets_toast_and_returns_expire_action() {
    let mut a = app();
    let actions = a.handle_app_event(AppEvent::CommandResult {
        label: "restart",
        result: Ok(CommandOutcome::Ack),
    });
    let toast = a.toast.as_ref().unwrap();
    assert_eq!(toast.text, "restart: ok");
    assert_eq!(actions, vec![Action::ExpireToast(toast.seq)]);
    let bottom = screen(&mut a, 80, 24).lines().last().unwrap().to_string();
    assert!(bottom.contains("restart: ok"), "{bottom}");
    assert!(!bottom.contains("quit"), "{bottom}");
}

#[test]
fn kill_tree_toast_counts_processes() {
    let mut a = app();
    a.handle_app_event(AppEvent::CommandResult {
        label: "kill-tree",
        result: Ok(CommandOutcome::KillTree(vec![1, 2])),
    });
    assert_eq!(
        a.toast.as_ref().unwrap().text,
        "kill-tree: 2 process(es) killed"
    );
}

#[test]
fn expire_with_old_seq_keeps_newer_toast() {
    let mut a = app();
    let result = || AppEvent::CommandResult {
        label: "stop",
        result: Ok(CommandOutcome::Ack),
    };
    a.handle_app_event(result());
    let first = a.toast.as_ref().unwrap().seq;
    a.handle_app_event(result());
    let second = a.toast.as_ref().unwrap().seq;
    assert_ne!(first, second);

    a.handle_app_event(AppEvent::ToastExpired(first));
    assert!(a.toast.is_some());
    a.handle_app_event(AppEvent::ToastExpired(second));
    assert!(a.toast.is_none());
    let bottom = screen(&mut a, 80, 24).lines().last().unwrap().to_string();
    assert!(bottom.contains("? help"), "{bottom}");
    assert!(bottom.contains("q quit"), "{bottom}");
}

#[test]
fn multiline_html_error_toast_stays_on_one_line() {
    let mut a = app();
    a.handle_app_event(AppEvent::CommandResult {
        label: "stop",
        result: Err(RequestError {
            message: format!("<html>\n<body>{}\n</body>", "x".repeat(500)),
            unauthorized: false,
        }),
    });
    let s = screen(&mut a, 80, 24);
    let lines: Vec<_> = s.lines().collect();
    assert_eq!(lines.len(), 24);
    assert!(lines[23].contains("stop failed: <html> <body>"), "{s}");
    assert_eq!(s.matches("<body>").count(), 1, "{s}");
}

#[test]
fn confirm_runs_the_action_captured_when_asked() {
    let mut a = app_answering(Outcome::Confirm {
        title: "Kill",
        message: "Kill it?".to_string(),
        action: Action::Signal {
            pid: 7,
            signal: kw_types::process::ProcessSignal::Kill,
        },
    });
    assert!(press_char(&mut a, 'k').is_empty());
    assert!(a.confirm.is_some());
    assert!(screen(&mut a, 80, 24).contains("Kill it?"));

    // A key while the prompt is open can't reach the page or quit.
    assert!(press_char(&mut a, 'q').is_empty());
    assert!(!a.should_quit);

    let actions = press(&mut a, key(KeyCode::Char('y')));
    assert_eq!(
        actions,
        vec![Action::Signal {
            pid: 7,
            signal: kw_types::process::ProcessSignal::Kill
        }]
    );
    assert!(a.confirm.is_none());
}

#[test]
fn confirm_cancel_runs_nothing() {
    let mut a = app_answering(Outcome::Confirm {
        title: "Kill",
        message: "Kill it?".to_string(),
        action: Action::KillTree { pid: 7 },
    });
    press_char(&mut a, 'k');
    assert!(press(&mut a, key(KeyCode::Esc)).is_empty());
    assert!(a.confirm.is_none());
    assert!(!a.should_quit);
}

#[test]
fn shutdown_success_quits_and_failure_stays_in_the_prompt() {
    let mut a = app_answering(Outcome::Confirm {
        title: "Shutdown",
        message: "Stop the server?".to_string(),
        action: Action::Shutdown,
    });
    press_char(&mut a, 's');
    assert_eq!(
        press(&mut a, key(KeyCode::Char('y'))),
        vec![Action::Shutdown]
    );
    assert!(a.confirm.is_some());

    a.handle_app_event(AppEvent::ShutdownResult(Err("nope".to_string())));
    assert!(a.confirm.is_some());
    assert!(!a.should_quit);
    assert!(screen(&mut a, 80, 24).contains("nope"));

    assert_eq!(
        press(&mut a, key(KeyCode::Char('y'))),
        vec![Action::Shutdown]
    );
    a.handle_app_event(AppEvent::ShutdownResult(Ok(())));
    assert!(a.should_quit);
}

#[test]
fn ctrl_c_quits_from_an_idle_mandatory_login() {
    let mut a = auth_app();
    press(&mut a, ctrl('c'));
    assert!(a.should_quit);
}

#[test]
fn ctrl_c_quits_from_a_submitting_login() {
    let mut a = auth_app();
    press_char(&mut a, 'u');
    assert_eq!(press(&mut a, key(KeyCode::Enter)).len(), 1);
    press(&mut a, ctrl('c'));
    assert!(a.should_quit);
}

#[test]
fn q_stays_typable_on_sign_in() {
    let mut a = auth_app();
    press_char(&mut a, 'q');
    assert!(!a.should_quit);
    let s = screen(&mut a, 80, 24);
    assert!(s.contains("  q"), "{s}");
}

#[test]
fn ctrl_c_quits_from_a_confirm_prompt() {
    let mut a = app_answering(Outcome::Confirm {
        title: "Kill",
        message: "Kill it?".to_string(),
        action: Action::KillTree { pid: 7 },
    });
    press_char(&mut a, 'k');
    assert!(press(&mut a, ctrl('c')).is_empty());
    assert!(a.should_quit);
}

#[test]
fn ctrl_c_quits_from_a_submitting_shutdown_prompt() {
    let mut a = app_answering(Outcome::Confirm {
        title: "Shutdown",
        message: "Stop the server?".to_string(),
        action: Action::Shutdown,
    });
    press_char(&mut a, 's');
    assert_eq!(
        press(&mut a, key(KeyCode::Char('y'))),
        vec![Action::Shutdown]
    );
    // Esc can't leave while the request is in flight.
    press(&mut a, key(KeyCode::Esc));
    assert!(a.confirm.is_some());
    press(&mut a, ctrl('c'));
    assert!(a.should_quit);
}

#[test]
fn too_small_window_ignores_y_on_a_hidden_confirm() {
    let mut a = app_answering(Outcome::Confirm {
        title: "Kill",
        message: "Kill it?".to_string(),
        action: Action::KillTree { pid: 7 },
    });
    press_char(&mut a, 'k');
    screen(&mut a, 40, 10);
    assert!(press(&mut a, key(KeyCode::Char('y'))).is_empty());
    assert!(press(&mut a, key(KeyCode::Esc)).is_empty());
    assert!(a.confirm.is_some());

    screen(&mut a, 80, 24);
    assert_eq!(
        press(&mut a, key(KeyCode::Char('y'))),
        vec![Action::KillTree { pid: 7 }]
    );
}

#[test]
fn too_small_window_ignores_keys_on_sign_in_help_and_pages() {
    let mut a = auth_app();
    screen(&mut a, 40, 10);
    press_char(&mut a, 'u');
    assert!(press(&mut a, key(KeyCode::Enter)).is_empty());
    screen(&mut a, 80, 24);
    // The `u` never landed, so sign-in still asks for a username.
    assert!(press(&mut a, key(KeyCode::Enter)).is_empty());
    let s = screen(&mut a, 80, 24);
    assert!(s.contains("Username is required"), "{s}");

    let mut a = app();
    a.help_open = true;
    screen(&mut a, 40, 10);
    press(&mut a, key(KeyCode::Esc));
    assert!(a.help_open);

    let keys = Rc::new(RefCell::new(vec![]));
    let mut a = app();
    a.current = PageId::Settings;
    a.pages.settings = Box::new(Stub {
        keys: keys.clone(),
        ..Stub::default()
    });
    screen(&mut a, 40, 10);
    press_char(&mut a, 'x');
    press_char(&mut a, 'q');
    press_char(&mut a, '5');
    press(&mut a, key(KeyCode::Tab));
    assert!(keys.borrow().is_empty());
    assert!(!a.should_quit);
    assert_eq!(a.current, PageId::Settings);

    press(&mut a, ctrl('c'));
    assert!(a.should_quit);
}

#[test]
fn mouse_is_ignored_while_help_is_open_or_the_window_is_too_small() {
    let mice = Rc::new(RefCell::new(0));
    let mut a = app();
    a.current = PageId::Settings;
    a.pages.settings = Box::new(Stub {
        mice: mice.clone(),
        ..Stub::default()
    });
    let line = page_line(&mut a, 80);
    let events = u16::try_from(line.find("5 Events").unwrap()).unwrap();

    a.help_open = true;
    a.handle_app_event(click(events, 1));
    a.handle_app_event(click(1, 10));
    assert_eq!(a.current, PageId::Settings);
    assert_eq!(*mice.borrow(), 0);
    a.help_open = false;

    screen(&mut a, 40, 10);
    a.handle_app_event(click(events, 1));
    a.handle_app_event(click(1, 5));
    assert_eq!(a.current, PageId::Settings);
    assert_eq!(*mice.borrow(), 0);

    screen(&mut a, 80, 24);
    a.handle_app_event(click(1, 10));
    assert_eq!(*mice.borrow(), 1);
    a.handle_app_event(click(events, 1));
    assert_eq!(a.current, PageId::Events);
}

#[test]
fn ctrl_l_opens_login_and_ctrl_o_signs_out() {
    let mut a = app();
    press(&mut a, ctrl('l'));
    assert!(a.login.is_some());
    press(&mut a, key(KeyCode::Esc));
    assert!(a.login.is_none());

    let mut a = auth_app();
    a.handle_app_event(AppEvent::LoginResult(Ok(())));
    assert_eq!(press(&mut a, ctrl('o')), vec![Action::Logout]);
    assert!(a.login.is_some());
    assert!(!a.authenticated);
    // Mandatory on a server that requires sign-in.
    press(&mut a, key(KeyCode::Esc));
    assert!(a.login.is_some());
}

#[test]
fn logout_from_a_page_does_the_same_as_ctrl_o() {
    let mut a = app_answering(Outcome::Run(Action::Logout));
    a.authenticated = true;
    assert_eq!(press_char(&mut a, 'x'), vec![Action::Logout]);
    assert!(!a.authenticated);
    // Sign-in isn't required on this server, so nothing asks again.
    assert!(a.login.is_none());
}

#[test]
fn open_login_outcome_opens_login() {
    let mut a = app_answering(Outcome::OpenLogin);
    press_char(&mut a, 'x');
    assert!(a.login.is_some());
}

#[test]
fn login_submit_returns_the_login_action() {
    let mut a = auth_app();
    press_char(&mut a, 'u');
    press(&mut a, key(KeyCode::Tab));
    press_char(&mut a, 'p');
    assert_eq!(
        press(&mut a, key(KeyCode::Enter)),
        vec![Action::Login {
            username: "u".to_string(),
            password: "p".to_string()
        }]
    );
}

#[test]
fn goto_outcome_changes_page() {
    let mut a = app_answering(Outcome::Goto(Target::Machine));
    press_char(&mut a, 'x');
    assert_eq!(a.current, PageId::Machine);

    let mut a = app_answering(Outcome::Goto(Target::Process(1)));
    press_char(&mut a, 'x');
    assert_eq!(a.current, PageId::Workloads);
}

#[test]
fn pause_resume_and_interval_update_the_control_at_once() {
    let control = |a: &App| *a.store.controls.get(Monitor::Docker).lock().unwrap();

    let mut a = app_answering(Outcome::Run(Action::Pause(Monitor::Docker)));
    assert_eq!(
        press_char(&mut a, 'x'),
        vec![Action::Pause(Monitor::Docker)]
    );
    assert!(control(&a).paused);

    a.pages.settings = Box::new(Stub {
        outcome: Some(Outcome::Run(Action::Resume(Monitor::Docker))),
        ..Stub::default()
    });
    press_char(&mut a, 'x');
    assert!(!control(&a).paused);

    a.pages.settings = Box::new(Stub {
        outcome: Some(Outcome::Run(Action::SetInterval(Monitor::Docker, 750))),
        ..Stub::default()
    });
    press_char(&mut a, 'x');
    assert_eq!(control(&a).interval_ms, 750);
}

#[test]
fn page_line_clicks_change_page_and_other_mouse_events_reach_the_page() {
    let mice = Rc::new(RefCell::new(0));
    let mut a = app();
    a.current = PageId::Settings;
    a.pages.settings = Box::new(Stub {
        mice: mice.clone(),
        ..Stub::default()
    });
    let line = page_line(&mut a, 80);

    a.handle_app_event(click(1, 10));
    assert_eq!(*mice.borrow(), 1);
    assert_eq!(a.current, PageId::Settings);

    let column = u16::try_from(line.find("5 Events").unwrap()).unwrap();
    a.handle_app_event(click(column + 1, 1));
    assert_eq!(a.current, PageId::Events);
    assert_eq!(*mice.borrow(), 1);
}

#[test]
fn connect_screen_esc_still_quits() {
    let mut connect = ConnectState::new("http://localhost:8083".to_string());
    let outcome = connect.handle_event(&Event::Key(key(KeyCode::Esc)));
    assert!(matches!(outcome, ConnectOutcome::Quit));
}

#[test]
fn login_screen_has_no_emoji() {
    let render = |login: &LoginState| {
        draw(80, 24, |f| {
            let area = f.area();
            login.render(f, area);
        })
    };
    let mut login = LoginState::new(false);
    let idle = render(&login);
    login.handle_event(&Event::Key(key(KeyCode::Char('a'))));
    login.handle_event(&Event::Key(key(KeyCode::Enter)));
    let submitting = render(&login);
    assert!(submitting.contains("Signing in"), "{submitting}");
    for s in [idle, submitting] {
        for glyph in ['⏳', '🔒', '🤖', '◈'] {
            assert!(!s.contains(glyph), "{s}");
        }
    }
}

#[test]
fn going_to_machine_from_an_alarm_shows_active_alarms() {
    let mut a = app();
    a.handle_app_event(AppEvent::SystemSnapshot(Box::new(snapshot())));
    let mut alarms = alarms_clear();
    alarms.cpu.active = true;
    a.handle_app_event(AppEvent::AlarmSnapshot(alarms));
    press_char(&mut a, '2');
    screen(&mut a, 80, 14);
    press(&mut a, key(KeyCode::End));
    assert!(!screen(&mut a, 80, 14).contains("Active alarms"));
    press_char(&mut a, '1');
    press(&mut a, key(KeyCode::Enter));
    assert_eq!(a.current, PageId::Machine);
    assert!(screen(&mut a, 80, 14).contains("Active alarms"));
}

#[test]
fn signing_in_clears_failures_and_a_late_401_does_not_bring_them_back() {
    let mut a = auth_app();
    a.handle_app_event(fetch_failed(true));
    assert!(a.store.system.error.is_some());
    assert!(a.login.is_some());
    a.handle_app_event(AppEvent::LoginResult(Ok(())));
    assert!(a.store.system.error.is_none());
    assert!(a.store.system.value.is_none() && a.store.system.last_ok.is_none());
    // A poll that left before sign-in answers 401 after it.
    a.handle_app_event(fetch_failed(true));
    assert!(a.store.system.error.is_none());
    assert!(a.login.is_none());
    // Other failures still count.
    a.handle_app_event(fetch_failed(false));
    assert!(a.store.system.error.is_some());
}

#[test]
fn bottom_line_keeps_whole_hints_and_q_quit_when_they_overflow() {
    let mut a = app();
    for c in ['5', '/', 'a'] {
        press_char(&mut a, c);
    }
    press(&mut a, key(KeyCode::Enter));
    for w in [80, 60, 50] {
        let out = screen(&mut a, w, 24);
        let last = out.lines().last().unwrap().trim_end();
        assert!(last.ends_with("q quit"), "{w}: {last:?}");
        assert!(last.chars().count() <= usize::from(w), "{w}: {last:?}");
        // Cut hints leave no half word behind: the last page hint is whole.
        assert!(
            !last.contains("sear ") && !last.ends_with("? help   q"),
            "{w}: {last:?}"
        );
    }
    assert!(screen(&mut a, 120, 24).contains("/ search"));
}

/// Auth off on the server, every command allowed, one container, Workloads open.
fn commands_app() -> App {
    let mut a = app();
    a.store.containers.set(vec![container(
        "web",
        ContainerStatus::Running,
        ContainerHealth::Healthy,
    )]);
    a.current = PageId::Workloads;
    a
}

/// Opens the Sign in row of Settings and presses Enter, as a person would.
fn open_sign_in_from_settings(a: &mut App) {
    a.current = PageId::Settings;
    // Five monitors, four thresholds, six refresh items, Telegram and Slack come first.
    for _ in 0..17 {
        press(a, key(KeyCode::Down));
    }
    press(a, key(KeyCode::Enter));
}

#[test]
fn auth_off_signed_out_kill_shows_the_notice_and_sends_nothing() {
    let mut a = commands_app();
    press(&mut a, key(KeyCode::Enter));
    let sent = press_char(&mut a, 'k');
    assert!(sent.is_empty());
    assert!(a.confirm.is_none());
    let s = screen(&mut a, 80, 24);
    assert!(s.contains("Sign in to use actions (Ctrl+L)"), "{s}");
    // Neither the hints nor the item offer actions that aren't there.
    let bottom = s.lines().last().unwrap();
    assert!(!bottom.contains("pick action"), "{s}");
}

#[test]
fn auth_off_settings_offers_sign_in_and_enter_opens_it() {
    let mut a = commands_app();
    open_sign_in_from_settings(&mut a);
    assert!(a.login.is_some());
    // It can be dismissed: the server is usable signed out.
    press(&mut a, key(KeyCode::Esc));
    assert!(a.login.is_none());
    let s = screen(&mut a, 80, 24);
    assert!(s.contains("Sign in to change settings"), "{s}");
    assert!(s.contains("signed out"), "{s}");
}

#[test]
fn auth_off_after_sign_in_kill_then_y_sends_it() {
    let mut a = commands_app();
    open_sign_in_from_settings(&mut a);
    a.handle_app_event(AppEvent::LoginResult(Ok(())));
    a.current = PageId::Workloads;
    press(&mut a, key(KeyCode::Enter));
    assert!(press_char(&mut a, 'k').is_empty());
    assert!(a.confirm.is_some());
    let sent = press_char(&mut a, 'y');
    let id = container("web", ContainerStatus::Running, ContainerHealth::Healthy).id;
    assert_eq!(
        sent,
        vec![Action::Container {
            id,
            kind: crate::actions::ContainerAction::Kill
        }]
    );
}

#[test]
fn auth_off_command_401_returns_to_signed_out_with_a_cancellable_sign_in() {
    let mut a = commands_app();
    open_sign_in_from_settings(&mut a);
    // Signed in a moment ago: the late-401 window must not swallow a command's 401.
    a.handle_app_event(AppEvent::LoginResult(Ok(())));
    assert!(a.can_act() && a.login.is_none());
    a.handle_app_event(AppEvent::CommandResult {
        label: "kill",
        result: Err(RequestError {
            message: "HTTP 401: ".to_string(),
            unauthorized: true,
        }),
    });
    assert!(!a.can_act());
    assert!(a.login.is_some());
    press(&mut a, key(KeyCode::Esc));
    assert!(a.login.is_none());
    assert!(!a.can_act());
}

#[test]
fn auth_on_keeps_the_late_401_window_and_the_mandatory_sign_in() {
    let mut a = signed_in_ago(1);
    a.handle_app_event(AppEvent::CommandResult {
        label: "kill",
        result: Err(RequestError {
            message: "HTTP 401: ".to_string(),
            unauthorized: true,
        }),
    });
    assert!(a.login.is_none() && a.can_act(), "inside the window");
    let mut a = signed_in_ago(6);
    a.handle_app_event(fetch_failed(true));
    press(&mut a, key(KeyCode::Esc));
    assert!(a.login.is_some(), "no way out on an auth-on server");
}

#[test]
fn signed_out_user_cannot_pause_a_monitor() {
    let mut a = app();
    a.current = PageId::Settings;
    let sent = press_char(&mut a, ' ');
    assert!(sent.is_empty());
    assert_eq!(a.store.paused_count(), 0);
    assert!(top_line(&mut a).contains("Live"));
}

#[test]
fn mouse_moves_cause_no_redraw() {
    let mut a = app();
    a.dirty = false;
    a.handle_app_event(AppEvent::Input(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Moved,
        column: 3,
        row: 3,
        modifiers: KeyModifiers::NONE,
    })));
    assert!(!a.dirty);
    press_char(&mut a, '2');
    assert!(a.dirty);
}

#[test]
fn help_shows_sign_in_and_out_on_the_longest_page_at_80_by_24() {
    let mut a = commands_app();
    press_char(&mut a, '?');
    let s = screen(&mut a, 80, 24);
    assert!(s.contains("Ctrl+L, Ctrl+O"), "{s}");
}

/// Overview with one needs-attention row of the given kind, signed in so actions exist.
fn overview_with_problem(service: bool) -> App {
    let mut a = app();
    a.authenticated = true;
    if service {
        a.store.systemd.set(kw_types::systemd::SystemdSnapshot {
            timestamp: "2026-11-04T12:00:00+00:00".to_string(),
            units: vec![crate::test_fixtures::unit(
                "db.service",
                kw_types::systemd::UnitActiveState::Failed,
            )],
            failed_count: 1,
            active_count: 0,
            inactive_count: 0,
        });
    } else {
        a.store.trees.set(vec![crate::test_fixtures::tree(
            10,
            Some(kw_types::process::ProcessState::Gone),
        )]);
    }
    a
}

#[test]
fn enter_twice_from_overview_runs_nothing() {
    for service in [true, false] {
        let mut a = overview_with_problem(service);
        let first = press(&mut a, key(KeyCode::Enter));
        assert_eq!(a.current, PageId::Workloads);
        let second = press(&mut a, key(KeyCode::Enter));
        let third = press(&mut a, key(KeyCode::Enter));
        assert!(
            first.is_empty() && second.is_empty() && third.is_empty(),
            "service: {service}"
        );
        assert!(a.confirm.is_none());
        // One deliberate pick does act, so the check above is not vacuous.
        press(&mut a, key(KeyCode::Down));
        assert!(!press(&mut a, key(KeyCode::Enter)).is_empty() || a.confirm.is_some());
    }
}

#[test]
fn second_update_press_while_running_is_ignored() {
    let mut a = app();
    let first = a.dispatch(Action::UpdateSelf);
    assert!(first.contains(&Action::UpdateSelf));
    assert_eq!(a.toast.as_ref().unwrap().text, "Checking for updates…");
    let second = a.dispatch(Action::UpdateSelf);
    assert!(!second.contains(&Action::UpdateSelf));
}

#[test]
fn update_result_toasts_and_clears_the_flag() {
    let mut a = app();
    a.dispatch(Action::UpdateSelf);
    let actions = a.handle_app_event(AppEvent::UpdateResult(Ok(kw_update::Outcome::Updated {
        from: "2.0.0".to_string(),
        to: "2.1.0".to_string(),
    })));
    let toast = a.toast.as_ref().unwrap();
    assert_eq!(
        toast.text,
        "Updated kwtui 2.0.0 → 2.1.0, restart kwtui to use it"
    );
    assert!(!toast.is_err);
    assert_eq!(actions, vec![Action::ExpireToast(toast.seq)]);
    assert!(!a.updating);

    a.handle_app_event(AppEvent::UpdateResult(Ok(kw_update::Outcome::UpToDate {
        version: "2.0.0".to_string(),
    })));
    assert_eq!(a.toast.as_ref().unwrap().text, "kwtui 2.0.0 is up to date");

    a.dispatch(Action::UpdateSelf);
    a.handle_app_event(AppEvent::UpdateResult(Err("boom".to_string())));
    let toast = a.toast.as_ref().unwrap();
    assert_eq!(toast.text, "update failed: boom");
    assert!(toast.is_err);
    // A failed check can be tried again.
    assert!(a.dispatch(Action::UpdateSelf).contains(&Action::UpdateSelf));
}

#[test]
fn a_newer_kwtui_shows_in_the_top_line_until_updated() {
    let mut a = app();
    assert!(!top_line(&mut a).contains("available"));
    a.handle_app_event(AppEvent::UpdateAvailable("2.1.0".to_string()));
    let line = top_line(&mut a);
    assert!(line.contains("kwtui 2.1.0 available"), "{line}");
    a.handle_app_event(AppEvent::UpdateResult(Ok(kw_update::Outcome::Updated {
        from: "2.0.0".to_string(),
        to: "2.1.0".to_string(),
    })));
    assert!(!top_line(&mut a).contains("available"));
}
