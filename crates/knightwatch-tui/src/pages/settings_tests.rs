#![allow(
    clippy::assert_is_empty,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use crossterm::event::{Event, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui_image::picker::Picker;

use super::*;
use crate::{
    app::App,
    data::Store,
    events::AppEvent,
    help,
    pages::PageId,
    test_fixtures::{draw, info_all_off, info_all_on, key, store_with},
};

fn thresholds() -> Thresholds {
    Thresholds {
        cpu_warn: 80.0,
        memory_warn: 70.0,
        disk_warn: 60.0,
        battery_low: 20.0,
    }
}

/// Everything on, allowed and loaded; sign-in off, so the user can act.
fn loaded() -> Store {
    let mut s = store_with(info_all_on());
    s.thresholds.set(thresholds());
    s.refresh_mask.set(RefreshMask::default());
    s
}

fn ctx(s: &Store, can_act: bool) -> Ctx<'_> {
    Ctx { store: s, can_act }
}

fn press(page: &mut SettingsPage, s: &Store, code: KeyCode) -> Outcome {
    page.key(key(code), &ctx(s, true))
}

fn ch(page: &mut SettingsPage, s: &Store, c: char) -> Outcome {
    press(page, s, KeyCode::Char(c))
}

fn on(row: Row) -> SettingsPage {
    SettingsPage {
        selected: Some(row),
        ..SettingsPage::default()
    }
}

fn screen_for(page: &mut SettingsPage, s: &Store, can_act: bool, w: u16, h: u16) -> String {
    draw(w, h, |f| page.render(f, f.area(), &ctx(s, can_act)))
}

fn screen(page: &mut SettingsPage, s: &Store) -> String {
    screen_for(page, s, true, 80, 40)
}

fn action(outcome: Outcome) -> Action {
    match outcome {
        Outcome::Run(a) => a,
        _ => panic!("expected an action"),
    }
}

fn set_control(s: &Store, m: Monitor, paused: bool, interval_ms: u64) {
    let mut c = s.controls.get(m).lock().unwrap();
    c.paused = paused;
    c.interval_ms = interval_ms;
}

#[test]
fn only_enabled_monitors_are_listed() {
    let mut info = info_all_on();
    info.blind = true;
    info.docker = false;
    let listed = rows(&info);
    assert!(!listed.contains(&Row::Monitor(Monitor::Screen)));
    assert!(!listed.contains(&Row::Monitor(Monitor::Docker)));
    assert!(listed.contains(&Row::Monitor(Monitor::Systemd)));

    let mut s = loaded();
    s.info = info;
    let text = screen(&mut SettingsPage::default(), &s);
    assert!(text.contains("Services"), "{text}");
    assert!(!text.contains("Containers"), "{text}");
    assert!(!text.contains("Screens"), "{text}");
}

#[test]
fn rows_without_system_keep_the_server_rows() {
    let mut info = crate::test_fixtures::info_all_off();
    assert_eq!(
        rows(&info),
        vec![Row::Telegram, Row::Slack, Row::UpdateSelf]
    );
    info.auth_enabled = true;
    info.shutdown_enabled = true;
    assert_eq!(
        rows(&info),
        vec![
            Row::Telegram,
            Row::Slack,
            Row::SignInOut,
            Row::Shutdown,
            Row::UpdateSelf
        ]
    );
}

#[test]
fn update_row_is_always_last_and_enter_runs_update() {
    let s = loaded();
    assert_eq!(rows(&s.info).last(), Some(&Row::UpdateSelf));
    assert_eq!(rows(&info_all_off()).last(), Some(&Row::UpdateSelf));
    // Signed out too: it updates this program, not the server.
    for can_act in [false, true] {
        let mut page = on(Row::UpdateSelf);
        assert_eq!(
            action(page.key(key(KeyCode::Enter), &ctx(&s, can_act))),
            Action::UpdateSelf
        );
    }
    let text = screen(&mut SettingsPage::default(), &s);
    assert!(text.contains("Update kwtui"), "{text}");
    assert!(text.contains(env!("CARGO_PKG_VERSION")), "{text}");
}

