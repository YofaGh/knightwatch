//! Monitor pacing, alarm thresholds, the refresh mask and the server's own controls.
use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};
use std::sync::PoisonError;

use kw_types::{
    Info,
    resources::{RefreshMask, Thresholds},
};
use kw_utils::conv::usize_to_u16_saturating;

use super::{Ctx, Hint, Outcome, Page};
use crate::{
    actions::Action,
    data::Monitor,
    pollers::PollControl,
    widgets::{feed_notice, mouse_hit, plain, section_heading, theme},
};

const THRESHOLDS: [&str; 4] = ["CPU", "Memory", "Disk", "Battery"];
const MASK: [&str; 6] = ["CPU", "Memory", "Disks", "Network", "Thermals", "GPU"];
const INTERVAL_STEP: u64 = 500;
const INTERVAL_MIN: u64 = 250;
const LABEL_WIDTH: usize = 14;
/// Longest threshold a user can type; the value is at most `100.0`.
const EDIT_CHARS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Monitor(Monitor),
    Threshold(usize),
    Mask(usize),
    Telegram,
    Slack,
    SignInOut,
    Shutdown,
    UpdateSelf,
}

/// Whether the server allows any command, which always needs a token.
fn commands_possible(info: &Info) -> bool {
    Monitor::ALL.into_iter().any(|m| m.commands_allowed(info))
}

/// `/shutdown` always needs the token, like a command, with or without `--enable-auth`.
const fn can_shutdown(ctx: &Ctx) -> bool {
    ctx.can_act
}

/// The rows to show, top to bottom. Monitors that are off are left out, and so
/// are the settings that belong to System when it is off.
pub fn rows(info: &Info) -> Vec<Row> {
    let mut rows: Vec<Row> = Monitor::ALL
        .into_iter()
        .filter(|m| m.enabled(info))
        .map(Row::Monitor)
        .collect();
    if Monitor::System.enabled(info) {
        rows.extend((0..THRESHOLDS.len()).map(Row::Threshold));
        rows.extend((0..MASK.len()).map(Row::Mask));
    }
    rows.push(Row::Telegram);
    rows.push(Row::Slack);
    if info.auth_enabled || info.shutdown_enabled || commands_possible(info) {
        rows.push(Row::SignInOut);
    }
    if info.shutdown_enabled {
        rows.push(Row::Shutdown);
    }
    rows.push(Row::UpdateSelf);
    rows
}

const fn section(row: Row) -> &'static str {
    match row {
        Row::Monitor(_) => "Monitors",
        Row::Threshold(_) => "Alarm thresholds",
        Row::Mask(_) => "Refresh",
        Row::Telegram | Row::Slack | Row::SignInOut | Row::Shutdown => "Server",
        Row::UpdateSelf => "kwtui",
    }
}

const fn threshold(t: &Thresholds, i: usize) -> f32 {
    match i {
        0 => t.cpu_warn,
        1 => t.memory_warn,
        2 => t.disk_warn,
        _ => t.battery_low,
    }
}

const fn set_threshold(t: &mut Thresholds, i: usize, value: f32) {
    match i {
        0 => t.cpu_warn = value,
        1 => t.memory_warn = value,
        2 => t.disk_warn = value,
        _ => t.battery_low = value,
    }
}

const fn mask_flag(m: &mut RefreshMask, i: usize) -> &mut bool {
    match i {
        0 => &mut m.cpu,
        1 => &mut m.memory,
        2 => &mut m.disks,
        3 => &mut m.networks,
        4 => &mut m.temperatures,
        _ => &mut m.gpus,
    }
}

fn control(ctx: &Ctx, monitor: Monitor) -> PollControl {
    *ctx.store
        .controls
        .get(monitor)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// The one rule for changing anything about `monitor`: signed in, and the server allows it.
const fn can_change(ctx: &Ctx, monitor: Monitor) -> bool {
    ctx.can_act && monitor.commands_allowed(&ctx.store.info)
}

fn dim(text: impl Into<String>) -> Span<'static> {
    Span::styled(text.into(), Style::default().fg(theme::TEXT_DIM))
}

