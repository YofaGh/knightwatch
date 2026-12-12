use std::{borrow::Cow, collections::HashSet, iter};

use kw_types::process::{
    ProcessSignal, ProcessSnapshot, ProcessState, ProcessTree, ProcessesSortKey,
};
use kw_utils::format_bytes;
use ratatui::{
    layout::Constraint,
    style::{Color, Style},
    text::{Line, Span},
};

use super::containers::{field, text};
use crate::{
    actions::{Action, ActionItem},
    attention::tree_problem,
    widgets::{Column, TableRow, one_line, percent_color, theme},
};

/// Longest name, path or command the detail repeats on its own lines.
const TEXT_CHARS: usize = 200;
const PLACEHOLDER_NAME: &str = "(exited)";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProcessView {
    #[default]
    Tracked,
    Top,
}

pub const fn sort_label(sort: ProcessesSortKey) -> &'static str {
    match sort {
        ProcessesSortKey::Cpu => "cpu",
        ProcessesSortKey::Memory => "memory",
        ProcessesSortKey::Disk => "disk",
    }
}

pub fn columns(wide: bool) -> Vec<Column> {
    let col = |title, width, right| Column {
        title,
        width,
        right,
    };
    let mut columns = vec![
        col("Name", Constraint::Fill(1), false),
        col("PID", Constraint::Length(8), true),
    ];
    if wide {
        columns.push(col("State", Constraint::Length(12), false));
    }
    columns.push(col("CPU", Constraint::Length(7), true));
    columns.push(col("Memory", Constraint::Length(9), true));
    columns
}

/// What a tracked root that has exited, but whose children still report, shows as.
fn exited(pid: u32) -> ProcessSnapshot {
    ProcessSnapshot {
        pid,
        name: PLACEHOLDER_NAME.to_string(),
        state: ProcessState::Gone,
        cpu_usage: 0.0,
        memory_bytes: 0,
        disk_usage: 0,
        cwd: None,
        cmdline: Vec::new(),
        open_files: Vec::new(),
        io_stats: None,
    }
}

struct Entry<'a> {
    process: Cow<'a, ProcessSnapshot>,
    child: bool,
    problem: bool,
}

/// Every row of the Tracked view, in display order: trees with a gone root first,
/// each root followed by its children. A PID shows once, at its first place, so a
/// row's key always names the same process (a process can sit in two tracked trees).
fn entries(trees: &[ProcessTree]) -> Vec<Entry<'_>> {
    let mut order: Vec<&ProcessTree> = trees.iter().collect();
    order.sort_by_key(|t| tree_problem(t).is_none());
    let mut seen = HashSet::new();
    let mut out = vec![];
    for tree in order {
        let problem = tree_problem(tree).is_some();
        let root = tree
            .root
            .as_ref()
            .map_or_else(|| Cow::Owned(exited(tree.root_pid)), Cow::Borrowed);
        let members =
            iter::once((root, false)).chain(tree.children.iter().map(|c| (Cow::Borrowed(c), true)));
        for (process, child) in members {
            if seen.insert(process.pid) {
                out.push(Entry {
                    process,
                    child,
                    problem: problem && !child,
                });
            }
        }
    }
    out
}

/// `needle` is already lowercase.
fn shown(p: &ProcessSnapshot, needle: &str) -> bool {
    needle.is_empty()
        || p.name.to_lowercase().contains(needle)
        || p.pid.to_string().contains(needle)
        || p.cmdline.join(" ").to_lowercase().contains(needle)
}

fn cells(p: &ProcessSnapshot, wide: bool) -> Vec<String> {
    let name = one_line(&p.name, TEXT_CHARS);
    let gone = p.state == ProcessState::Gone;
    let measured = |text: String| if gone { "--".to_string() } else { text };
    let cpu = measured(format!("{:.1}%", p.cpu_usage));
    let memory = measured(format_bytes(p.memory_bytes));
    if wide {
        vec![name, p.pid.to_string(), p.state.to_string(), cpu, memory]
    } else {
        // Without a State column a red row would say why by color alone.
        let name = if gone && p.name != PLACEHOLDER_NAME {
            format!("{name} (gone)")
        } else {
            name
        };
        vec![name, p.pid.to_string(), cpu, memory]
    }
}

/// Tracked trees: a root and its children indented below it.
pub fn tracked_rows(trees: &[ProcessTree], search: &str, wide: bool) -> Vec<TableRow> {
    let needle = search.to_lowercase();
    entries(trees)
        .into_iter()
        .filter(|e| shown(&e.process, &needle))
        .map(|e| TableRow {
            key: e.process.pid.to_string(),
            cells: cells(&e.process, wide),
            problem: e.problem,
            indent: e.child,
        })
        .collect()
}

fn sorted(processes: &[ProcessSnapshot], sort: ProcessesSortKey) -> Vec<&ProcessSnapshot> {
    let mut list: Vec<&ProcessSnapshot> = processes.iter().collect();
    match sort {
        ProcessesSortKey::Cpu => list.sort_by(|a, b| b.cpu_usage.total_cmp(&a.cpu_usage)),
        ProcessesSortKey::Memory => list.sort_by_key(|p| std::cmp::Reverse(p.memory_bytes)),
        ProcessesSortKey::Disk => list.sort_by_key(|p| std::cmp::Reverse(p.disk_usage)),
    }
    list
}

/// The busiest processes by `sort`, so a new sort shows at once.
pub fn top_rows(
    processes: &[ProcessSnapshot],
    search: &str,
    sort: ProcessesSortKey,
    wide: bool,
) -> Vec<TableRow> {
    let needle = search.to_lowercase();
    let mut seen = HashSet::new();
    sorted(processes, sort)
        .into_iter()
        .filter(|p| shown(p, &needle) && seen.insert(p.pid))
        .map(|p| TableRow {
            key: p.pid.to_string(),
            cells: cells(p, wide),
            problem: false,
            indent: false,
        })
        .collect()
}