#[test]
fn space_pauses_a_live_monitor_and_resumes_a_paused_one() {
    let s = loaded();
    let mut page = on(Row::Monitor(Monitor::System));
    assert_eq!(
        action(ch(&mut page, &s, ' ')),
        Action::Pause(Monitor::System)
    );
    set_control(&s, Monitor::System, true, 1000);
    assert_eq!(
        action(ch(&mut page, &s, ' ')),
        Action::Resume(Monitor::System)
    );
}

#[test]
fn plus_and_minus_change_interval_by_500_with_a_250_floor() {
    let s = loaded();
    let m = Monitor::Processes;
    let mut page = on(Row::Monitor(m));
    let to = |page: &mut SettingsPage, c| match ch(page, &s, c) {
        Outcome::Run(Action::SetInterval(got, ms)) => {
            assert_eq!(got, m);
            Some(ms)
        }
        Outcome::Handled => None,
        _ => panic!("unexpected outcome"),
    };
    set_control(&s, m, false, 1000);
    assert_eq!(to(&mut page, '+'), Some(1500));
    assert_eq!(to(&mut page, '-'), Some(500));
    set_control(&s, m, false, 500);
    assert_eq!(to(&mut page, '-'), Some(250));
    // At the floor `-` sends nothing, and `+` steps up by 500.
    set_control(&s, m, false, 250);
    assert_eq!(to(&mut page, '-'), None);
    assert_eq!(to(&mut page, '+'), Some(750));
    // Off the 500 ms grid: step by 500 and never go under 250.
    set_control(&s, m, false, 1200);
    assert_eq!(to(&mut page, '-'), Some(700));
    set_control(&s, m, false, 300);
    assert_eq!(to(&mut page, '-'), Some(250));
    set_control(&s, m, false, 100);
    assert_eq!(to(&mut page, '-'), None);
}

#[test]
fn plus_and_minus_only_work_on_a_monitor_row() {
    let s = loaded();
    let mut page = on(Row::Telegram);
    assert!(matches!(ch(&mut page, &s, '+'), Outcome::Ignored));
}

#[test]
fn pausing_warning_is_shown() {
    let text = screen(&mut SettingsPage::default(), &loaded());
    assert!(text.contains("stops collection on the server"), "{text}");
    assert!(
        text.contains("Alarms and notifications rely on it"),
        "{text}"
    );
}

#[test]
fn each_monitor_follows_its_own_permission() {
    let mut s = loaded();
    s.info.allow_docker_commands = false;
    let mut docker = on(Row::Monitor(Monitor::Docker));
    assert!(matches!(ch(&mut docker, &s, ' '), Outcome::Ignored));
    assert!(matches!(ch(&mut docker, &s, '+'), Outcome::Ignored));
    assert!(docker.hints(&ctx(&s, true)).is_empty());
    let mut procs = on(Row::Monitor(Monitor::Processes));
    assert!(matches!(ch(&mut procs, &s, ' '), Outcome::Run(_)));
    let text = screen(&mut SettingsPage::default(), &s);
    assert!(text.contains("read-only"), "{text}");

    // System's permission covers thresholds and the mask.
    s.info.allow_system_resources_commands = false;
    assert!(matches!(
        press(&mut on(Row::Threshold(0)), &s, KeyCode::Enter),
        Outcome::Ignored
    ));
    assert!(matches!(
        ch(&mut on(Row::Mask(0)), &s, ' '),
        Outcome::Ignored
    ));
}

#[test]
fn not_signed_in_shows_values_but_changes_nothing() {
    let mut s = loaded();
    s.info.auth_enabled = true;
    let mut page = on(Row::Monitor(Monitor::System));
    let text = screen_for(&mut page, &s, false, 80, 40);
    assert!(text.contains("Sign in to change settings"), "{text}");
    assert!(text.contains("80%"), "{text}");
    let signed_out = ctx(&s, false);
    for (row, code) in [
        (Row::Monitor(Monitor::System), KeyCode::Char(' ')),
        (Row::Monitor(Monitor::System), KeyCode::Char('+')),
        (Row::Threshold(0), KeyCode::Enter),
        (Row::Mask(0), KeyCode::Char(' ')),
        (Row::Mask(0), KeyCode::Enter),
        (Row::Shutdown, KeyCode::Enter),
    ] {
        let mut page = on(row);
        assert!(
            matches!(page.key(key(code), &signed_out), Outcome::Ignored),
            "{row:?}"
        );
        assert!(!page.typing());
    }
}

