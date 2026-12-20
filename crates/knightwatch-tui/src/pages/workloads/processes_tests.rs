#![allow(
    clippy::assert_is_empty,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use crossterm::event::{Event, KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui_image::picker::Picker;
use std::sync::atomic::Ordering;

use kw_types::process::{FDType, FileDescriptorInfo, IOStats};

use super::{
    super::{Kind, WorkloadsPage},
    *,
};
use crate::{
    app::App,
    attention::Target,
    data::Store,
    events::{AppEvent, CommandOutcome, RequestError},
    pages::{Ctx, Hint, Outcome, Page, PageId},
    test_fixtures::{draw, info_all_on, key, store_with, tree},
};

fn proc(pid: u32, name: &str, state: ProcessState) -> ProcessSnapshot {
    ProcessSnapshot {
        pid,
        name: name.to_string(),
        state,
        cpu_usage: 1.5,
        memory_bytes: 48 * 1024 * 1024,
        disk_usage: 4096,
        cwd: None,
        cmdline: vec![],
        open_files: vec![],
        io_stats: None,
    }
}

fn store(trees: Vec<ProcessTree>, top: Vec<ProcessSnapshot>) -> Store {
    let mut s = store_with(info_all_on());
    s.trees.set(trees);
    s.top.set(top);
    s
}

fn page() -> WorkloadsPage {
    WorkloadsPage {
        kind: Kind::Processes,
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

fn keys(rows: &[TableRow]) -> Vec<&str> {
    rows.iter().map(|r| r.key.as_str()).collect()
}

fn labels(list: &[ActionItem]) -> Vec<&'static str> {
    list.iter().map(|a| a.label).collect()
}

#[test]
fn tracked_children_are_indented_under_their_root() {
    let rows = tracked_rows(&[tree(10, Some(ProcessState::Running))], "", false);
    assert_eq!(keys(&rows), ["10", "11"]);
    assert!(!rows[0].indent && rows[1].indent);
    assert!(!rows[0].problem);
    let out = {
        let s = store(vec![tree(10, Some(ProcessState::Running))], vec![]);
        screen(&mut page(), &s, 80, 12)
    };
    assert!(out.contains("proc10") && out.contains("proc11"), "{out}");
}

#[test]
fn exited_root_stays_as_an_exited_row_with_its_pid() {
    let rows = tracked_rows(&[tree(10, None)], "", false);
    assert_eq!(keys(&rows), ["10", "11"]);
    assert!(rows[0].problem && rows[0].cells.iter().any(|c| c == "(exited)"));
    assert!(rows[0].cells.iter().any(|c| c == "10"));
    // A gone root that still has a name says so without color in the narrow list.
    let rows = tracked_rows(&[tree(20, Some(ProcessState::Gone))], "", false);
    assert!(rows[0].cells[0].contains("(gone)"), "{:?}", rows[0].cells);
    let rows = tracked_rows(&[tree(20, Some(ProcessState::Gone))], "", true);
    assert!(rows[0].cells.iter().any(|c| c == "gone"));
}

#[test]
fn gone_root_sorts_first_with_its_children() {
    let trees = [
        tree(1, Some(ProcessState::Running)),
        tree(10, Some(ProcessState::Gone)),
        tree(20, None),
    ];
    let rows = tracked_rows(&trees, "", false);
    assert_eq!(keys(&rows), ["10", "11", "20", "21", "1", "2"]);
    assert_eq!(
        rows.iter().map(|r| r.problem).collect::<Vec<_>>(),
        [true, false, true, false, false, false]
    );
}

#[test]
fn a_pid_in_two_trees_shows_once_and_acts_on_that_process() {
    // 2 is the child of tree 1 and the root of tree 2.
    let trees = [
        tree(1, Some(ProcessState::Running)),
        tree(2, Some(ProcessState::Running)),
    ];
    let rows = tracked_rows(&trees, "", false);
    assert_eq!(keys(&rows), ["1", "2", "3"]);
    let s = store(trees.to_vec(), vec![]);
    let mut p = page();
    p.processes.select("2");
    for code in [KeyCode::Down, KeyCode::Down, KeyCode::Down, KeyCode::Up] {
        press(&mut p, &s, code);
    }
    assert_eq!(p.processes.selected.as_deref(), Some("2"));
    press(&mut p, &s, KeyCode::Enter);
    let out = press(&mut p, &s, KeyCode::Char('u'));
    assert!(matches!(out, Outcome::Run(Action::Untrack { pid: 2 })));
}

#[test]
fn t_switches_view_only_when_both_exist() {
    let s = store(vec![tree(10, Some(ProcessState::Running))], vec![]);
    let mut p = page();
    assert_eq!(p.view, ProcessView::Tracked);
    let hints = p.hints(&Ctx {
        store: &s,
        can_act: true,
    });
    assert!(hints.contains(&Hint("t", "view")));
    assert!(matches!(
        press(&mut p, &s, KeyCode::Char('t')),
        Outcome::Handled
    ));
    assert_eq!(p.view, ProcessView::Top);
    press(&mut p, &s, KeyCode::Char('t'));
    assert_eq!(p.view, ProcessView::Tracked);

    // Only Top: no tracking configured and none can be added.
    let mut s = store_with(crate::test_fixtures::info_all_on());
    s.info.pid.clear();
    s.info.allow_process_commands = false;
    let mut p = page();
    assert!(matches!(
        press(&mut p, &s, KeyCode::Char('t')),
        Outcome::Ignored
    ));
    screen(&mut p, &s, 80, 12);
    assert_eq!(p.view, ProcessView::Top);
    let hints = p.hints(&Ctx {
        store: &s,
        can_act: true,
    });
    assert!(!hints.contains(&Hint("t", "view")));

    // Only Tracked.
    let mut s = store_with(crate::test_fixtures::info_all_on());
    s.info.top_processes = false;
    let mut p = page();
    assert!(matches!(
        press(&mut p, &s, KeyCode::Char('t')),
        Outcome::Ignored
    ));
    assert_eq!(p.view, ProcessView::Tracked);
}

#[test]
fn the_switcher_shows_only_when_both_views_exist() {
    let s = store(vec![tree(10, Some(ProcessState::Running))], vec![]);
    let mut p = page();
    let out = screen(&mut p, &s, 120, 12);
    assert!(out.contains("[Tracked]") && out.contains("Top"), "{out}");
    p.view = ProcessView::Top;
    let out = screen(&mut p, &s, 120, 12);
    assert!(out.contains("[Top]") && out.contains("Tracked"), "{out}");

    let mut only_top = store(vec![], vec![]);
    only_top.info.pid.clear();
    only_top.info.allow_process_commands = false;
    let out = screen(&mut page(), &only_top, 120, 12);
    assert!(!out.contains("[Top]"), "{out}");

    let mut only_tracked = store(vec![], vec![]);
    only_tracked.info.top_processes = false;
    let out = screen(&mut page(), &only_tracked, 120, 12);
    assert!(!out.contains("[Tracked]"), "{out}");
}

#[test]
fn clicking_the_switcher_changes_view_and_closes_the_open_item() {
    let s = store(vec![tree(10, Some(ProcessState::Running))], vec![]);
    let mut p = page();
    p.open = Some("10".to_string());
    p.search = "proc".to_string();
    screen(&mut p, &s, 120, 12);
    let (top, _) = p.view_hits[1];
    let mouse = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: top.x,
        row: top.y,
        modifiers: KeyModifiers::NONE,
    };
    let cx = Ctx {
        store: &s,
        can_act: true,
    };
    assert!(matches!(p.mouse(mouse, &cx), Outcome::Handled));
    assert_eq!(p.view, ProcessView::Top);
    assert_eq!(p.open, None);
    assert!(p.search.is_empty());
    assert!(p.top_on_screen(&s.info));
}

#[test]
fn c_m_d_sort_top_and_update_config() {
    let mut cpu_first = proc(1, "a", ProcessState::Running);
    cpu_first.cpu_usage = 9.0;
    cpu_first.memory_bytes = 1;
    cpu_first.disk_usage = 5;
    let mut mem_first = proc(2, "b", ProcessState::Running);
    mem_first.cpu_usage = 1.0;
    mem_first.memory_bytes = 9;
    mem_first.disk_usage = 1;
    let mut disk_first = proc(3, "c", ProcessState::Running);
    disk_first.cpu_usage = 5.0;
    disk_first.memory_bytes = 5;
    disk_first.disk_usage = 9;
    let top = vec![cpu_first, mem_first, disk_first];
    let s = store(vec![], top);
    let mut p = page();
    press(&mut p, &s, KeyCode::Char('t'));
    for (letter, sort, order) in [
        ('m', ProcessesSortKey::Memory, ["2", "3", "1"]),
        ('d', ProcessesSortKey::Disk, ["3", "1", "2"]),
        ('c', ProcessesSortKey::Cpu, ["1", "3", "2"]),
    ] {
        press(&mut p, &s, KeyCode::Char(letter));
        assert_eq!(p.config().sort, sort);
        let rows = p.rows(
            &Ctx {
                store: &s,
                can_act: true,
            },
            false,
        );
        assert_eq!(keys(&rows), order);
    }
    // The list has no sort keys.
    let mut p = page();
    press(&mut p, &s, KeyCode::Char('m'));
    assert_eq!(p.config().sort, ProcessesSortKey::Cpu);
}

#[test]
fn brackets_change_limit_and_zero_clears_it() {
    let s = store(vec![], vec![proc(1, "a", ProcessState::Running)]);
    let mut p = page();
    press(&mut p, &s, KeyCode::Char('t'));
    assert_eq!(p.config().limit, Some(5));
    let mut step = |c| {
        press(&mut p, &s, KeyCode::Char(c));
        p.config().limit
    };
    assert_eq!(step(']'), Some(15));
    assert_eq!(step('['), Some(10));
    assert_eq!(step('['), Some(10));
    assert_eq!(step('0'), None);
    assert_eq!(step(']'), Some(20));
}

#[test]
fn wanted_top_only_while_top_view_is_open() {
    let mut app = App::new(info_all_on(), Picker::halfblocks());
    let send = |app: &mut App, c: char| {
        app.handle_app_event(AppEvent::Input(Event::Key(key(KeyCode::Char(c)))));
    };
    let wanted = |app: &App| app.wanted.top.load(Ordering::Relaxed);
    assert!(!wanted(&app));
    send(&mut app, '3');
    assert_eq!(app.current, PageId::Workloads);
    assert!(!wanted(&app), "containers kind");
    for _ in 0..2 {
        app.handle_app_event(AppEvent::Input(Event::Key(key(KeyCode::Right))));
    }
    assert!(!wanted(&app), "tracked view");
    send(&mut app, 't');
    assert!(wanted(&app), "top view");
    send(&mut app, '1');
    assert!(!wanted(&app), "other page");
    send(&mut app, '3');
    assert!(wanted(&app));
    app.handle_app_event(AppEvent::Input(Event::Key(key(KeyCode::Left))));
    assert!(!wanted(&app), "other kind");
}

#[test]
fn track_only_on_top_untrack_only_on_tracked() {
    let p = proc(7, "x", ProcessState::Running);
    let top = actions(&p, ProcessView::Top, false);
    let tracked = actions(&p, ProcessView::Tracked, true);
    assert!(top.iter().any(|a| a.key == 'w') && !top.iter().any(|a| a.key == 'u'));
    assert!(tracked.iter().any(|a| a.key == 'u') && !tracked.iter().any(|a| a.key == 'w'));
    assert_eq!(
        top.iter().map(|a| a.key).collect::<String>(),
        "ktiscxw",
        "letters and order"
    );
}

#[test]
fn kill_terminate_and_tree_ask_first_others_do_not() {
    let s = store(vec![tree(10, Some(ProcessState::Running))], vec![]);
    let mut p = page();
    for (c, label, risky) in [
        ('k', "Kill", true),
        ('t', "Terminate", true),
        ('x', "Kill tree", true),
        ('i', "Interrupt", false),
        ('s', "Stop", false),
        ('c', "Continue", false),
        ('u', "Untrack", false),
    ] {
        let mut p2 = page();
        p2.processes.select("10");
        press(&mut p2, &s, KeyCode::Enter);
        match (press(&mut p2, &s, KeyCode::Char(c)), risky) {
            (Outcome::Confirm { title, message, .. }, true) => {
                assert_eq!(title, label);
                assert!(
                    message.contains("proc10") && message.contains("10"),
                    "{message}"
                );
            }
            (Outcome::Run(_), false) => {}
            (other, _) => panic!("{c}: {}", matches!(other, Outcome::Ignored)),
        }
    }
    // Action letters do nothing from the list.
    for c in ['k', 't', 'x', 'i', 's', 'c', 'u', 'w'] {
        let out = press(&mut p, &s, KeyCode::Char(c));
        assert!(
            !matches!(out, Outcome::Run(_) | Outcome::Confirm { .. }),
            "{c}"
        );
    }
}

#[test]
fn signal_results_are_filed_under_their_own_label() {
    let s = store(vec![tree(10, Some(ProcessState::Running))], vec![]);
    let mut p = page();
    p.processes.select("10");
    press(&mut p, &s, KeyCode::Enter);
    press(&mut p, &s, KeyCode::Char('i'));
    // A container's "stop" result is not the process's stop.
    p.note_result(
        "interrupt",
        &Err(RequestError {
            message: "x".into(),
            unauthorized: false,
        }),
    );
    assert!(p.note.is_none());
    p.note_result(
        "interrupt-process",
        &Err(RequestError {
            message: "denied".into(),
            unauthorized: false,
        }),
    );
    assert!(p.note.as_deref().unwrap().contains("denied"));
    press(&mut p, &s, KeyCode::Char('s'));
    assert_eq!(p.pending, [("10".to_string(), "stop-process")]);
}

#[test]
fn detail_has_pid_state_cpu_memory_disk_cwd_cmd_io_and_open_files() {
    let mut p = proc(77, "worker", ProcessState::Running);
    p.cwd = Some("/srv/app".into());
    p.cmdline = vec!["worker".into(), "--fast\nx".into()];
    p.io_stats = Some(IOStats {
        read_bytes: 1024,
        write_bytes: 2048,
        read_chars: 10,
        write_chars: 20,
    });
    p.open_files = vec![FileDescriptorInfo {
        fd: 3,
        target: "/var/log/a.log".into(),
        fd_type: FDType::File,
    }];
    let text: String = detail(&p)
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    for want in [
        "PID      77",
        "running",
        "1.5%",
        "48.0 MB",
        "4.0 KB",
        "/srv/app",
        "worker --fast x",
        "read 1.0 KB",
        "/var/log/a.log",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
}

#[test]
fn pgdn_scrolls_long_open_file_list() {
    let mut p = proc(10, "proc10", ProcessState::Running);
    p.open_files = (0..80)
        .map(|n| FileDescriptorInfo {
            fd: n,
            target: format!("/tmp/file-{n}"),
            fd_type: FDType::File,
        })
        .collect();
    let mut t = tree(10, Some(ProcessState::Running));
    t.root = Some(p);
    let s = store(vec![t], vec![]);
    let mut page = page();
    page.processes.select("10");
    press(&mut page, &s, KeyCode::Enter);
    let first = screen(&mut page, &s, 80, 20);
    assert!(
        first.contains("/tmp/file-0") && !first.contains("/tmp/file-70"),
        "{first}"
    );
    for _ in 0..12 {
        press(&mut page, &s, KeyCode::PageDown);
        screen(&mut page, &s, 80, 20);
    }
    let last = screen(&mut page, &s, 80, 20);
    assert!(
        last.contains("/tmp/file-79") && !last.contains("/tmp/file-0 "),
        "{last}"
    );
}

#[test]
fn exited_placeholder_has_no_actions_except_untrack() {
    let s = store(vec![tree(10, None)], vec![]);
    let mut p = page();
    p.processes.select("10");
    press(&mut p, &s, KeyCode::Enter);
    let ctx = Ctx {
        store: &s,
        can_act: true,
    };
    assert_eq!(labels(&p.actions(&ctx, "10")), ["Untrack"]);
    // Letters of actions that are not there do nothing, and the highlight stays valid.
    press(&mut p, &s, KeyCode::Down);
    press(&mut p, &s, KeyCode::Down);
    assert!(matches!(
        press(&mut p, &s, KeyCode::Char('k')),
        Outcome::Ignored
    ));
    assert!(matches!(
        press(&mut p, &s, KeyCode::Enter),
        Outcome::Run(Action::Untrack { pid: 10 })
    ));
    let out = screen(&mut p, &s, 80, 20);
    assert!(out.contains("(exited)") && out.contains("Untrack"), "{out}");
}

#[test]
fn kill_tree_result_reports_how_many_died() {
    let mut app = App::new(info_all_on(), Picker::halfblocks());
    for (pids, text) in [
        (vec![4, 5, 6], "kill-tree: 3 process(es) killed"),
        (vec![], "kill-tree: 0 process(es) killed"),
    ] {
        app.handle_app_event(AppEvent::CommandResult {
            label: "kill-tree",
            result: Ok(CommandOutcome::KillTree(pids)),
        });
        assert_eq!(app.toast.as_ref().unwrap().text, text);
    }
}

#[test]
fn goto_process_switches_to_tracked_and_lands_on_it() {
    let mut app = App::new(info_all_on(), Picker::halfblocks());
    app.authenticated = true;
    app.store
        .trees
        .set(vec![tree(10, Some(ProcessState::Gone))]);
    app.store.top.set(vec![]);
    app.handle_app_event(AppEvent::Input(Event::Key(key(KeyCode::Enter))));
    assert_eq!(app.current, PageId::Workloads);
    let out = draw(100, 24, |f| app.render(f));
    assert!(out.contains("(exited)") || out.contains("proc10"), "{out}");
    assert!(out.contains("Untrack"), "{out}");

    let s = store(vec![tree(10, Some(ProcessState::Gone))], vec![]);
    let mut p = page();
    p.view = ProcessView::Top;
    p.search = "zzz".into();
    p.focus(&Target::Process(10));
    assert_eq!((p.kind, p.view), (Kind::Processes, ProcessView::Tracked));
    assert!(p.search.is_empty());
    assert_eq!(p.open.as_deref(), Some("10"));
    let out = screen(&mut p, &s, 80, 20);
    assert!(out.contains("proc10") && out.contains("Untrack"), "{out}");
    // A missing target is the gone state and acts on nothing else.
    p.focus(&Target::Process(99));
    let out = screen(&mut p, &s, 80, 20);
    assert!(out.contains("This item is gone"), "{out}");
    assert!(matches!(
        press(&mut p, &s, KeyCode::Char('u')),
        Outcome::Ignored
    ));
}

#[test]
fn failed_request_and_cancelled_confirm_leave_the_list_usable() {
    let s = store(vec![tree(10, Some(ProcessState::Running))], vec![]);
    let mut p = page();
    p.processes.select("10");
    press(&mut p, &s, KeyCode::Enter);
    press(&mut p, &s, KeyCode::Char('k'));
    p.note_result(
        "kill-process",
        &Err(RequestError {
            message: "no".into(),
            unauthorized: false,
        }),
    );
    press(&mut p, &s, KeyCode::Esc);
    assert!(p.open.is_none());
    assert!(matches!(press(&mut p, &s, KeyCode::Down), Outcome::Handled));
    assert_eq!(p.processes.selected.as_deref(), Some("11"));
}

#[test]
fn top_selection_moves_to_the_highlighted_row_when_its_process_leaves() {
    let mut p = page();
    let s = store(vec![], vec![proc(1, "a", ProcessState::Running)]);
    press(&mut p, &s, KeyCode::Char('t'));
    p.top.select("1");
    // Sorting by memory brings in other processes; pid 1 is no longer in the top.
    let s = store(
        vec![],
        vec![
            proc(2, "b", ProcessState::Running),
            proc(3, "c", ProcessState::Running),
        ],
    );
    press(&mut p, &s, KeyCode::Enter);
    assert_eq!(p.top.selected.as_deref(), Some("2"));
    assert_eq!(p.open.as_deref(), Some("2"));
    assert!(!screen(&mut p, &s, 120, 24).contains("This item is gone"));
}

#[test]
fn an_open_top_process_that_leaves_stays_gone_and_never_switches() {
    let mut p = page();
    let s = store(vec![], vec![proc(1, "a", ProcessState::Running)]);
    press(&mut p, &s, KeyCode::Char('t'));
    press(&mut p, &s, KeyCode::Enter);
    let s = store(vec![], vec![proc(2, "b", ProcessState::Running)]);
    press(&mut p, &s, KeyCode::Down);
    assert_eq!(p.open.as_deref(), Some("1"));
    let out = screen(&mut p, &s, 120, 24);
    assert!(out.contains("No longer in the Top list"), "{out}");
    assert!(!out.contains("This item is gone"), "{out}");
}

#[test]
fn a_process_turning_gone_while_interrupt_is_picked_leaves_enter_doing_nothing() {
    let mut p = page();
    let s = store(vec![tree(10, Some(ProcessState::Running))], vec![]);
    p.processes.select("10");
    press(&mut p, &s, KeyCode::Enter);
    // Kill, Terminate, Interrupt.
    for _ in 0..3 {
        press(&mut p, &s, KeyCode::Down);
    }
    assert_eq!(p.action, Some('i'));
    let s = store(vec![tree(10, Some(ProcessState::Gone))], vec![]);
    let out = press(&mut p, &s, KeyCode::Enter);
    assert!(matches!(out, Outcome::Handled), "Enter must not Untrack");
    assert_eq!(p.action, None);
}

#[test]
fn a_gone_process_opened_by_enter_twice_is_not_untracked() {
    let s = store(vec![tree(10, None)], vec![]);
    let mut p = page();
    p.processes.select("10");
    press(&mut p, &s, KeyCode::Enter);
    assert!(matches!(
        press(&mut p, &s, KeyCode::Enter),
        Outcome::Handled
    ));
}

#[test]
fn untrack_is_offered_only_on_tracked_roots() {
    let s = store(vec![tree(10, Some(ProcessState::Running))], vec![]);
    let p = page();
    let ctx = Ctx {
        store: &s,
        can_act: true,
    };
    assert!(labels(&p.actions(&ctx, "10")).contains(&"Untrack"));
    // The fixture's child is pid 11.
    let child = p.actions(&ctx, "11");
    assert!(!child.is_empty());
    assert!(!labels(&child).contains(&"Untrack"));
}

#[test]
fn w_in_tracked_list_tracks_a_typed_pid() {
    let s = store(vec![tree(10, Some(ProcessState::Running))], vec![]);
    let mut p = page();
    press(&mut p, &s, KeyCode::Char('w'));
    assert!(p.typing());
    for c in "12x3".chars() {
        press(&mut p, &s, KeyCode::Char(c));
    }
    assert!(screen(&mut p, &s, 120, 20).contains("Track PID: 123_"));
    let out = press(&mut p, &s, KeyCode::Enter);
    assert!(matches!(out, Outcome::Run(Action::Track { pid: 123 })));
    assert!(!p.typing(), "prompt closes after tracking");

    // An empty PID keeps the prompt open; Esc cancels it.
    press(&mut p, &s, KeyCode::Char('w'));
    assert!(matches!(
        press(&mut p, &s, KeyCode::Enter),
        Outcome::Handled
    ));
    press(&mut p, &s, KeyCode::Esc);
    assert!(!p.typing());
}

#[test]
fn w_does_nothing_when_signed_out() {
    let s = store(vec![tree(10, Some(ProcessState::Running))], vec![]);
    let mut p = page();
    let cx = Ctx {
        store: &s,
        can_act: false,
    };
    p.key(key(KeyCode::Char('w')), &cx);
    assert!(!p.typing());
}
