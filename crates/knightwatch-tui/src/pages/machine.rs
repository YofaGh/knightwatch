use std::{collections::VecDeque, time::SystemTime};

use crossterm::event::{KeyCode, KeyEvent, MouseEvent, MouseEventKind};
use kw_types::resources::{BatteryState, SystemHealth};
use kw_utils::{conv, format_bytes, format_time};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};

use super::{Ctx, Hint, Outcome, Page};
use crate::{
    attention,
    data::{Monitor, Store},
    widgets::{
        MACHINE_TWO_COLUMN_WIDTH, bar, feed_notice, one_line, percent_color, rule, section_heading,
        theme, threshold_color,
    },
};

const BAR_WIDTH: usize = 12;
const HISTORY_ROWS: usize = 3;
const COLUMN_GAP: u16 = 2;
const LEVELS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
/// How many levels one history row can show.
const LEVELS_PER_ROW: usize = 8;

pub struct Section {
    pub title: &'static str,
    pub lines: Vec<Line<'static>>,
}

#[derive(Default)]
pub struct MachinePage {
    scroll: usize,
    /// Set by the last draw, so keys know how far scrolling can go.
    max_scroll: usize,
    view_height: usize,
}

fn dim(text: impl Into<String>) -> Span<'static> {
    Span::styled(text.into(), Style::default().fg(theme::TEXT_DIM))
}

fn colored(text: impl Into<String>, color: Color) -> Span<'static> {
    Span::styled(text.into(), Style::default().fg(color))
}

/// One row of spans cut to `width`, so a line is always one screen row.
fn fit(spans: Vec<Span<'static>>, width: usize) -> Line<'static> {
    let mut left = width;
    let mut out = vec![];
    for span in spans {
        if left == 0 {
            break;
        }
        let content = one_line(&span.content, left);
        left = left.saturating_sub(content.chars().count());
        out.push(Span::styled(content, span.style));
    }
    Line::from(out)
}

fn plain(text: &str, width: usize) -> Line<'static> {
    fit(vec![Span::raw(text.to_string())], width)
}

/// `warn` is the server threshold for this reading; `None` uses the fixed colours.
fn percent_line(
    label: &str,
    percent: f32,
    warn: Option<f32>,
    detail: &str,
    width: usize,
) -> Line<'static> {
    let p = f64::from(percent);
    let color = warn.map_or_else(|| percent_color(p), |w| threshold_color(p, w));
    fit(
        vec![
            dim(format!("{label:<7}")),
            colored(format!("{p:>5.1}%  "), color),
            colored(bar(p, BAR_WIDTH), color),
            dim(format!("  {detail}")),
        ],
        width,
    )
}

fn opt(text: Option<&str>, width: usize) -> String {
    text.map_or_else(|| "--".to_string(), |t| one_line(t, width))
}

fn celsius(v: Option<f32>) -> String {
    v.map_or_else(|| "--".to_string(), |t| format!("{t:.0}°C"))
}

/// `rows` text rows, top row first, charting the last `width` values (0 to 100)
/// with the newest at the right.
pub fn history_rows(values: &VecDeque<u64>, width: usize, rows: usize) -> Vec<String> {
    let top = conv::usize_to_f64(rows.saturating_mul(LEVELS_PER_ROW));
    let levels: Vec<usize> = values
        .iter()
        .skip(values.len().saturating_sub(width))
        .map(|&v| {
            let p = conv::u64_to_f64_lossy(v.min(100)) / 100.0;
            conv::f64_to_usize_saturating((p * top).round())
        })
        .collect();
    let pad = " ".repeat(width.saturating_sub(levels.len()));
    (0..rows)
        .rev()
        .map(|row| {
            let floor = row.saturating_mul(LEVELS_PER_ROW);
            let cells: String = levels
                .iter()
                .map(|&l| {
                    let fill = l.saturating_sub(floor).min(LEVELS_PER_ROW);
                    // A value of zero still leaves a mark on the bottom row.
                    let fill = if row == 0 { fill.max(1) } else { fill };
                    fill.checked_sub(1)
                        .and_then(|i| LEVELS.get(i))
                        .copied()
                        .unwrap_or(' ')
                })
                .collect();
            format!("{pad}{cells}")
        })
        .collect()
}