#[test]
fn without_enable_auth_commands_and_shutdown_still_need_a_token() {
    let s = loaded();
    assert!(!s.info.auth_enabled);
    let signed_out = ctx(&s, false);
    let text = screen_for(&mut SettingsPage::default(), &s, false, 80, 40);
    assert!(text.contains("Sign in to change settings"), "{text}");
    assert!(text.contains("signed out"), "{text}");
    for (row, code) in [
        (Row::Monitor(Monitor::System), KeyCode::Char(' ')),
        (Row::Threshold(0), KeyCode::Enter),
        (Row::Mask(0), KeyCode::Char(' ')),
    ] {
        let mut page = on(row);
        assert!(
            matches!(page.key(key(code), &signed_out), Outcome::Ignored),
            "{row:?}"
        );
    }
    assert!(matches!(
        on(Row::SignInOut).key(key(KeyCode::Enter), &signed_out),
        Outcome::OpenLogin
    ));
    // shutdown follows the command rule
    assert!(matches!(
        on(Row::Shutdown).key(key(KeyCode::Enter), &signed_out),
        Outcome::Ignored
    ));
    // Signed in, the same row signs out and nothing asks to sign in.
    let text = screen_for(&mut SettingsPage::default(), &s, true, 80, 40);
    assert!(
        text.contains("Sign out") && !text.contains("Sign in to"),
        "{text}"
    );
}

#[test]
fn a_server_that_allows_no_commands_has_nothing_to_sign_in_for() {
    let s = store_with(info_all_off());
    let text = screen_for(&mut SettingsPage::default(), &s, false, 80, 40);
    assert!(!text.contains("Sign in"), "{text}");
}

#[test]
fn shutdown_alone_is_something_to_sign_in_for() {
    let mut s = store_with(info_all_off());
    s.info.shutdown_enabled = true;
    assert!(rows(&s.info).contains(&Row::SignInOut));
    let text = screen_for(&mut SettingsPage::default(), &s, false, 80, 40);
    assert!(text.contains("Sign in"), "{text}");
}

#[test]
fn enter_edits_threshold_and_sends_all_four_values() {
    let s = loaded();
    let mut page = on(Row::Threshold(1));
    assert!(matches!(
        press(&mut page, &s, KeyCode::Enter),
        Outcome::Handled
    ));
    assert!(page.typing());
    press(&mut page, &s, KeyCode::Backspace);
    press(&mut page, &s, KeyCode::Backspace);
    ch(&mut page, &s, '5');
    ch(&mut page, &s, '5');
    let sent = action(press(&mut page, &s, KeyCode::Enter));
    assert_eq!(
        sent,
        Action::SetThresholds(Thresholds {
            memory_warn: 55.0,
            ..thresholds()
        })
    );
    assert!(!page.typing());
}

#[test]
fn threshold_rejects_above_100_or_not_a_number() {
    let s = loaded();
    let mut page = on(Row::Threshold(0));
    press(&mut page, &s, KeyCode::Enter);
    let clear = |page: &mut SettingsPage| {
        for _ in 0..8 {
            press(page, &s, KeyCode::Backspace);
        }
    };
    clear(&mut page);
    for c in "101".chars() {
        ch(&mut page, &s, c);
    }
    assert!(matches!(
        press(&mut page, &s, KeyCode::Enter),
        Outcome::Handled
    ));
    assert!(page.typing());
    assert!(screen(&mut page, &s).contains("from 0 to 100"));

    clear(&mut page);
    for c in "1.2.3".chars() {
        ch(&mut page, &s, c);
    }
    assert!(matches!(
        press(&mut page, &s, KeyCode::Enter),
        Outcome::Handled
    ));
    assert!(screen(&mut page, &s).contains("Not a number"));

    clear(&mut page);
    assert!(matches!(
        press(&mut page, &s, KeyCode::Enter),
        Outcome::Handled
    ));
    // Letters never enter the field, and say why.
    ch(&mut page, &s, 'x');
    assert!(screen(&mut page, &s).contains("digits and . only"));
    assert!(page.typing());

    // 100 itself is allowed.
    for c in "100".chars() {
        ch(&mut page, &s, c);
    }
    assert!(matches!(
        press(&mut page, &s, KeyCode::Enter),
        Outcome::Run(Action::SetThresholds(_))
    ));
}

