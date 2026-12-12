use std::time::Duration;

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Cell, Padding, Paragraph, Row, Table, Wrap},
};

use kw_types::event::{EventSource, StoredEvent};
use kw_utils::conv;

use crate::{actions::ActionItem, data::Feed};

/// Below this width there is no side panel.
pub const SIDE_PANEL_MIN_WIDTH: u16 = 100;
pub const MACHINE_TWO_COLUMN_WIDTH: u16 = 120;
/// Page names get shorter below this width.
pub const SHORT_NAMES_WIDTH: u16 = 72;
pub const MIN_WIDTH: u16 = 50;
pub const MIN_HEIGHT: u16 = 14;
/// Below this height a table gives up the rule under its header, to keep rows.
const RULED_TABLE_MIN_HEIGHT: u16 = 4;

const PAUSED_NOTICE: &str = "Paused, data may be out of date";
/// Longest error text a notice repeats; the frame cuts it further.
const NOTICE_ERROR_CHARS: usize = 200;

/// every part should pull its colors from here instead of hardcoding `Color::Cyan`.
pub mod theme {
    use ratatui::style::Color;

    pub const ACCENT: Color = Color::Cyan;
    pub const ACCENT_ALT: Color = Color::Magenta;
    pub const ACCENT_MUTED: Color = Color::DarkGray;
    pub const DANGER: Color = Color::Red;
    pub const SUCCESS: Color = Color::Green;
    pub const WARNING: Color = Color::Yellow;
    pub const TEXT: Color = Color::White;
    pub const TEXT_DIM: Color = Color::Gray;
    pub const TEXT_MUTED: Color = Color::DarkGray;
}

/// Unicode-block progress bar, e.g. "████░░░░".
pub fn bar(percent: f64, width: usize) -> String {
    let percent = percent.clamp(0.0, 100.0);
    let filled =
        conv::f64_to_usize_saturating(((percent / 100.0) * conv::usize_to_f64(width)).round());
    let filled = filled.min(width);
    format!(
        "{}{}",
        "█".repeat(filled),
        "░".repeat(width.saturating_sub(filled))
    )
}

/// A dim line across `width` columns, to set rows of data apart.
pub fn rule(width: usize) -> Line<'static> {
    Line::styled("─".repeat(width), Style::default().fg(theme::ACCENT_MUTED))
}

/// A section's title, with a rule filling the rest of the row.
pub fn section_heading(title: &str, width: usize) -> Line<'static> {
    let title = one_line(title, width);
    let used = title.chars().count().saturating_add(1);
    Line::from(vec![
        Span::styled(
            title,
            Style::default()
                .fg(theme::ACCENT)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(" {}", "─".repeat(width.saturating_sub(used))),
            Style::default().fg(theme::ACCENT_MUTED),
        ),
    ])
}

/// Fixed red/yellow/green for usage the server has no threshold for (containers, processes, swap, GPU).
pub fn percent_color(p: f64) -> ratatui::style::Color {
    if p >= 90.0 {
        theme::DANGER
    } else if p >= 70.0 {
        theme::WARNING
    } else {
        theme::SUCCESS
    }
}

/// CPU, memory and disk usage as the server's `derive_health` grades it: warning
/// from `warn`, critical from 95 but never before `warn`.
pub fn threshold_color(p: f64, warn: f32) -> ratatui::style::Color {
    let warn = f64::from(warn);
    if p >= warn.max(95.0) {
        theme::DANGER
    } else if p >= warn {
        theme::WARNING
    } else {
        theme::SUCCESS
    }
}

/// A key with no modifier, or Shift, or `AltGr`: Windows reports `AltGr` as Ctrl+Alt, and
/// many layouts need it to type `[` or `]`. Ctrl or Alt alone is a command.
pub const fn plain(key: crossterm::event::KeyEvent) -> bool {
    use crossterm::event::KeyModifiers as M;
    key.modifiers.contains(M::CONTROL) == key.modifiers.contains(M::ALT)
}

/// Whether a mouse event's coordinates fall inside `rect`.
pub const fn mouse_hit(mouse: crossterm::event::MouseEvent, rect: Rect) -> bool {
    mouse.column >= rect.x
        && mouse.column < rect.x.saturating_add(rect.width)
        && mouse.row >= rect.y
        && mouse.row < rect.y.saturating_add(rect.height)
}