#[derive(Default)]
pub struct SettingsPage {
    /// The row the highlight is on; a row that is gone puts it back on the first.
    selected: Option<Row>,
    offset: usize,
    view: usize,
    /// The threshold being typed, with its own text so a server sync can't overwrite it.
    editing: Option<(usize, String)>,
    /// Why the last edit was refused.
    note: Option<String>,
    hits: Vec<(Rect, Row)>,
}

impl SettingsPage {
    fn at(&self, rows: &[Row]) -> usize {
        self.selected
            .and_then(|s| rows.iter().position(|r| *r == s))
            .unwrap_or(0)
    }

    fn current(&self, rows: &[Row]) -> Option<Row> {
        rows.get(self.at(rows)).copied()
    }

    fn move_by(&mut self, forward: bool, step: usize, rows: &[Row]) {
        let at = self.at(rows);
        let to = if forward {
            at.saturating_add(step)
        } else {
            at.saturating_sub(step)
        };
        self.selected = rows.get(to.min(rows.len().saturating_sub(1))).copied();
    }

    fn edit_key(&mut self, key: KeyEvent, ctx: &Ctx) -> Outcome {
        match key.code {
            KeyCode::Enter => return self.commit(ctx),
            KeyCode::Esc => {
                self.editing = None;
                self.note = None;
            }
            KeyCode::Backspace => {
                if let Some((_, buf)) = &mut self.editing {
                    buf.pop();
                }
            }
            KeyCode::Char(c) if plain(key) => {
                if !(c.is_ascii_digit() || c == '.') {
                    self.note = Some("Type digits and . only".to_string());
                } else if let Some((_, buf)) = &mut self.editing
                    && buf.len() < EDIT_CHARS
                {
                    buf.push(c);
                    self.note = None;
                }
            }
            _ => {}
        }
        Outcome::Handled
    }

    /// Sends all four thresholds with the typed one replaced; a refusal keeps the field open.
    fn commit(&mut self, ctx: &Ctx) -> Outcome {
        let Some((i, buf)) = self.editing.clone() else {
            return Outcome::Handled;
        };
        let value = match buf.parse::<f32>() {
            Ok(v) if v.is_finite() && (0.0..=100.0).contains(&v) => v,
            Ok(_) => return self.refuse("Enter a value from 0 to 100"),
            Err(_) => return self.refuse("Not a number"),
        };
        let Some(mut thresholds) = ctx.store.thresholds.value.clone() else {
            return self.refuse("Thresholds have not loaded yet");
        };
        if !can_change(ctx, Monitor::System) {
            return self.refuse(if ctx.can_act {
                "The server doesn't allow changing thresholds"
            } else {
                "Sign in to change thresholds"
            });
        }
        set_threshold(&mut thresholds, i, value);
        self.editing = None;
        self.note = None;
        Outcome::Run(Action::SetThresholds(thresholds))
    }

    fn refuse(&mut self, why: &str) -> Outcome {
        self.note = Some(why.to_string());
        Outcome::Handled
    }

    fn toggle(row: Row, ctx: &Ctx) -> Outcome {
        match row {
            Row::Monitor(m) if can_change(ctx, m) => Outcome::Run(if ctx.store.paused(m) {
                Action::Resume(m)
            } else {
                Action::Pause(m)
            }),
            Row::Mask(i) => Self::toggle_mask(i, ctx),
            _ => Outcome::Ignored,
        }
    }

    fn toggle_mask(i: usize, ctx: &Ctx) -> Outcome {
        let Some(mut mask) = ctx.store.refresh_mask.value.clone() else {
            return Outcome::Ignored;
        };
        if !can_change(ctx, Monitor::System) {
            return Outcome::Ignored;
        }
        let flag = mask_flag(&mut mask, i);
        *flag = !*flag;
        Outcome::Run(Action::SetRefreshMask(mask))
    }