#[test]
fn altgr_digits_are_accepted_while_editing() {
    let s = loaded();
    let mut page = on(Row::Threshold(0));
    press(&mut page, &s, KeyCode::Enter);
    press(&mut page, &s, KeyCode::Backspace);
    press(&mut page, &s, KeyCode::Backspace);
    let altgr = KeyEvent::new(
        KeyCode::Char('7'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    );
    page.key(altgr, &ctx(&s, true));
    assert!(screen(&mut page, &s).contains("[7_]"));
}

#[test]
fn typing_q_while_editing_does_not_quit() {
    let mut app = App::new(info_all_on(), Picker::halfblocks());
    app.store.thresholds.set(thresholds());
    app.current = PageId::Settings;
    app.authenticated = true;
    let send = |app: &mut App, code| {
        app.handle_app_event(AppEvent::Input(Event::Key(key(code))));
    };
    // Screens, Processes, System, Services and Containers come first.
    for _ in 0..5 {
        send(&mut app, KeyCode::Down);
    }
    send(&mut app, KeyCode::Enter);
    send(&mut app, KeyCode::Char('q'));
    assert!(!app.should_quit);
    send(&mut app, KeyCode::Char('?'));
    assert!(!app.help_open);
    send(&mut app, KeyCode::Char('2'));
    assert_eq!(app.current, PageId::Settings);
    send(&mut app, KeyCode::Esc);
    send(&mut app, KeyCode::Char('q'));
    assert!(app.should_quit);
}

#[test]
fn esc_cancels_a_threshold_edit() {
    let s = loaded();
    let mut page = on(Row::Threshold(0));
    press(&mut page, &s, KeyCode::Enter);
    ch(&mut page, &s, '9');
    assert!(matches!(
        press(&mut page, &s, KeyCode::Esc),
        Outcome::Handled
    ));
    assert!(!page.typing());
    // The value did not change.
    assert!(screen(&mut page, &s).contains("80%"));
}

#[test]
fn server_sync_does_not_overwrite_an_edit_in_progress() {
    let mut s = loaded();
    let mut page = on(Row::Threshold(0));
    press(&mut page, &s, KeyCode::Enter);
    press(&mut page, &s, KeyCode::Backspace);
    press(&mut page, &s, KeyCode::Backspace);
    ch(&mut page, &s, '6');
    s.thresholds.set(Thresholds {
        cpu_warn: 10.0,
        disk_warn: 30.0,
        ..thresholds()
    });
    assert!(screen(&mut page, &s).contains("[6_]"));
    // The other three go out as the server now has them.
    let sent = action(press(&mut page, &s, KeyCode::Enter));
    assert_eq!(
        sent,
        Action::SetThresholds(Thresholds {
            cpu_warn: 6.0,
            disk_warn: 30.0,
            ..thresholds()
        })
    );
}

#[test]
fn thresholds_not_loaded_cannot_be_edited() {
    let mut s = store_with(info_all_on());
    let mut page = on(Row::Threshold(0));
    assert!(matches!(
        press(&mut page, &s, KeyCode::Enter),
        Outcome::Ignored
    ));
    assert!(!page.typing());
    assert!(page.hints(&ctx(&s, true)).is_empty());
    let text = screen(&mut page, &s);
    assert!(text.contains("Waiting for data"), "{text}");
    assert!(text.contains("--"), "{text}");

    // A failed feed says so, and keeps the values it had.
    s.refresh_mask.set(RefreshMask::default());
    s.thresholds.fail("boom".to_string());
    let text = screen(&mut page, &s);
    assert!(text.contains("Update failed"), "{text}");
    assert!(!text.contains("Waiting for data"), "{text}");
    s.thresholds.set(thresholds());
    s.thresholds.fail("boom".to_string());
    let text = screen(&mut page, &s);
    assert!(
        text.contains("80%") && text.contains("Update failed"),
        "{text}"
    );
    assert!(matches!(
        press(&mut page, &s, KeyCode::Enter),
        Outcome::Handled
    ));
}

#[test]
fn space_toggles_refresh_item_and_sends_whole_mask() {
    let s = loaded();
    let mut page = on(Row::Mask(3));
    assert_eq!(
        action(ch(&mut page, &s, ' ')),
        Action::SetRefreshMask(RefreshMask {
            networks: false,
            ..RefreshMask::default()
        })
    );
    // Enter does not: the hints and the spec say Space.
    assert!(matches!(
        press(&mut page, &s, KeyCode::Enter),
        Outcome::Ignored
    ));
    let none = store_with(info_all_on());
    assert!(matches!(ch(&mut page, &none, ' '), Outcome::Ignored));
}

#[test]
fn value_changed_elsewhere_shows_here() {
    let mut s = loaded();
    let mut page = SettingsPage::default();
    let text = screen(&mut page, &s);
    assert!(text.contains("80%"), "{text}");
    s.thresholds.set(Thresholds {
        cpu_warn: 42.0,
        ..thresholds()
    });
    s.refresh_mask.set(RefreshMask {
        gpus: false,
        ..RefreshMask::default()
    });
    let text = screen(&mut page, &s);
    assert!(text.contains("42%"), "{text}");
    let gpu = text.lines().find(|l| l.contains("GPU")).unwrap();
    assert!(gpu.contains("off"), "{gpu}");
}

#[test]
fn telegram_status_is_shown() {
    let mut s = loaded();
    let line = |s: &Store| {
        screen(&mut SettingsPage::default(), s)
            .lines()
            .find(|l| l.contains("Telegram bot"))
            .unwrap()
            .to_string()
    };
    assert!(line(&s).contains("on"));
    s.info.telegram_bot = false;
    assert!(line(&s).contains("off"));
}

#[test]
fn slack_status_is_shown() {
    let mut s = loaded();
    let line = |s: &Store| {
        screen(&mut SettingsPage::default(), s)
            .lines()
            .find(|l| l.contains("Slack bot"))
            .unwrap()
            .to_string()
    };
    assert!(line(&s).contains("on"));
    s.info.slack_bot = false;
    assert!(line(&s).contains("off"));
}

#[test]
fn shutdown_only_when_allowed_and_asks_first() {
    let mut s = loaded();
    s.info.shutdown_enabled = false;
    assert!(!rows(&s.info).contains(&Row::Shutdown));
    assert!(!screen(&mut SettingsPage::default(), &s).contains("Shut down"));

    s.info.shutdown_enabled = true;
    let mut page = on(Row::Shutdown);
    match press(&mut page, &s, KeyCode::Enter) {
        Outcome::Confirm { action, .. } => assert_eq!(action, Action::Shutdown),
        _ => panic!("shutdown must ask first"),
    }
    // Nothing but Enter reaches it.
    assert!(matches!(ch(&mut page, &s, ' '), Outcome::Ignored));
}

#[test]
fn shutdown_needs_sign_in() {
    let mut s = loaded();
    s.info.auth_enabled = true;
    let mut page = on(Row::Shutdown);
    assert!(matches!(
        page.key(key(KeyCode::Enter), &ctx(&s, false)),
        Outcome::Ignored
    ));
    assert!(page.hints(&ctx(&s, false)).is_empty());
    assert!(matches!(
        page.key(key(KeyCode::Enter), &ctx(&s, true)),
        Outcome::Confirm { .. }
    ));
}

#[test]
fn a_selection_that_vanished_never_lands_on_shutdown() {
    let mut s = loaded();
    let mut page = on(Row::Shutdown);
    s.info.shutdown_enabled = false;
    assert!(matches!(
        press(&mut page, &s, KeyCode::Enter),
        Outcome::Ignored
    ));
    screen(&mut page, &s);
    assert_eq!(page.selected, Some(Row::Monitor(Monitor::Screen)));
}

#[test]
fn enter_on_sign_out_returns_logout() {
    let mut s = loaded();
    s.info.auth_enabled = true;
    let mut page = on(Row::SignInOut);
    assert_eq!(
        action(page.key(key(KeyCode::Enter), &ctx(&s, true))),
        Action::Logout
    );
    assert!(matches!(
        page.key(key(KeyCode::Enter), &ctx(&s, false)),
        Outcome::OpenLogin
    ));
    assert_eq!(page.hints(&ctx(&s, false)), vec![Hint("Enter", "sign in")]);
    // Off on the server: the row stays while any command is allowed, and goes with the last one.
    s.info.auth_enabled = false;
    assert!(rows(&s.info).contains(&Row::SignInOut));
    assert!(!rows(&info_all_off()).contains(&Row::SignInOut));
}

#[test]
fn hints_show_only_what_the_row_can_do() {
    let s = loaded();
    let hints = |row| on(row).hints(&ctx(&s, true));
    assert_eq!(
        hints(Row::Monitor(Monitor::Systemd)),
        vec![Hint("Space", "pause"), Hint("+ -", "interval")]
    );
    assert_eq!(hints(Row::Threshold(2)), vec![Hint("Enter", "edit")]);
    assert_eq!(hints(Row::Mask(0)), vec![Hint("Space", "toggle")]);
    assert!(hints(Row::Telegram).is_empty());
    assert!(hints(Row::Slack).is_empty());
    set_control(&s, Monitor::Systemd, true, 5000);
    assert_eq!(
        hints(Row::Monitor(Monitor::Systemd))[0],
        Hint("Space", "resume")
    );
    let mut page = on(Row::Threshold(0));
    press(&mut page, &s, KeyCode::Enter);
    assert_eq!(
        page.hints(&ctx(&s, true)),
        vec![Hint("Enter", "save"), Hint("Esc", "cancel")]
    );
}

#[test]
fn long_list_scrolls_at_80_by_24() {
    let s = loaded();
    let mut page = SettingsPage::default();
    // The body at 80x24 is 18 rows: frame lines take six.
    let top = screen_for(&mut page, &s, true, 80, 18);
    assert!(top.contains("Screens"), "{top}");
    assert!(!top.contains("Shut down"), "{top}");
    for _ in 0..40 {
        press(&mut page, &s, KeyCode::Down);
        screen_for(&mut page, &s, true, 80, 18);
    }
    let bottom = screen_for(&mut page, &s, true, 80, 18);
    assert!(bottom.contains("Shut down"), "{bottom}");
    assert!(bottom.contains("▸"), "{bottom}");
    assert!(!bottom.contains("Screens"), "{bottom}");
    // Back to the top.
    for _ in 0..40 {
        press(&mut page, &s, KeyCode::Up);
        screen_for(&mut page, &s, true, 80, 18);
    }
    assert!(screen_for(&mut page, &s, true, 80, 18).contains("Screens"));
}

#[test]
fn help_fits_at_80_by_24() {
    let page = SettingsPage::default();
    let text = draw(80, 18, |f| {
        help::render(f, f.area(), PageId::Settings, page.help());
    });
    assert!(text.contains("Cancel a threshold edit"), "{text}");
    assert!(text.contains("Ctrl+O"), "{text}");
}

#[test]
fn drawing_never_panics_at_any_size() {
    let mut s = loaded();
    s.info.auth_enabled = true;
    s.info.shutdown_enabled = true;
    for w in 0..90 {
        for h in 0..30 {
            let mut page = on(Row::Shutdown);
            screen_for(&mut page, &s, false, w, h);
            page.editing = Some((0, "12".to_string()));
            screen_for(&mut page, &s, true, w, h);
        }
    }
}

#[test]
fn clicking_only_picks_a_row() {
    let s = loaded();
    let mut page = SettingsPage::default();
    screen(&mut page, &s);
    for want in [Row::Mask(0), Row::Monitor(Monitor::System), Row::Shutdown] {
        let (rect, row) = page.hits.iter().find(|(_, r)| *r == want).copied().unwrap();
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: rect.x,
            row: rect.y,
            modifiers: KeyModifiers::NONE,
        };
        // Twice: a double click must not change anything either.
        for _ in 0..2 {
            assert!(matches!(
                page.mouse(click, &ctx(&s, true)),
                Outcome::Handled
            ));
            assert_eq!(page.selected, Some(row));
        }
        assert!(!page.typing());
    }
}