/// Fits `text` on one row: control characters such as newlines become spaces,
/// and anything past `max` chars is cut, ending in `…`.
pub fn one_line(text: &str, max: usize) -> String {
    let flat = text.chars().map(|c| if c.is_control() { ' ' } else { c });
    if text.chars().count() <= max {
        return flat.collect();
    }
    flat.take(max.saturating_sub(1))
        .chain((max > 0).then_some('…'))
        .collect()
}

fn ago(elapsed: Duration) -> String {
    match elapsed.as_secs() {
        s @ 0..=59 => format!("{s}s ago"),
        s @ 60..=3_599 => format!("{}m ago", s.checked_div(60).unwrap_or(0)),
        s => format!("{}h ago", s.checked_div(3_600).unwrap_or(0)),
    }
}

/// What a page shows above data it can't vouch for: what failed and when it
/// last worked, and that paused data may be out of date. `None` when all is well.
pub fn feed_notice<T>(feed: &Feed<T>, paused: bool) -> Option<Line<'static>> {
    if let Some(error) = &feed.error {
        // When it last worked goes first: a long error gets cut by the frame.
        let last = feed.last_ok.map_or_else(
            || "never worked".to_string(),
            |t| format!("last worked {}", ago(t.elapsed())),
        );
        let error = one_line(error, NOTICE_ERROR_CHARS);
        let paused = if paused {
            format!("{PAUSED_NOTICE}. ")
        } else {
            String::new()
        };
        return Some(Line::from(Span::styled(
            format!("{paused}Update failed, {last}: {error}"),
            Style::default().fg(theme::DANGER),
        )));
    }
    paused.then(|| {
        Line::from(Span::styled(
            PAUSED_NOTICE,
            Style::default().fg(theme::WARNING),
        ))
    })
}

/// One line of a list. `key` names the item, so the highlight can follow it.
pub struct TableRow {
    pub key: String,
    pub cells: Vec<String>,
    pub problem: bool,
    pub indent: bool,
}

pub struct Column {
    pub title: &'static str,
    pub width: Constraint,
    pub right: bool,
}

/// Which item a list highlights, by key, and where it is scrolled to.
#[derive(Debug, Default)]
pub struct ListState {
    pub selected: Option<String>,
    pub offset: usize,
    /// Rows the last draw had room for, for paging.
    pub view: usize,
    /// Screen area of each row drawn last, for clicks.
    pub hits: Vec<(Rect, String)>,
}

impl ListState {
    /// Where the highlight is now: the first row when its item is gone.
    pub fn resolve(&self, rows: &[TableRow]) -> Option<usize> {
        if rows.is_empty() {
            return None;
        }
        let found = self
            .selected
            .as_ref()
            .and_then(|k| rows.iter().position(|r| &r.key == k));
        Some(found.unwrap_or(0))
    }

    pub fn move_by(&mut self, delta: i32, rows: &[TableRow]) {
        let Some(at) = self.resolve(rows) else {
            return;
        };
        let step = usize::try_from(delta.unsigned_abs()).unwrap_or(0);
        let to = if delta < 0 {
            at.saturating_sub(step)
        } else {
            at.saturating_add(step)
        };
        let last = rows.len().saturating_sub(1);
        self.selected = rows.get(to.min(last)).map(|r| r.key.clone());
    }

    /// Points the selection at the row the highlight is on, so a vanished item
    /// never leaves it naming something else than what is drawn.
    pub fn settle(&mut self, rows: &[TableRow]) {
        if let Some(row) = self.resolve(rows).and_then(|i| rows.get(i)) {
            self.selected = Some(row.key.clone());
        }
    }

    pub fn select(&mut self, key: impl Into<String>) {
        self.selected = Some(key.into());
    }
}