fn history_lines(values: &VecDeque<u64>, width: usize, color: Color) -> Vec<Line<'static>> {
    history_rows(values, width, HISTORY_ROWS)
        .into_iter()
        .map(|r| Line::from(colored(r, color)))
        .collect()
}

fn health_span(health: &SystemHealth) -> Span<'static> {
    let color = match health {
        SystemHealth::Healthy => theme::SUCCESS,
        SystemHealth::Warning => theme::WARNING,
        SystemHealth::Critical => theme::DANGER,
        SystemHealth::Unknown => theme::TEXT_MUTED,
    };
    Span::styled(
        health.to_string(),
        Style::default().fg(color).add_modifier(Modifier::BOLD),
    )
}

/// Same wording and duration as the Overview's Needs attention rows.
fn alarm_lines(store: &Store, width: usize) -> Vec<Line<'static>> {
    attention::build(store)
        .rows
        .into_iter()
        .filter(|r| r.kind == "alarm")
        .map(|r| {
            let mut spans = vec![
                Span::raw(format!("{}  ", r.name)),
                colored(r.reason, theme::DANGER),
            ];
            // A clock that ran backwards just shows no duration.
            if let Some(elapsed) = r
                .since
                .and_then(|t| SystemTime::now().duration_since(t).ok())
            {
                spans.push(dim(format!(" for {}", format_time(elapsed.as_secs()))));
            }
            fit(spans, width)
        })
        .collect()
}

/// A section's items, with a rule between them.
fn with_rules(items: impl Iterator<Item = Vec<Line<'static>>>, w: usize) -> Vec<Line<'static>> {
    let mut out = vec![];
    for item in items {
        if !out.is_empty() {
            out.push(rule(w));
        }
        out.extend(item);
    }
    out
}

fn disk_lines(store: &Store, w: usize) -> Vec<Line<'static>> {
    let disks = store.system.value.iter().flat_map(|s| &s.disks);
    let warn = store.thresholds.value.clone().unwrap_or_default().disk_warn;
    with_rules(
        disks.map(|d| {
            vec![
                plain(
                    &format!(
                        "{}  {}  {}",
                        one_line(&d.mount_point, w),
                        one_line(&d.file_system, w),
                        d.kind
                    ),
                    w,
                ),
                percent_line(
                    "",
                    d.used_percent,
                    Some(warn),
                    &format!(
                        "{} of {}",
                        format_bytes(d.used_bytes),
                        format_bytes(d.total_bytes)
                    ),
                    w,
                ),
            ]
        }),
        w,
    )
}

fn network_lines(store: &Store, w: usize) -> Vec<Line<'static>> {
    let nets = store.system.value.iter().flat_map(|s| &s.networks);
    let items = nets.map(|n| {
        let errs = n.rx_errors.saturating_add(n.tx_errors);
        vec![
            plain(&one_line(&n.interface, w), w),
            fit(
                vec![
                    Span::raw(format!(
                        "  ↓ {}/s  ↑ {}/s  total ↓ {} ↑ {}  ",
                        format_bytes(n.rx_bytes_per_sec),
                        format_bytes(n.tx_bytes_per_sec),
                        format_bytes(n.rx_total_bytes),
                        format_bytes(n.tx_total_bytes)
                    )),
                    dim(format!("errors {errs}")),
                ],
                w,
            ),
        ]
    });
    with_rules(items, w)
}