fn settings_app() -> App {
    let mut app = App::new(info_all_on(), Picker::halfblocks());
    app.store.thresholds.set(thresholds());
    app.store.refresh_mask.set(RefreshMask::default());
    app.current = PageId::Settings;
    // Commands need a token on every server.
    app.authenticated = true;
    app
}

fn send(app: &mut App, code: KeyCode) -> Vec<Action> {
    app.handle_app_event(AppEvent::Input(Event::Key(key(code))))
}

fn down(app: &mut App, n: usize) {
    for _ in 0..n {
        send(app, KeyCode::Down);
    }
}

/// Types `text` over the field being edited and presses Enter.
fn type_value(app: &mut App, text: &str) -> Vec<Action> {
    send(app, KeyCode::Enter);
    for _ in 0..6 {
        send(app, KeyCode::Backspace);
    }
    for c in text.chars() {
        send(app, KeyCode::Char(c));
    }
    send(app, KeyCode::Enter)
}

#[test]
fn two_fast_mask_toggles_keep_both() {
    let mut app = settings_app();
    // Five monitors, four thresholds, then CPU, Memory, Disks, Network, Thermals.
    down(&mut app, 12);
    let first = send(&mut app, KeyCode::Char(' '));
    down(&mut app, 1);
    let second = send(&mut app, KeyCode::Char(' '));
    assert_eq!(
        first,
        vec![Action::SetRefreshMask(RefreshMask {
            networks: false,
            ..RefreshMask::default()
        })]
    );
    assert_eq!(
        second,
        vec![Action::SetRefreshMask(RefreshMask {
            networks: false,
            temperatures: false,
            ..RefreshMask::default()
        })]
    );
}