/// The process a Tracked row key names, as the rows show it.
pub fn find_tracked<'a>(trees: &'a [ProcessTree], key: &str) -> Option<Cow<'a, ProcessSnapshot>> {
    entries(trees)
        .into_iter()
        .find(|e| e.process.pid.to_string() == key)
        .map(|e| e.process)
}

pub fn find_top<'a>(processes: &'a [ProcessSnapshot], key: &str) -> Option<&'a ProcessSnapshot> {
    processes.iter().find(|p| p.pid.to_string() == key)
}

pub fn tracked_summary(trees: &[ProcessTree]) -> Line<'static> {
    let gone = trees.iter().filter(|t| tree_problem(t).is_some()).count();
    let live = entries(trees)
        .iter()
        .filter(|e| e.process.state != ProcessState::Gone)
        .count();
    let color = if gone > 0 {
        theme::DANGER
    } else {
        theme::TEXT_DIM
    };
    Line::from(vec![
        Span::raw(format!(
            "Tracked   {} trees   {live} running   ",
            trees.len()
        )),
        Span::styled(format!("{gone} gone"), Style::default().fg(color)),
    ])
}

pub fn top_summary(count: usize, sort: ProcessesSortKey, limit: Option<usize>) -> Line<'static> {
    let limit = limit.map_or_else(|| "all".to_string(), |n| n.to_string());
    Line::from(format!(
        "Top   {count} processes   sorted by {}   limit {limit}",
        sort_label(sort)
    ))
}

const fn state_color(state: &ProcessState) -> Color {
    match state {
        ProcessState::Running => theme::SUCCESS,
        ProcessState::Sleeping => theme::TEXT_MUTED,
        ProcessState::Other(_) => theme::WARNING,
        ProcessState::Gone => theme::DANGER,
    }
}

pub fn detail(p: &ProcessSnapshot) -> Vec<Line<'static>> {
    let gone = p.state == ProcessState::Gone;
    let measured = |value: String| if gone { "--".to_string() } else { value };
    let cpu = Style::default().fg(percent_color(f64::from(p.cpu_usage)));
    let mut lines = vec![
        text("PID", p.pid.to_string()),
        field(
            "State",
            vec![Span::styled(
                one_line(&p.state.to_string(), TEXT_CHARS),
                Style::default().fg(state_color(&p.state)),
            )],
        ),
        field(
            "CPU",
            vec![Span::styled(measured(format!("{:.1}%", p.cpu_usage)), cpu)],
        ),
        text("Memory", measured(format_bytes(p.memory_bytes))),
        text("Disk", measured(format_bytes(p.disk_usage))),
        text(
            "Cwd",
            p.cwd
                .as_deref()
                .map_or_else(|| "--".to_string(), |c| one_line(c, TEXT_CHARS)),
        ),
        text(
            "Cmd",
            if p.cmdline.is_empty() {
                "--".to_string()
            } else {
                one_line(&p.cmdline.join(" "), TEXT_CHARS)
            },
        ),
        text(
            "I/O",
            p.io_stats.as_ref().map_or_else(
                || "--".to_string(),
                |io| {
                    format!(
                        "read {} ({} chars)  write {} ({} chars)",
                        format_bytes(io.read_bytes),
                        format_bytes(io.read_chars),
                        format_bytes(io.write_bytes),
                        format_bytes(io.write_chars)
                    )
                },
            ),
        ),
    ];
    let dim = Style::default().fg(theme::TEXT_DIM);
    if p.open_files.is_empty() {
        lines.push(Line::styled("No open files reported", dim));
    } else {
        lines.push(Line::styled(
            format!("Open files ({})", p.open_files.len()),
            dim,
        ));
        lines.extend(p.open_files.iter().map(|f| {
            Line::styled(
                format!(
                    "{:<4} {:<7} {}",
                    f.fd,
                    f.fd_type,
                    one_line(&f.target, TEXT_CHARS)
                ),
                dim,
            )
        }));
    }
    lines
}

/// An exited process can't be signalled, so it only offers `Untrack` (on a tracked root). Kill,
/// terminate and kill tree ask first.
pub fn actions(p: &ProcessSnapshot, view: ProcessView, tracked_root: bool) -> Vec<ActionItem> {
    let pid = p.pid;
    let item = |key, label, risky, action| ActionItem {
        key,
        label,
        risky,
        action,
    };
    let signal = |key, label, risky, signal: ProcessSignal| {
        item(key, label, risky, Action::Signal { pid, signal })
    };
    let mut list = vec![];
    let gone = p.state == ProcessState::Gone;
    if !gone {
        list.extend([
            signal('k', "Kill", true, ProcessSignal::Kill),
            signal('t', "Terminate", true, ProcessSignal::Term),
            signal('i', "Interrupt", false, ProcessSignal::Interrupt),
            signal('s', "Stop", false, ProcessSignal::Stop),
            signal('c', "Continue", false, ProcessSignal::Continue),
            item('x', "Kill tree", true, Action::KillTree { pid }),
        ]);
    }
    match view {
        ProcessView::Top if !gone => list.push(item('w', "Track", false, Action::Track { pid })),
        // A child row isn't a tracked root: the server would answer ok and do nothing.
        ProcessView::Tracked if tracked_root => {
            list.push(item('u', "Untrack", false, Action::Untrack { pid }));
        }
        ProcessView::Tracked | ProcessView::Top => {}
    }
    list
}

#[cfg(test)]
#[path = "processes_tests.rs"]
mod tests;