/// Draws a header, a rule and the rows that fit, scrolled so the highlight shows.
pub fn render_table(
    frame: &mut Frame,
    area: Rect,
    columns: &[Column],
    rows: &[TableRow],
    state: &mut ListState,
) {
    let rule_rows = u16::from(area.height >= RULED_TABLE_MIN_HEIGHT);
    let head = rule_rows.saturating_add(1);
    let room = usize::from(area.height.saturating_sub(head));
    state.offset = state.offset.min(rows.len().saturating_sub(room));
    state.view = room;
    let at = state.resolve(rows);
    if let Some(at) = at {
        if at < state.offset {
            state.offset = at;
        } else if at >= state.offset.saturating_add(room) {
            state.offset = at.saturating_add(1).saturating_sub(room);
        }
        // Pin the highlight to its item so a re-sort can't move it to another one.
        if let Some(row) = rows.get(at) {
            state.selected = Some(row.key.clone());
        }
    }
    let align = |text: String, right: bool| {
        let line = Line::from(text);
        Cell::from(if right { line.right_aligned() } else { line })
    };
    let header = Row::new(columns.iter().enumerate().map(|(i, c)| {
        let pad = if i == 0 { " " } else { "" };
        align(format!("{pad}{}", c.title), c.right)
    }))
    .style(Style::default().fg(theme::TEXT_DIM))
    .bottom_margin(rule_rows);
    state.hits.clear();
    let mut body = vec![];
    for (n, (i, row)) in rows
        .iter()
        .enumerate()
        .skip(state.offset)
        .take(room)
        .enumerate()
    {
        let y = area
            .y
            .saturating_add(head)
            .saturating_add(conv::usize_to_u16_saturating(n));
        state
            .hits
            .push((Rect::new(area.x, y, area.width, 1), row.key.clone()));
        let marker = if Some(i) == at { "▸" } else { " " };
        let indent = if row.indent { "  " } else { "" };
        let cells = row.cells.iter().enumerate().map(|(c, text)| {
            let text = one_line(text, NOTICE_ERROR_CHARS);
            let text = if c == 0 {
                format!("{marker}{indent}{text}")
            } else {
                text
            };
            align(text, columns.get(c).is_some_and(|col| col.right))
        });
        let mut style = Style::default();
        if row.problem {
            style = style.fg(theme::DANGER);
        }
        if Some(i) == at {
            style = style.add_modifier(Modifier::BOLD);
        }
        body.push(Row::new(cells).style(style));
    }
    let widths = columns.iter().map(|c| c.width);
    frame.render_widget(Table::new(body, widths).header(header), area);
    if rule_rows > 0 {
        let at = Rect::new(area.x, area.y.saturating_add(1), area.width, 1);
        frame.render_widget(rule(usize::from(area.width)), at);
    }
}

/// Rows kept for the details when the actions and a note need room.
const MIN_DETAIL_ROWS: usize = 2;
const NOTE_MAX_ROWS: usize = 4;

/// What `render_item_panel` drew, for clicks and scrolling.
pub struct PanelView {
    /// Screen area of each action line; empty for one that is not drawn.
    pub actions: Vec<Rect>,
    /// Rows the details can show, and the rows they take when wrapped.
    pub view: u16,
    pub lines: u16,
    /// The scroll actually used, cut to what the details need.
    pub scroll: u16,
}

/// Rows `width` columns of text take at `cols` columns. Words wrap early, so
/// this can come out a row short.
fn wrapped_rows(width: usize, cols: usize) -> usize {
    width.div_ceil(cols.max(1)).max(1)
}