#[test]
fn two_threshold_edits_keep_both() {
    let mut app = settings_app();
    down(&mut app, 5);
    let first = type_value(&mut app, "5");
    down(&mut app, 1);
    let second = type_value(&mut app, "6");
    assert_eq!(
        first,
        vec![Action::SetThresholds(Thresholds {
            cpu_warn: 5.0,
            ..thresholds()
        })]
    );
    assert_eq!(
        second,
        vec![Action::SetThresholds(Thresholds {
            cpu_warn: 5.0,
            memory_warn: 6.0,
            ..thresholds()
        })]
    );
}

#[test]
fn a_failed_change_is_undone_by_the_next_sync() {
    let mut app = settings_app();
    down(&mut app, 5);
    type_value(&mut app, "5");
    assert_eq!(app.store.thresholds.value.as_ref().unwrap().cpu_warn, 5.0);
    app.handle_app_event(AppEvent::CommandResult {
        label: "thresholds",
        result: Err(crate::events::RequestError {
            message: "boom".to_string(),
            unauthorized: false,
        }),
    });
    assert!(app.toast.as_ref().unwrap().is_err);
    app.handle_app_event(AppEvent::ThresholdsSynced(thresholds()));
    assert_eq!(app.store.thresholds.value, Some(thresholds()));
}