    fn enter(&mut self, row: Row, ctx: &Ctx) -> Outcome {
        match row {
            Row::Threshold(i) if can_change(ctx, Monitor::System) => {
                let Some(t) = &ctx.store.thresholds.value else {
                    return Outcome::Ignored;
                };
                self.editing = Some((i, threshold(t, i).to_string()));
                self.note = None;
                Outcome::Handled
            }
            Row::SignInOut if ctx.can_act => Outcome::Run(Action::Logout),
            Row::SignInOut => Outcome::OpenLogin,
            Row::Shutdown if can_shutdown(ctx) => Outcome::Confirm {
                title: "Shutdown",
                message: "Shut down the server? Monitoring stops until it is started again."
                    .to_string(),
                action: Action::Shutdown,
            },
            Row::UpdateSelf => Outcome::Run(Action::UpdateSelf),
            _ => Outcome::Ignored,
        }
    }

    fn interval(row: Row, up: bool, ctx: &Ctx) -> Outcome {
        let Row::Monitor(m) = row else {
            return Outcome::Ignored;
        };
        if !can_change(ctx, m) {
            return Outcome::Ignored;
        }
        let now = control(ctx, m).interval_ms;
        // At the floor, `-` sends nothing. An interval the server reports off the
        // 500 ms grid just steps by 500 from where it is.
        if !up && now <= INTERVAL_MIN {
            return Outcome::Handled;
        }
        let to = if up {
            now.saturating_add(INTERVAL_STEP)
        } else {
            now.saturating_sub(INTERVAL_STEP).max(INTERVAL_MIN)
        };
        Outcome::Run(Action::SetInterval(m, to))
    }

