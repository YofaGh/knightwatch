use std::time::SystemTime;

use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use kw_utils::{format_bytes, format_time};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{List, ListItem, ListState, Paragraph, Row, Table},
};

use super::{Ctx, Hint, Outcome, Page};
use crate::{
    attention::{self, Attention},
    data::Monitor,
    widgets::{
        bar, event_row, feed_notice, mouse_hit, section_heading, theme, threshold_color, today_utc,
    },
};

const BAR_WIDTH: usize = 12;
/// Heading plus the four figures.
const FIGURES_HEIGHT: u16 = 5;
/// Heading plus four rows.
const ATTENTION_MIN_HEIGHT: u16 = 5;
const EVENTS_MIN_ROWS: u16 = 5;
/// Page height from which the events list grows past its minimum.
const TALL: u16 = 26;

#[derive(Default)]
pub struct OverviewPage {
    list: ListState,
    list_area: Rect,
}

fn dim(text: impl Into<String>) -> Span<'static> {
    Span::styled(text.into(), Style::default().fg(theme::TEXT_DIM))
}

fn percent_line(label: &str, percent: f32, warn: f32, detail: &str) -> Line<'static> {
    let p = f64::from(percent);
    let color = Style::default().fg(threshold_color(p, warn));
    Line::from(vec![
        dim(format!("{label:<9}")),
        Span::styled(format!("{p:>3.0}%  "), color),
        Span::styled(bar(p, BAR_WIDTH), color),
        dim(format!("  {detail}")),
    ])
}

fn figures(ctx: &Ctx) -> Vec<Line<'static>> {
    let Some(snap) = &ctx.store.system.value else {
        return vec![Line::from(dim("Waiting for data"))];
    };
    // before the first sync, the server's defaults
    let warn = ctx.store.thresholds.value.clone().unwrap_or_default();
    let mem = &snap.memory;
    let fullest = snap
        .disks
        .iter()
        .max_by(|a, b| a.used_percent.total_cmp(&b.used_percent));
    let disk = fullest.map_or_else(
        || Line::from(vec![dim("Disk     "), dim("--")]),
        |d| percent_line("Disk", d.used_percent, warn.disk_warn, &d.mount_point),
    );
    let network = if snap.networks.is_empty() {
        Line::from(vec![dim("Network  "), dim("--")])
    } else {
        let (rx, tx) = snap.networks.iter().fold((0u64, 0u64), |(rx, tx), n| {
            (
                rx.saturating_add(n.rx_bytes_per_sec),
                tx.saturating_add(n.tx_bytes_per_sec),
            )
        });
        Line::from(vec![
            dim("Network  "),
            Span::raw(format!(
                "↓ {}/s   ↑ {}/s",
                format_bytes(rx),
                format_bytes(tx)
            )),
        ])
    };
    vec![
        percent_line("CPU", snap.cpu.usage_percent, warn.cpu_warn, ""),
        percent_line(
            "Memory",
            mem.used_percent,
            warn.memory_warn,
            &format!(
                "{} of {}",
                format_bytes(mem.used_bytes),
                format_bytes(mem.total_bytes)
            ),
        ),
        disk,
        network,
    ]
}

fn attention_items(att: &Attention) -> Vec<ListItem<'static>> {
    let rows = att.rows.iter().map(|r| {
        let mut spans = vec![
            dim(format!("{:<10}", r.kind)),
            Span::raw(format!("{}  ", r.name)),
            Span::styled(r.reason, Style::default().fg(theme::DANGER)),
        ];
        // A clock that ran backwards just shows no duration.
        if let Some(elapsed) = r
            .since
            .and_then(|t| SystemTime::now().duration_since(t).ok())
        {
            spans.push(dim(format!(" for {}", format_time(elapsed.as_secs()))));
        }
        ListItem::new(Line::from(spans))
    });
    let gaps = att.gaps.iter().map(|g| {
        ListItem::new(Span::styled(
            g.message(),
            Style::default().fg(theme::WARNING),
        ))
    });
    rows.chain(gaps).collect()
}

impl OverviewPage {
    fn selected(&self) -> usize {
        self.list.selected().unwrap_or(0)
    }

    fn select(&mut self, index: usize, ctx: &Ctx) {
        let last = attention::build(ctx.store).rows.len().saturating_sub(1);
        self.list.select(Some(index.min(last)));
    }

    fn render_attention(&mut self, frame: &mut Frame, area: Rect, ctx: &Ctx) {
        let [title, body] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
        frame.render_widget(
            section_heading("Needs attention", usize::from(title.width)),
            title,
        );
        let att = attention::build(ctx.store);
        let mut items = attention_items(&att);
        if att.clear {
            items.push(ListItem::new(Span::styled(
                "Nothing needs attention",
                Style::default().fg(theme::SUCCESS),
            )));
        }
        if items.is_empty() {
            // Nothing to list and nothing to say it is fine: no check is enabled.
            items.push(ListItem::new(dim("No monitors are on")));
        }
        // Selection only sits on rows: gaps and the clear message come after them.
        let selected = att
            .rows
            .len()
            .checked_sub(1)
            .map(|last| self.selected().min(last));
        self.list.select(selected);
        self.list_area = body;
        let list = List::new(items)
            .highlight_symbol("▸")
            .highlight_style(Style::default().add_modifier(Modifier::BOLD));
        frame.render_stateful_widget(list, body, &mut self.list);
    }