fn gpu_lines(store: &Store, w: usize) -> Vec<Line<'static>> {
    let gpus = store.system.value.iter().flat_map(|s| &s.gpus);
    let items = gpus.map(|g| {
        let mut head = vec![Span::styled(
            one_line(&g.name, w),
            Style::default().add_modifier(Modifier::BOLD),
        )];
        if let Some(u) = g.usage_percent {
            head.push(colored(
                format!("  {} {u:.1}%", bar(f64::from(u), BAR_WIDTH)),
                percent_color(f64::from(u)),
            ));
        }
        let mut detail = vec![];
        if let (Some(used), Some(total)) = (g.vram_used_bytes, g.vram_total_bytes) {
            detail.push(format!(
                "vram {}/{}",
                format_bytes(used),
                format_bytes(total)
            ));
        }
        if let Some(t) = g.temperature_celsius {
            detail.push(format!("{t:.0}°C"));
        }
        if let Some(p) = g.power_draw_watts {
            detail.push(g.power_limit_watts.map_or_else(
                || format!("{p:.0}W"),
                |limit| format!("{p:.0}W / {limit:.0}W"),
            ));
        }
        if !g.fan_speed_percent.is_empty() {
            let fans = g
                .fan_speed_percent
                .iter()
                .map(|f| format!("{f:.0}%"))
                .collect::<Vec<_>>()
                .join(", ");
            detail.push(format!("fans {fans}"));
        }
        let mut rows = vec![fit(head, w)];
        if !detail.is_empty() {
            rows.push(fit(vec![dim(format!("  {}", detail.join("  ·  ")))], w));
        }
        rows
    });
    with_rules(items, w)
}

fn thermal_lines(store: &Store, w: usize) -> Vec<Line<'static>> {
    let temps = store.system.value.iter().flat_map(|s| &s.temperatures);
    temps
        .map(|t| {
            // Unknown temperatures show as `--` and are never flagged.
            // A critical of zero or less means the sensor reports none.
            let crit = t.temperature_critical_celsius.filter(|c| *c > 0.0);
            let (color, word) = match (t.temperature_celsius, crit) {
                (Some(temp), Some(crit)) if temp >= crit * 0.9 => (theme::DANGER, " hot"),
                (Some(temp), Some(crit)) if temp >= crit * 0.75 => (theme::WARNING, " warm"),
                (Some(_), _) => (theme::SUCCESS, " ok"),
                _ => (theme::TEXT_DIM, ""),
            };
            fit(
                vec![
                    Span::raw(format!("{}  ", one_line(&t.label, w))),
                    colored(format!("{}{word}", celsius(t.temperature_celsius)), color),
                    dim(format!(
                        "  (max {}  crit {})",
                        celsius(t.temperature_max_celsius),
                        celsius(t.temperature_critical_celsius)
                    )),
                ],
                w,
            )
        })
        .collect()
}

fn battery_line(store: &Store, w: usize) -> Option<Line<'static>> {
    let b = store.system.value.as_ref()?.battery.as_ref()?;
    let (color, word) = if b.charge_percent <= 15.0 {
        (theme::DANGER, "  low")
    } else if b.charge_percent <= 30.0 {
        (theme::WARNING, "")
    } else {
        (theme::SUCCESS, "")
    };
    let extra = match b.state {
        BatteryState::Discharging => b
            .time_to_empty_secs
            .map(|s| format!("  ·  {} remaining", format_time(s))),
        BatteryState::Charging => b
            .time_to_full_secs
            .map(|s| format!("  ·  full in {}", format_time(s))),
        _ => None,
    }
    .unwrap_or_default();
    Some(fit(
        vec![
            colored(format!("{:.0}%", b.charge_percent), color),
            colored(
                format!("  {}", bar(f64::from(b.charge_percent), BAR_WIDTH)),
                color,
            ),
            Span::raw(format!("  {}{word}{extra}", b.state)),
        ],
        w,
    ))
}