#[test]
fn a_failed_poll_status_is_shown_and_the_row_keeps_its_values() {
    let mut s = loaded();
    s.apply(&AppEvent::PollStatusSynced {
        monitor: Monitor::Docker,
    });
    s.apply(&AppEvent::FetchFailed {
        feed: crate::data::FeedId::PollStatus(Monitor::Docker),
        error: crate::events::RequestError {
            message: "boom".to_string(),
            unauthorized: false,
        },
    });
    let text = screen(&mut SettingsPage::default(), &s);
    assert!(text.contains("Containers: Update failed"), "{text}");
    assert!(text.contains("boom"), "{text}");
    let row = text.lines().find(|l| l.contains("Containers    ")).unwrap();
    assert!(row.contains("live") && row.contains("5000 ms"), "{row}");
    // A monitor that is off is never mentioned.
    s.info.docker = false;
    assert!(!screen(&mut SettingsPage::default(), &s).contains("Containers"));
}

#[test]
fn enter_never_confirms_a_prompt() {
    let mut app = settings_app();
    // Five monitors, four thresholds, six refresh items, Telegram, Slack and Sign out come first.
    down(&mut app, 18);
    assert!(send(&mut app, KeyCode::Enter).is_empty());
    assert!(app.confirm.is_some());
    // A held or double-tapped Enter does nothing.
    assert!(send(&mut app, KeyCode::Enter).is_empty());
    assert!(send(&mut app, KeyCode::Enter).is_empty());
    assert!(app.confirm.is_some());
    assert!(!app.should_quit);
    assert_eq!(send(&mut app, KeyCode::Char('y')), vec![Action::Shutdown]);
}