    fn notes(&self, ctx: &Ctx) -> Vec<Line<'static>> {
        let mut notes = vec![];
        if !ctx.can_act && commands_possible(&ctx.store.info) {
            notes.push(Line::from(Span::styled(
                "Sign in to change settings (Ctrl+L)",
                Style::default().fg(theme::WARNING),
            )));
        }
        if let Some(note) = &self.note {
            notes.push(Line::from(Span::styled(
                note.clone(),
                Style::default().fg(theme::DANGER),
            )));
        }
        notes
    }

    fn row_line(&self, row: Row, ctx: &Ctx) -> Line<'static> {
        let store = ctx.store;
        let marker = if self.selected == Some(row) {
            "▸"
        } else {
            " "
        };
        let label = |text: &str| Span::raw(format!("{marker} {text:<LABEL_WIDTH$}"));
        let state = |on: bool| {
            if on {
                Span::styled("on", Style::default().fg(theme::SUCCESS))
            } else {
                dim("off")
            }
        };
        let mut line = match row {
            Row::Monitor(m) => {
                let c = control(ctx, m);
                let mut spans = vec![
                    label(m.label()),
                    if c.paused {
                        Span::styled("paused", Style::default().fg(theme::WARNING))
                    } else {
                        Span::styled("live  ", Style::default().fg(theme::SUCCESS))
                    },
                    Span::raw(format!("  {} ms", c.interval_ms)),
                ];
                if ctx.can_act && !m.commands_allowed(&store.info) {
                    spans.push(dim("  read-only"));
                }
                spans
            }
            Row::Threshold(i) => {
                let value = match (&self.editing, &store.thresholds.value) {
                    (Some((e, buf)), _) if *e == i => {
                        Span::styled(format!("[{buf}_]"), Style::default().fg(theme::ACCENT))
                    }
                    (_, Some(t)) => Span::raw(format!("{}%", threshold(t, i))),
                    (_, None) => dim("--"),
                };
                vec![label(THRESHOLDS.get(i).copied().unwrap_or("")), value]
            }
            Row::Mask(i) => {
                let on = store
                    .refresh_mask
                    .value
                    .clone()
                    .map(|mut m| *mask_flag(&mut m, i));
                vec![
                    label(MASK.get(i).copied().unwrap_or("")),
                    on.map_or_else(|| dim("--"), state),
                ]
            }
            Row::Telegram => vec![label("Telegram bot"), state(store.info.telegram_bot)],
            Row::Slack => vec![label("Slack bot"), state(store.info.slack_bot)],
            Row::SignInOut => vec![
                label(if ctx.can_act { "Sign out" } else { "Sign in" }),
                dim(if ctx.can_act {
                    "signed in"
                } else {
                    "signed out"
                }),
            ],
            Row::Shutdown => vec![label("Shut down"), dim("asks first")],
            Row::UpdateSelf => {
                let mut spans = vec![label("Update kwtui"), dim(env!("CARGO_PKG_VERSION"))];
                if let Some(latest) = &store.update_available {
                    spans.push(Span::styled(
                        format!(" → {latest} available"),
                        Style::default().fg(theme::ACCENT),
                    ));
                }
                spans
            }
        };
        if self.selected == Some(row) {
            for span in &mut line {
                span.style = span.style.add_modifier(Modifier::BOLD);
            }
        }
        Line::from(line)
    }

    /// What goes under a section's heading, before its first row.
    fn section_lines(name: &str, ctx: &Ctx) -> Vec<Line<'static>> {
        let store = ctx.store;
        let line = |text: &str| Line::from(dim(format!("  {text}")));
        let notices = |waiting: bool, error: Option<Line<'static>>| {
            let mut lines: Vec<_> = error.into_iter().collect();
            if waiting {
                lines.push(line("Waiting for data"));
            }
            lines
        };
        let read_only = ctx.can_act && !Monitor::System.commands_allowed(&store.info);
        let mut lines = match name {
            "Monitors" => {
                let mut lines = vec![
                    line("Pausing stops collection on the server."),
                    line("Alarms and notifications rely on it."),
                ];
                // The rows keep their last values; this says they may be out of date.
                for m in Monitor::ALL.into_iter().filter(|m| m.enabled(&store.info)) {
                    if let Some(notice) = feed_notice(store.poll_status(m), false) {
                        let mut spans = vec![dim(format!("  {}: ", m.label()))];
                        spans.extend(notice.spans);
                        lines.push(Line::from(spans));
                    }
                }
                lines
            }
            "Alarm thresholds" => notices(
                store.thresholds.value.is_none() && store.thresholds.error.is_none(),
                feed_notice(&store.thresholds, false),
            ),
            "Refresh" => notices(
                store.refresh_mask.value.is_none() && store.refresh_mask.error.is_none(),
                feed_notice(&store.refresh_mask, false),
            ),
            _ => vec![],
        };
        if read_only && matches!(name, "Alarm thresholds" | "Refresh") {
            lines.push(line("Read-only: the server doesn't allow system changes."));
        }
        lines
    }

    /// Every line of the list, each with the row a click on it selects.
    fn list(&self, ctx: &Ctx, rows: &[Row], width: usize) -> Vec<(Line<'static>, Option<Row>)> {
        let mut out = vec![];
        let mut current = None;
        for &row in rows {
            let name = section(row);
            if current != Some(name) {
                current = Some(name);
                out.push((section_heading(name, width), None));
                out.extend(
                    Self::section_lines(name, ctx)
                        .into_iter()
                        .map(|l| (l, None)),
                );
            }
            out.push((self.row_line(row, ctx), Some(row)));
        }
        out
    }
}