/// The page's content as sections of one-row lines, each at most `width` wide.
pub fn sections(store: &Store, width: u16) -> Vec<Section> {
    let w = usize::from(width);
    // before the first sync, the server's defaults
    let warn = store.thresholds.value.clone().unwrap_or_default();
    let mut out = vec![];
    let alarms = alarm_lines(store, w);
    if !alarms.is_empty() {
        out.push(Section {
            title: "Active alarms",
            lines: alarms,
        });
    }
    let Some(snap) = &store.system.value else {
        let text = if store.system.error.is_some() {
            "No data"
        } else {
            "Waiting for data"
        };
        out.push(Section {
            title: "Machine",
            lines: vec![Line::from(dim(text))],
        });
        return out;
    };

    let host = &snap.host;
    out.push(Section {
        title: "Host",
        lines: vec![
            fit(
                vec![dim("Name    "), Span::raw(opt(host.hostname.as_deref(), w))],
                w,
            ),
            fit(
                vec![
                    dim("OS      "),
                    Span::raw(format!(
                        "{}  kernel {}  {}",
                        opt(host.os_name.as_deref(), w),
                        opt(host.kernel_version.as_deref(), w),
                        opt(host.cpu_arch.as_deref(), w)
                    )),
                ],
                w,
            ),
            plain(
                &format!(
                    "Up {}   {} processes",
                    format_time(host.uptime_secs),
                    host.process_count
                ),
                w,
            ),
            fit(vec![dim("Health  "), health_span(&snap.health)], w),
        ],
    });

    let cpu = &snap.cpu;
    let cores = cpu
        .physical_core_count
        .map_or_else(|| "--".to_string(), |n| n.to_string());
    let load = cpu.load_avg.as_ref().map_or_else(
        || "--".to_string(),
        |l| format!("{:.2} {:.2} {:.2}", l.one, l.five, l.fifteen),
    );
    let mut lines = vec![
        percent_line("Usage", cpu.usage_percent, Some(warn.cpu_warn), "", w),
        fit(vec![dim("Model   "), Span::raw(one_line(&cpu.brand, w))], w),
        plain(
            &format!(
                "{} MHz   {cores} physical cores ({} logical)",
                cpu.frequency_mhz,
                cpu.cores.len()
            ),
            w,
        ),
        fit(vec![dim("Load    "), Span::raw(load)], w),
    ];
    lines.extend(history_lines(&store.cpu_history, w, theme::ACCENT));
    out.push(Section {
        title: "CPU",
        lines,
    });

    let mem = &snap.memory;
    let swap_line = if mem.swap_total_bytes > 0 {
        percent_line(
            "Swap",
            mem.swap_used_percent.unwrap_or(0.0),
            None,
            &format!(
                "{} of {}",
                format_bytes(mem.swap_used_bytes),
                format_bytes(mem.swap_total_bytes)
            ),
            w,
        )
    } else {
        fit(vec![dim("Swap    none")], w)
    };
    let mut lines = vec![
        percent_line(
            "RAM",
            mem.used_percent,
            Some(warn.memory_warn),
            &format!(
                "{} of {}",
                format_bytes(mem.used_bytes),
                format_bytes(mem.total_bytes)
            ),
            w,
        ),
        plain(
            &format!(
                "Available {}   free {}",
                format_bytes(mem.available_bytes),
                format_bytes(mem.free_bytes)
            ),
            w,
        ),
        swap_line,
    ];
    lines.extend(history_lines(&store.mem_history, w, theme::ACCENT_ALT));
    out.push(Section {
        title: "Memory",
        lines,
    });

    let rest = [
        ("Disks", disk_lines(store, w)),
        ("Network", network_lines(store, w)),
        ("GPU", gpu_lines(store, w)),
        ("Battery", battery_line(store, w).into_iter().collect()),
        ("Thermals", thermal_lines(store, w)),
    ];
    out.extend(
        rest.into_iter()
            .filter(|(_, lines)| !lines.is_empty())
            .map(|(title, lines)| Section { title, lines }),
    );
    out
}

/// Each section's rows, with its ruled title first and a blank row after.
fn column_lines(sections: &[&Section], width: usize) -> Vec<Line<'static>> {
    sections
        .iter()
        .flat_map(|s| {
            std::iter::once(section_heading(s.title, width))
                .chain(s.lines.iter().cloned())
                .chain(std::iter::once(Line::default()))
        })
        .collect()
}

impl MachinePage {
    fn scroll_to(&mut self, target: usize) {
        self.scroll = target.min(self.max_scroll);
    }
}