#[test]
fn esc_and_n_cancel_the_shutdown_prompt() {
    for code in [KeyCode::Esc, KeyCode::Char('n'), KeyCode::Char('N')] {
        let mut app = settings_app();
        down(&mut app, 18);
        send(&mut app, KeyCode::Enter);
        assert!(send(&mut app, code).is_empty());
        assert!(app.confirm.is_none());
    }
}

#[test]
fn leaving_the_page_by_a_tab_click_cancels_the_edit() {
    let mut app = settings_app();
    down(&mut app, 5);
    send(&mut app, KeyCode::Enter);
    send(&mut app, KeyCode::Char('9'));
    assert!(draw(80, 24, |f| app.render(f)).contains("[809_]"));
    // The page line is the second row, and "1 Overview" starts at column 1.
    app.handle_app_event(AppEvent::Input(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 2,
        row: 1,
        modifiers: KeyModifiers::NONE,
    })));
    assert_eq!(app.current, PageId::Overview);
    send(&mut app, KeyCode::Char('6'));
    let text = draw(80, 24, |f| app.render(f));
    assert!(!text.contains("[80"), "{text}");
    assert!(text.contains("80%"), "{text}");
}

#[test]
fn edge_values_100_5_0_and_empty() {
    let s = loaded();
    let mut page = on(Row::Threshold(0));
    let enter = |page: &mut SettingsPage, text: &str| {
        press(page, &s, KeyCode::Enter);
        for _ in 0..8 {
            press(page, &s, KeyCode::Backspace);
        }
        for c in text.chars() {
            ch(page, &s, c);
        }
        press(page, &s, KeyCode::Enter)
    };
    assert!(matches!(enter(&mut page, "100.5"), Outcome::Handled));
    assert!(screen(&mut page, &s).contains("from 0 to 100"));
    page.editing = None;
    assert!(matches!(enter(&mut page, ""), Outcome::Handled));
    assert!(screen(&mut page, &s).contains("Not a number"));
    page.editing = None;
    let sent = action(enter(&mut page, "0"));
    assert_eq!(
        sent,
        Action::SetThresholds(Thresholds {
            cpu_warn: 0.0,
            ..thresholds()
        })
    );
}

#[test]
fn losing_permission_mid_edit_refuses_and_keeps_the_field() {
    let mut s = loaded();
    let mut page = on(Row::Threshold(0));
    press(&mut page, &s, KeyCode::Enter);
    s.info.allow_system_resources_commands = false;
    assert!(matches!(
        press(&mut page, &s, KeyCode::Enter),
        Outcome::Handled
    ));
    assert!(page.typing());
    assert!(screen(&mut page, &s).contains("doesn't allow changing thresholds"));
    // Signed out says so instead.
    s.info.allow_system_resources_commands = true;
    s.info.auth_enabled = true;
    assert!(matches!(
        page.key(key(KeyCode::Enter), &ctx(&s, false)),
        Outcome::Handled
    ));
    assert!(screen_for(&mut page, &s, false, 80, 40).contains("Sign in to change thresholds"));
    press(&mut page, &s, KeyCode::Esc);
    assert!(!page.typing());
}

#[test]
fn update_row_shows_a_newer_version() {
    let mut s = loaded();
    s.update_available = Some("2.1.0".to_string());
    let text = screen(&mut SettingsPage::default(), &s);
    let want = format!("{} → 2.1.0 available", env!("CARGO_PKG_VERSION"));
    assert!(text.contains(&want), "{text}");
}