/// An item's details with its actions underneath, beside a divider. The
/// picked action always stays on screen. `note` is `(text, is_error)`.
#[allow(clippy::too_many_arguments)]
pub fn render_item_panel(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    detail: Vec<Line<'_>>,
    actions: &[ActionItem],
    focused: bool,
    selected_action: Option<usize>,
    scroll: u16,
    note: Option<(&str, bool)>,
) -> PanelView {
    let border = if focused {
        theme::ACCENT
    } else {
        theme::TEXT_MUTED
    };
    let block = Block::new()
        .borders(Borders::LEFT)
        .border_style(Style::default().fg(border))
        .padding(Padding::left(1));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let cols = usize::from(inner.width);
    let max_foot = usize::from(inner.height)
        .saturating_sub(MIN_DETAIL_ROWS)
        .max(1)
        .min(usize::from(inner.height));
    let note_text = note.map(|(t, _)| one_line(t, NOTICE_ERROR_CHARS));
    let note_rows = note_text.as_ref().map_or(0, |t| {
        let chars = t.chars().count();
        let rows = wrapped_rows(chars, cols).saturating_add(usize::from(chars > cols));
        rows.min(NOTE_MAX_ROWS)
            .min(max_foot.saturating_sub(usize::from(!actions.is_empty())))
    });
    let free = max_foot.saturating_sub(note_rows);
    let hint = !actions.is_empty() && !focused && free > actions.len();
    let shown = actions.len().min(free.saturating_sub(usize::from(hint)));
    let selected = if focused { selected_action } else { None };
    let at = selected.unwrap_or(0).min(actions.len().saturating_sub(1));
    let start = at.saturating_add(1).saturating_sub(shown);
    let foot = note_rows
        .saturating_add(shown)
        .saturating_add(usize::from(hint));
    let [top, bottom] = Layout::vertical([
        Constraint::Min(0),
        Constraint::Length(conv::usize_to_u16_saturating(foot)),
    ])
    .areas(inner);
    let [title_area, body] =
        Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(top);
    frame.render_widget(
        Line::styled(
            one_line(title, cols),
            Style::default()
                .fg(theme::TEXT)
                .add_modifier(Modifier::BOLD),
        ),
        title_area,
    );
    let lines = conv::usize_to_u16_saturating(
        detail
            .iter()
            .map(|l| wrapped_rows(l.width(), usize::from(body.width)))
            .sum(),
    );
    let scroll = scroll.min(lines.saturating_sub(body.height));
    frame.render_widget(
        Paragraph::new(detail)
            .wrap(Wrap { trim: false })
            .scroll((scroll, 0)),
        body,
    );

    let [note_area, rest] = Layout::vertical([
        Constraint::Length(conv::usize_to_u16_saturating(note_rows)),
        Constraint::Min(0),
    ])
    .areas(bottom);
    if let Some((text, error)) = note_text.as_deref().zip(note.map(|(_, e)| e)) {
        let color = if error { theme::DANGER } else { theme::WARNING };
        frame.render_widget(
            Paragraph::new(text)
                .style(Style::default().fg(color))
                .wrap(Wrap { trim: false }),
            note_area,
        );
    }
    let mut hits = vec![Rect::default(); actions.len()];
    let mut lines_out = vec![];
    for (i, item) in actions.iter().enumerate().skip(start).take(shown) {
        let here = selected == Some(i);
        let style = if here {
            Style::default().add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };
        let y = rest
            .y
            .saturating_add(conv::usize_to_u16_saturating(lines_out.len()));
        if let Some(slot) = hits.get_mut(i) {
            *slot = Rect::new(rest.x, y, rest.width, 1);
        }
        lines_out.push(Line::from(vec![
            Span::raw(if here { "▸" } else { " " }),
            Span::styled(format!("{} ", item.key), Style::default().fg(theme::ACCENT)),
            Span::styled(item.label, style),
        ]));
    }
    if hint {
        lines_out.push(Line::styled(
            "Enter to choose an action",
            Style::default().fg(theme::TEXT_DIM),
        ));
    }
    frame.render_widget(Paragraph::new(lines_out), rest);
    PanelView {
        actions: hits,
        view: body.height,
        lines,
        scroll,
    }
}

/// What the pages call an event source.
pub const fn source_label(source: EventSource) -> &'static str {
    match source {
        EventSource::ScreenCapture => "Screen",
        EventSource::ProcessTracker => "Process",
        EventSource::SystemResources => "System",
        EventSource::Systemd => "Service",
        EventSource::DockerTracker => "Container",
    }
}

/// Today's UTC date as `YYYY-MM-DD`.
pub fn today_utc() -> String {
    let now = crate::utils::iso_utc(std::time::SystemTime::now());
    now.get(..10).unwrap_or_default().to_string()
}

/// `2026-11-04T17:44:18.79+00:00` as `2026-11-04 17:44:18 UTC`. Anything that is
/// not a UTC time in that shape prints as it came.
pub fn utc_time(raw: &str) -> String {
    let shaped = (|| {
        let (date, time, rest) = (raw.get(..10)?, raw.get(11..19)?, raw.get(19..)?);
        let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
        let rest = rest
            .strip_prefix('.')
            .map_or(rest, |f| f.trim_start_matches(|c: char| c.is_ascii_digit()));
        let ok = raw.get(10..11) == Some("T")
            && matches!(rest, "+00:00" | "Z")
            && date
                .chars()
                .enumerate()
                .all(|(i, c)| matches!(i, 4 | 7) == (c == '-'))
            && digits(&time.replace(':', ""))
            && time.matches(':').count() == 2;
        ok.then(|| format!("{date} {time} UTC"))
    })();
    shaped.unwrap_or_else(|| raw.to_string())
}

/// Time, source and name of an event, for list rows. `today` is `YYYY-MM-DD` in UTC: an event
/// from another day gets `MM-DD` in front of its time, so a time can't pass for today's.
pub fn event_row(event: &StoredEvent, today: &str) -> [String; 3] {
    // shortcut: shows UTC because the TUI has no timezone library; add one if people ask.
    let time = event.timestamp.get(11..19).unwrap_or("--");
    let time = match event.timestamp.get(5..10) {
        Some(month_day) if event.timestamp.get(..10) != Some(today) => {
            format!("{month_day} {time}")
        }
        _ => time.to_string(),
    };
    [
        time,
        source_label(event.source).to_string(),
        event.event.clone(),
    ]
}

#[cfg(test)]
#[path = "widgets_tests.rs"]
mod tests;