impl Page for MachinePage {
    fn key(&mut self, key: KeyEvent, _: &Ctx) -> Outcome {
        let page = self.view_height.saturating_sub(1).max(1);
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.scroll_to(self.scroll.saturating_sub(1)),
            KeyCode::Down | KeyCode::Char('j') => self.scroll_to(self.scroll.saturating_add(1)),
            KeyCode::PageUp => self.scroll_to(self.scroll.saturating_sub(page)),
            KeyCode::PageDown => self.scroll_to(self.scroll.saturating_add(page)),
            KeyCode::Home => self.scroll_to(0),
            KeyCode::End => self.scroll_to(self.max_scroll),
            _ => return Outcome::Ignored,
        }
        Outcome::Handled
    }

    fn mouse(&mut self, mouse: MouseEvent, _: &Ctx) -> Outcome {
        match mouse.kind {
            MouseEventKind::ScrollUp => self.scroll_to(self.scroll.saturating_sub(1)),
            MouseEventKind::ScrollDown => self.scroll_to(self.scroll.saturating_add(1)),
            _ => return Outcome::Ignored,
        }
        Outcome::Handled
    }

    fn render(&mut self, frame: &mut Frame, area: Rect, ctx: &Ctx) {
        let store = ctx.store;
        let notice = feed_notice(&store.system, store.paused(Monitor::System));
        let [notice_area, body] = Layout::vertical([
            Constraint::Length(u16::from(notice.is_some())),
            Constraint::Min(0),
        ])
        .areas(area);
        if let Some(n) = notice {
            frame.render_widget(n, notice_area);
        }
        let two = area.width >= MACHINE_TWO_COLUMN_WIDTH;
        let col_w = if two {
            area.width.saturating_sub(COLUMN_GAP) / 2
        } else {
            area.width
        };
        let all = sections(store, col_w);
        let columns: Vec<Vec<Line<'static>>> = if two {
            let total: usize = all.iter().map(|s| s.lines.len().saturating_add(2)).sum();
            // shortcut: both columns share one scroll offset, so a tall column
            // keeps the short one scrolled too; split them if that gets in the way.
            let mut left = vec![];
            let mut right = vec![];
            let mut used = 0usize;
            for s in &all {
                if used < total.div_ceil(2) {
                    used = used.saturating_add(s.lines.len().saturating_add(2));
                    left.push(s);
                } else {
                    right.push(s);
                }
            }
            let w = usize::from(col_w);
            vec![column_lines(&left, w), column_lines(&right, w)]
        } else {
            let w = usize::from(col_w);
            vec![column_lines(&all.iter().collect::<Vec<_>>(), w)]
        };
        let tallest = columns.iter().map(Vec::len).max().unwrap_or(0);
        self.view_height = usize::from(body.height);
        // The blank row closing the last section is not worth scrolling to.
        self.max_scroll = tallest.saturating_sub(1).saturating_sub(self.view_height);
        self.scroll = self.scroll.min(self.max_scroll);
        if two {
            // Same divider as the side panels, in the gap between the columns.
            let divider = Block::new()
                .borders(Borders::LEFT)
                .border_style(Style::default().fg(theme::TEXT_MUTED));
            let x = body.x.saturating_add(col_w);
            frame.render_widget(divider, Rect::new(x, body.y, 1, body.height));
        }
        let step = col_w.saturating_add(COLUMN_GAP);
        for (lines, x) in columns
            .into_iter()
            .zip((0u16..).map(|i| i.saturating_mul(step)))
        {
            let rect = Rect::new(body.x.saturating_add(x), body.y, col_w, body.height);
            let shown: Vec<Line<'static>> = lines
                .into_iter()
                .skip(self.scroll)
                .take(self.view_height)
                .collect();
            frame.render_widget(Paragraph::new(shown), rect);
        }
    }

    fn hints(&self, _: &Ctx) -> Vec<Hint> {
        if self.max_scroll == 0 {
            vec![]
        } else {
            vec![Hint("↑↓", "scroll"), Hint("PgUp/PgDn", "page")]
        }
    }

    fn help(&self) -> &'static [Hint] {
        &[
            Hint("↑↓, j k", "Scroll"),
            Hint("PgUp, PgDn", "Scroll by a page"),
            Hint("Home, End", "Jump to top or bottom"),
        ]
    }
}

#[cfg(test)]
#[path = "machine_tests.rs"]
mod tests;
