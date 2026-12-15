use ratatui::{
    layout::Constraint,
    style::{Color, Style},
    text::{Line, Span},
};

use kw_types::docker::{ContainerHealth, ContainerSnapshot, ContainerStatus};
use kw_utils::format_bytes;

use crate::{
    actions::{Action, ActionItem, ContainerAction},
    attention::container_problem,
    widgets::{Column, TableRow, bar, one_line, percent_color, theme},
};

const BAR_WIDTH: usize = 10;
/// Longest name, image or status the detail repeats on its own lines.
const TEXT_CHARS: usize = 200;

pub fn columns(wide: bool) -> Vec<Column> {
    let col = |title, width, right| Column {
        title,
        width,
        right,
    };
    let tail = [
        col("CPU", Constraint::Length(7), true),
        col("Memory", Constraint::Length(9), true),
    ];
    let head = if wide {
        vec![
            col("Name", Constraint::Fill(1), false),
            col("Image", Constraint::Fill(1), false),
            col("Status", Constraint::Length(11), false),
            col("Health", Constraint::Length(9), false),
        ]
    } else {
        vec![
            col("Name", Constraint::Fill(1), false),
            col("Status", Constraint::Length(11), false),
        ]
    };
    head.into_iter().chain(tail).collect()
}

fn shown(c: &ContainerSnapshot, needle: &str) -> bool {
    c.name.to_lowercase().contains(needle) || c.image.to_lowercase().contains(needle)
}

/// Whether any container would show, without building rows.
pub fn any_shown(containers: &[ContainerSnapshot], search: &str) -> bool {
    let needle = search.to_lowercase();
    containers.iter().any(|c| shown(c, &needle))
}

/// Matching containers, problems first, otherwise in the server's order.
pub fn rows(containers: &[ContainerSnapshot], search: &str, wide: bool) -> Vec<TableRow> {
    let needle = search.to_lowercase();
    let mut rows: Vec<TableRow> = containers
        .iter()
        .filter(|c| shown(c, &needle))
        .map(|c| {
            let (cpu, mem) = c.stats.as_ref().map_or_else(
                || ("--".to_string(), "--".to_string()),
                |s| {
                    (
                        format!("{:.1}%", s.cpu_percent),
                        format_bytes(s.memory_bytes),
                    )
                },
            );
            let status = c.status.to_string();
            // Without a Health column the reason would show by color alone.
            let narrow_status = if c.health == ContainerHealth::Unhealthy {
                c.health.to_string()
            } else {
                status.clone()
            };
            let cells = if wide {
                vec![
                    c.name.clone(),
                    c.image.clone(),
                    status,
                    c.health.to_string(),
                    cpu,
                    mem,
                ]
            } else {
                vec![c.name.clone(), narrow_status, cpu, mem]
            };
            TableRow {
                key: c.id.clone(),
                cells,
                problem: container_problem(c).is_some(),
                indent: false,
            }
        })
        .collect();
    rows.sort_by_key(|r| !r.problem);
    rows
}

const fn status_color(status: &ContainerStatus) -> Color {
    match status {
        ContainerStatus::Running => theme::SUCCESS,
        ContainerStatus::Paused
        | ContainerStatus::Restarting
        | ContainerStatus::Stopping
        | ContainerStatus::Removing => theme::WARNING,
        ContainerStatus::Created => theme::ACCENT,
        ContainerStatus::Dead => theme::DANGER,
        ContainerStatus::Exited | ContainerStatus::Unknown(_) => theme::TEXT_MUTED,
    }
}

const fn health_color(health: &ContainerHealth) -> Color {
    match health {
        ContainerHealth::Healthy => theme::SUCCESS,
        ContainerHealth::Unhealthy => theme::DANGER,
        ContainerHealth::Starting => theme::WARNING,
        ContainerHealth::None | ContainerHealth::Unknown => theme::TEXT_MUTED,
    }
}

pub(super) fn field(label: &str, mut value: Vec<Span<'static>>) -> Line<'static> {
    value.insert(
        0,
        Span::styled(format!("{label:<9}"), Style::default().fg(theme::TEXT_DIM)),
    );
    Line::from(value)
}

pub(super) fn text(label: &str, value: impl Into<String>) -> Line<'static> {
    field(label, vec![Span::raw(value.into())])
}