    fn render_events(frame: &mut Frame, area: Rect, ctx: &Ctx) {
        let feed = &ctx.store.latest_events;
        let notice = feed_notice(feed, false);
        let [title, notice_area, table] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(u16::from(notice.is_some())),
            Constraint::Min(0),
        ])
        .areas(area);
        frame.render_widget(
            section_heading("Latest events", usize::from(title.width)),
            title,
        );
        if let Some(n) = notice {
            frame.render_widget(n, notice_area);
        }
        let Some(events) = &feed.value else {
            frame.render_widget(Paragraph::new(dim("Waiting for data")), table);
            return;
        };
        if events.is_empty() {
            frame.render_widget(Paragraph::new(dim("No events yet")), table);
            return;
        }
        // The table's header takes one row.
        let room = usize::from(table.height.saturating_sub(1));
        let today = today_utc();
        let rows = events
            .iter()
            .take(room)
            .map(|e| Row::new(event_row(e, &today)));
        let header =
            Row::new(["Time (UTC)", "Source", "Event"]).style(Style::default().fg(theme::TEXT_DIM));
        let widths = [
            Constraint::Length(15),
            Constraint::Length(10),
            Constraint::Min(0),
        ];
        frame.render_widget(Table::new(rows, widths).header(header), table);
    }
}

impl Page for OverviewPage {
    fn key(&mut self, key: KeyEvent, ctx: &Ctx) -> Outcome {
        let att = attention::build(ctx.store);
        let Some(last) = att.rows.len().checked_sub(1) else {
            return Outcome::Ignored;
        };
        let at = self.selected().min(last);
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.select(at.saturating_sub(1), ctx),
            KeyCode::Down | KeyCode::Char('j') => self.select(at.saturating_add(1), ctx),
            KeyCode::Enter => {
                return att
                    .rows
                    .into_iter()
                    .nth(at)
                    .map_or(Outcome::Ignored, |r| Outcome::Goto(r.target));
            }
            _ => return Outcome::Ignored,
        }
        Outcome::Handled
    }

    fn mouse(&mut self, mouse: MouseEvent, ctx: &Ctx) -> Outcome {
        let at = self.selected();
        match mouse.kind {
            MouseEventKind::ScrollUp => self.select(at.saturating_sub(1), ctx),
            MouseEventKind::ScrollDown => self.select(at.saturating_add(1), ctx),
            MouseEventKind::Down(MouseButton::Left) if mouse_hit(mouse, self.list_area) => {
                let line = usize::from(mouse.row.saturating_sub(self.list_area.y));
                self.select(self.list.offset().saturating_add(line), ctx);
            }
            _ => return Outcome::Ignored,
        }
        Outcome::Handled
    }

    fn render(&mut self, frame: &mut Frame, area: Rect, ctx: &Ctx) {
        let store = ctx.store;
        let system_on = Monitor::System.enabled(&store.info);
        let notice = system_on
            .then(|| feed_notice(&store.system, store.paused(Monitor::System)))
            .flatten();
        let figures_height = match (system_on, store.system.value.is_some()) {
            (false, _) => 0,
            (true, true) => FIGURES_HEIGHT,
            (true, false) => 2,
        }
        .saturating_add(u16::from(notice.is_some()));
        let rows = EVENTS_MIN_ROWS.saturating_add(area.height.saturating_sub(TALL) / 3);
        // Heading, table header and a possible notice come with the rows.
        let events_height = rows
            .saturating_add(2)
            .saturating_add(u16::from(store.latest_events.error.is_some()))
            .min(
                area.height
                    .saturating_sub(figures_height.saturating_add(ATTENTION_MIN_HEIGHT)),
            );
        let [fig, att, ev] = Layout::vertical([
            Constraint::Length(figures_height),
            Constraint::Min(ATTENTION_MIN_HEIGHT),
            Constraint::Length(events_height),
        ])
        .areas(area);
        if system_on {
            let [title, notice_area, body] = Layout::vertical([
                Constraint::Length(1),
                Constraint::Length(u16::from(notice.is_some())),
                Constraint::Min(0),
            ])
            .areas(fig);
            frame.render_widget(
                section_heading("This machine", usize::from(title.width)),
                title,
            );
            if let Some(n) = notice {
                frame.render_widget(n, notice_area);
            }
            frame.render_widget(Paragraph::new(figures(ctx)), body);
        }
        self.render_attention(frame, att, ctx);
        Self::render_events(frame, ev, ctx);
    }

    fn hints(&self, ctx: &Ctx) -> Vec<Hint> {
        if attention::build(ctx.store).rows.is_empty() {
            vec![]
        } else {
            vec![Hint("↑↓", "move"), Hint("Enter", "open")]
        }
    }

    fn help(&self) -> &'static [Hint] {
        &[
            Hint("↑↓, j k", "Move through Needs attention"),
            Hint("Enter", "Open the item"),
        ]
    }
}

#[cfg(test)]
#[path = "overview_tests.rs"]
mod tests;