impl Page for SettingsPage {
    fn key(&mut self, key: KeyEvent, ctx: &Ctx) -> Outcome {
        if self.editing.is_some() {
            return self.edit_key(key, ctx);
        }
        let rows = rows(&ctx.store.info);
        let Some(row) = self.current(&rows) else {
            return Outcome::Ignored;
        };
        if !plain(key) {
            return Outcome::Ignored;
        }
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.move_by(false, 1, &rows),
            KeyCode::Down | KeyCode::Char('j') => self.move_by(true, 1, &rows),
            KeyCode::PageUp => self.move_by(false, self.view.max(1), &rows),
            KeyCode::PageDown => self.move_by(true, self.view.max(1), &rows),
            KeyCode::Char(' ') => return Self::toggle(row, ctx),
            KeyCode::Enter => return self.enter(row, ctx),
            KeyCode::Char('+') => return Self::interval(row, true, ctx),
            KeyCode::Char('-') => return Self::interval(row, false, ctx),
            _ => return Outcome::Ignored,
        }
        Outcome::Handled
    }

    fn mouse(&mut self, mouse: MouseEvent, ctx: &Ctx) -> Outcome {
        if self.editing.is_some() {
            return Outcome::Ignored;
        }
        let rows = rows(&ctx.store.info);
        match mouse.kind {
            MouseEventKind::ScrollUp => self.move_by(false, 1, &rows),
            MouseEventKind::ScrollDown => self.move_by(true, 1, &rows),
            // A click only picks the row: the keyboard makes the change, so a stray
            // or double click can't pause a monitor or flip a setting.
            MouseEventKind::Down(MouseButton::Left) => {
                let Some((_, row)) = self.hits.iter().find(|(r, _)| mouse_hit(mouse, *r)) else {
                    return Outcome::Ignored;
                };
                self.selected = Some(*row);
            }
            _ => return Outcome::Ignored,
        }
        Outcome::Handled
    }

    fn render(&mut self, frame: &mut Frame, area: Rect, ctx: &Ctx) {
        let rows = rows(&ctx.store.info);
        self.selected = self.current(&rows);
        let notes = self.notes(ctx);
        let [notes_area, body] = Layout::vertical([
            Constraint::Length(usize_to_u16_saturating(notes.len())),
            Constraint::Min(0),
        ])
        .areas(area);
        frame.render_widget(Paragraph::new(notes), notes_area);

        let lines = self.list(ctx, &rows, usize::from(body.width));
        let room = usize::from(body.height);
        self.view = room;
        let at = lines.iter().position(|(_, r)| *r == self.selected);
        self.offset = self.offset.min(lines.len().saturating_sub(room));
        if let Some(at) = at {
            if at < self.offset {
                self.offset = at;
            } else if at >= self.offset.saturating_add(room) {
                self.offset = at.saturating_add(1).saturating_sub(room);
            }
        }
        self.hits.clear();
        for (n, (line, row)) in lines.into_iter().skip(self.offset).take(room).enumerate() {
            let rect = Rect::new(
                body.x,
                body.y.saturating_add(usize_to_u16_saturating(n)),
                body.width,
                1,
            );
            if let Some(row) = row {
                self.hits.push((rect, row));
            }
            frame.render_widget(Paragraph::new(line), rect);
        }
    }

    fn hints(&self, ctx: &Ctx) -> Vec<Hint> {
        if self.editing.is_some() {
            return vec![Hint("Enter", "save"), Hint("Esc", "cancel")];
        }
        let rows = rows(&ctx.store.info);
        let Some(row) = self.current(&rows) else {
            return vec![];
        };
        let system = can_change(ctx, Monitor::System);
        match row {
            Row::Monitor(m) if can_change(ctx, m) => vec![
                Hint(
                    "Space",
                    if ctx.store.paused(m) {
                        "resume"
                    } else {
                        "pause"
                    },
                ),
                Hint("+ -", "interval"),
            ],
            Row::Threshold(_) if system && ctx.store.thresholds.value.is_some() => {
                vec![Hint("Enter", "edit")]
            }
            Row::Mask(_) if system && ctx.store.refresh_mask.value.is_some() => {
                vec![Hint("Space", "toggle")]
            }
            Row::SignInOut => vec![Hint(
                "Enter",
                if ctx.can_act { "sign out" } else { "sign in" },
            )],
            Row::Shutdown if can_shutdown(ctx) => vec![Hint("Enter", "shut down")],
            Row::UpdateSelf => vec![Hint("Enter", "update")],
            _ => vec![],
        }
    }

    fn help(&self) -> &'static [Hint] {
        &[
            Hint("↑↓, j k", "Pick a row"),
            Hint("PgUp, PgDn", "Move a page"),
            Hint("Space", "Pause or resume, or switch a refresh item"),
            Hint("+ -", "Change a monitor's interval by 500 ms"),
            Hint(
                "Enter",
                "Edit a threshold, sign in or out, shut down, update kwtui",
            ),
            Hint("Esc", "Cancel a threshold edit"),
        ]
    }

    fn typing(&self) -> bool {
        self.editing.is_some()
    }

    fn leave(&mut self) {
        self.editing = None;
        self.note = None;
    }
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