pub fn detail(c: &ContainerSnapshot) -> Vec<Line<'static>> {
    let status = c.status.to_string();
    let health = c.health.to_string();
    let mut lines = vec![
        text("Image", one_line(&c.image, TEXT_CHARS)),
        text("ID", one_line(&c.short_id, TEXT_CHARS)),
        field(
            "Status",
            vec![
                Span::styled(
                    one_line(&status, TEXT_CHARS),
                    Style::default().fg(status_color(&c.status)),
                ),
                Span::raw("  "),
                Span::styled(
                    one_line(&health, TEXT_CHARS),
                    Style::default().fg(health_color(&c.health)),
                ),
            ],
        ),
    ];
    let Some(s) = &c.stats else {
        lines.push(Line::styled(
            "No stats available (container not running?)",
            Style::default().fg(theme::TEXT_DIM),
        ));
        return lines;
    };
    let cpu = Style::default().fg(percent_color(s.cpu_percent));
    lines.push(field(
        "CPU",
        vec![
            Span::styled(format!("{:.1}%  ", s.cpu_percent), cpu),
            Span::styled(bar(s.cpu_percent, BAR_WIDTH), cpu),
        ],
    ));
    let used = format_bytes(s.memory_bytes);
    let mem = match s.memory_percent {
        Some(p) if s.memory_limit_bytes > 0 => {
            let p = p * 100.0;
            let color = Style::default().fg(percent_color(p));
            vec![
                Span::styled(format!("{p:.1}%  "), color),
                Span::styled(bar(p, BAR_WIDTH), color),
                Span::raw(format!(
                    "  {used} of {}",
                    format_bytes(s.memory_limit_bytes)
                )),
            ]
        }
        _ => vec![Span::raw(used)],
    };
    lines.push(field("Memory", mem));
    lines.push(text(
        "Network",
        format!(
            "↓ {}  ↑ {}",
            format_bytes(s.net_rx_bytes),
            format_bytes(s.net_tx_bytes)
        ),
    ));
    lines.push(text(
        "Disk I/O",
        format!(
            "read {}  write {}",
            format_bytes(s.block_read_bytes),
            format_bytes(s.block_write_bytes)
        ),
    ));
    lines.push(text("PIDs", s.pid_count.to_string()));
    lines
}

/// The letters and order of the old Docker tab. Stop, kill and restart ask first.
pub fn actions(c: &ContainerSnapshot) -> Vec<ActionItem> {
    [
        ('s', "Stop", true, ContainerAction::Stop),
        ('k', "Kill", true, ContainerAction::Kill),
        ('r', "Restart", true, ContainerAction::Restart),
        ('a', "Start", false, ContainerAction::Start),
        ('p', "Pause", false, ContainerAction::Pause),
        ('u', "Unpause", false, ContainerAction::Unpause),
    ]
    .into_iter()
    .map(|(key, label, risky, kind)| ActionItem {
        key,
        label,
        risky,
        action: Action::Container {
            id: c.id.clone(),
            kind,
        },
    })
    .collect()
}

pub fn summary(containers: &[ContainerSnapshot]) -> Line<'static> {
    let running = containers
        .iter()
        .filter(|c| c.status == ContainerStatus::Running)
        .count();
    let unhealthy = containers
        .iter()
        .filter(|c| c.health == ContainerHealth::Unhealthy)
        .count();
    let stats = containers.iter().filter_map(|c| c.stats.as_ref());
    // An empty float sum is -0.0, which would print as "-0.0%".
    let cpu: f64 = stats.clone().map(|s| s.cpu_percent).sum::<f64>() + 0.0;
    let mem = stats.fold(0u64, |sum, s| sum.saturating_add(s.memory_bytes));
    let color = if unhealthy > 0 {
        theme::DANGER
    } else {
        theme::TEXT_DIM
    };
    Line::from(vec![
        Span::raw(format!(
            "{running}/{} running   cpu {cpu:.1}%   mem {}   ",
            containers.len(),
            format_bytes(mem)
        )),
        Span::styled(format!("{unhealthy} unhealthy"), Style::default().fg(color)),
    ])
}
