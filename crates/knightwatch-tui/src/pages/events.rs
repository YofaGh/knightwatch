//! Events: the server's history, newest first, with older pages loaded as you
//! scroll. Browse only.
use std::{
    collections::{HashSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    sync::{Arc, Mutex, PoisonError},
};

use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use kw_types::event::{EventSource, StoredEvent};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Style,
    text::{Line, Span},
    widgets::Paragraph,
};

use super::{Ctx, Hint, Outcome, Page};
use crate::{
    actions::Action,
    pollers::{EVENTS_PAGE_SIZE, EventsQuery, EventsRange, events_since},
    widgets::{
        Column, ListState, SIDE_PANEL_MIN_WIDTH, TableRow, event_row, feed_notice, mouse_hit,
        one_line, plain, render_item_panel, render_table, source_label, theme, today_utc,
    },
};

/// The most events the page keeps loading, as the dashboard does.
const EVENTS_CAP: usize = 5000;
const SEARCH_CHARS: usize = 60;
/// Detail text past these is cut, so one huge event can't stall a draw.
const DETAIL_LINES: usize = 2000;
const DETAIL_LINE_CHARS: usize = 1000;

/// `←` and `→` walk this, from all sources to each one.
const SOURCES: [Option<EventSource>; 6] = [
    None,
    Some(EventSource::ScreenCapture),
    Some(EventSource::ProcessTracker),
    Some(EventSource::SystemResources),
    Some(EventSource::Systemd),
    Some(EventSource::DockerTracker),
];

/// What the page keeps beside each event so it never has to rebuild it.
struct Meta {
    /// Hash of name, timestamp and data text: the event's identity, and its row key.
    id: u64,
    /// Lowercased name and data text, for search.
    // shortcut: keeps a second copy of every event's data text; build it per search if memory matters.
    hay: String,
}

impl Meta {
    fn matches(&self, needle: &str) -> bool {
        needle.is_empty() || self.hay.contains(needle)
    }
}

fn identify(event: &StoredEvent) -> Meta {
    let data = event.data.to_string();
    let mut hasher = DefaultHasher::new();
    (&event.event, &event.timestamp, &data).hash(&mut hasher);
    Meta {
        id: hasher.finish(),
        hay: format!("{} {data}", event.event).to_lowercase(),
    }
}

fn row_key(id: u64) -> String {
    format!("{id:016x}")
}

/// The events held, newest first. `events` and `meta` always have the same length.
#[derive(Default)]
pub struct EventList {
    pub events: Vec<StoredEvent>,
    pub has_more: bool,
    meta: Vec<Meta>,
    seen: HashSet<u64>,
}

impl EventList {
    fn clear(&mut self) {
        *self = Self::default();
    }

    /// The incoming events not held yet, and not repeated inside the batch.
    fn fresh(&self, incoming: impl IntoIterator<Item = StoredEvent>) -> Vec<(StoredEvent, Meta)> {
        let mut batch = HashSet::new();
        incoming
            .into_iter()
            .filter_map(|event| {
                let meta = identify(&event);
                (!self.seen.contains(&meta.id) && batch.insert(meta.id)).then_some((event, meta))
            })
            .collect()
    }

    fn add(&mut self, fresh: Vec<(StoredEvent, Meta)>, front: bool) {
        self.seen.extend(fresh.iter().map(|(_, m)| m.id));
        let (events, meta): (Vec<_>, Vec<_>) = fresh.into_iter().unzip();
        if front {
            self.events.splice(0..0, events);
            self.meta.splice(0..0, meta);
        } else {
            self.events.extend(events);
            self.meta.extend(meta);
        }
    }

    /// Starts over from a first page, newest first.
    pub fn replace_first_page(&mut self, page: Vec<StoredEvent>) {
        self.clear();
        self.has_more = page.len() >= EVENTS_PAGE_SIZE;
        let fresh = self.fresh(page);
        self.add(fresh, false);
    }

    /// Puts events not held yet at the top. Older pages already loaded stay.
    pub fn merge_newest(&mut self, page: Vec<StoredEvent>) {
        let fresh = self.fresh(page);
        self.add(fresh, true);
    }

    /// Adds a page asked for with `until`, newest first like every page here
    /// and with the cursor's ties included.
    pub fn append_older(&mut self, page: Vec<StoredEvent>) {
        let fresh = self.fresh(page);
        // Nothing new past the cursor: done, or every event there is a tie already held.
        let more = fresh.len() >= EVENTS_PAGE_SIZE;
        let room = EVENTS_CAP.saturating_sub(self.events.len());
        let take = fresh
            .into_iter()
            .take(EVENTS_PAGE_SIZE.min(room))
            .collect::<Vec<_>>();
        self.add(take, false);
        self.has_more = more && self.events.len() < EVENTS_CAP;
    }

    /// Whether any of the page is already held.
    fn overlaps(&self, page: &[StoredEvent]) -> bool {
        page.iter().any(|e| self.seen.contains(&identify(e).id))
    }

    /// The oldest event's time: where the next older page starts.
    pub fn cursor(&self) -> Option<&str> {
        self.events.last().map(|e| e.timestamp.as_str())
    }
}

fn id_of(key: &str) -> Option<u64> {
    u64::from_str_radix(key, 16).ok()
}

fn dim(text: impl Into<String>) -> Span<'static> {
    Span::styled(text.into(), Style::default().fg(theme::TEXT_DIM))
}

/// Ranges this long span days, so a time alone would look like it ran backwards.
const fn dated(range: EventsRange) -> bool {
    matches!(range, EventsRange::Week | EventsRange::Month)
}

fn columns() -> Vec<Column> {
    vec![
        Column {
            title: "Time (UTC)",
            width: Constraint::Length(15),
            right: false,
        },
        Column {
            title: "Source",
            width: Constraint::Length(11),
            right: false,
        },
        Column {
            title: "Event",
            width: Constraint::Min(10),
            right: false,
        },
    ]
}

fn detail(event: &StoredEvent) -> Vec<String> {
    let mut lines = vec![
        format!("Time    {}", one_line(&event.timestamp, DETAIL_LINE_CHARS)),
        format!("Source  {}", source_label(event.source)),
        String::new(),
    ];
    let pretty = serde_json::to_string_pretty(&event.data).unwrap_or_default();
    lines.extend(
        pretty
            .lines()
            .take(DETAIL_LINES)
            .map(|l| one_line(l, DETAIL_LINE_CHARS)),
    );
    let more = pretty.lines().count().saturating_sub(DETAIL_LINES);
    if more > 0 {
        lines.push(format!("{more} more lines not shown"));
    }
    lines
}

pub struct EventsPage {
    list: EventList,
    /// Shared with the poller: a change here bumps `generation`, which tells
    /// the poller's answers for the old filter apart.
    query: Arc<Mutex<EventsQuery>>,
    generation: u64,
    source: Option<EventSource>,
    range: EventsRange,
    /// The first page for this generation has not arrived.
    loading: bool,
    older_pending: bool,
    /// The pending older answer is for a list that was replaced: ignore it.
    drop_older: bool,
    older_error: Option<String>,
    /// Where this generation's first page started, so older pages stay inside it.
    since: Option<String>,
    search: String,
    searching: bool,
    state: ListState,
    /// Identity of the event moved into. Drawing decides whether that is the
    /// side panel or the whole page, so a resize keeps it open.
    open: Option<u64>,
    scroll: u16,
    detail_view: u16,
    detail_lines: u16,
    /// Details of the event last drawn; building them is the slow part.
    detail: Option<(u64, Vec<String>)>,
}

impl EventsPage {
    pub fn new(query: Arc<Mutex<EventsQuery>>) -> Self {
        let (generation, source, range) = {
            let q = query.lock().unwrap_or_else(PoisonError::into_inner);
            (q.generation, q.source, q.range)
        };
        Self {
            list: EventList::default(),
            query,
            generation,
            source,
            range,
            loading: true,
            older_pending: false,
            drop_older: false,
            older_error: None,
            since: None,
            search: String::new(),
            searching: false,
            state: ListState::default(),
            open: None,
            scroll: 0,
            detail_view: 0,
            detail_lines: 0,
            detail: None,
        }
    }

    /// A page from the poller or from a change. The first one after a change
    /// replaces the list. Later ones add what is new, unless they share nothing
    /// with the list (back from another page, or a burst bigger than a page),
    /// where merging would hide events between the two.
    pub fn on_page(&mut self, generation: u64, events: Vec<StoredEvent>) {
        if generation != self.generation {
            return;
        }
        if self.loading {
            self.loading = false;
            self.list.replace_first_page(events);
            self.since.get_or_insert_with(|| events_since(self.range));
        } else if !self.list.events.is_empty() && !events.is_empty() && !self.list.overlaps(&events)
        {
            self.list.replace_first_page(events);
            self.since = Some(events_since(self.range));
            self.state.offset = 0;
            self.older_error = None;
            // An older page asked for the old list's end would land in the wrong place.
            self.drop_older = self.older_pending;
        } else {
            let before = self.list.events.len();
            self.list.merge_newest(events);
            if self.state.offset > 0 {
                let added = self.list.events.len().saturating_sub(before);
                let needle = self.search.to_lowercase();
                let shown = self
                    .list
                    .meta
                    .iter()
                    .take(added)
                    .filter(|m| m.matches(&needle))
                    .count();
                // Keeps what the user is looking at where it is.
                self.state.offset = self.state.offset.saturating_add(shown);
            }
        }
    }

    pub fn on_older(&mut self, generation: u64, result: Result<Vec<StoredEvent>, String>) {
        if generation != self.generation {
            return;
        }
        self.older_pending = false;
        if std::mem::take(&mut self.drop_older) {
            return;
        }
        match result {
            Ok(page) => self.list.append_older(page),
            Err(message) => {
                self.older_error = Some(message);
                self.list.has_more = false;
            }
        }
    }

    /// Starts over for a new filter, and asks for its first page at once.
    fn change(&mut self, edit: impl FnOnce(&mut EventsQuery)) -> Outcome {
        {
            let mut q = self.query.lock().unwrap_or_else(PoisonError::into_inner);
            edit(&mut q);
            q.generation = q.generation.saturating_add(1);
            self.generation = q.generation;
            self.source = q.source;
            self.range = q.range;
        }
        self.list.clear();
        self.loading = true;
        self.older_pending = false;
        self.drop_older = false;
        self.older_error = None;
        self.open = None;
        self.scroll = 0;
        self.state = ListState::default();
        let since = events_since(self.range);
        self.since = Some(since.clone());
        Outcome::Run(Action::LoadEventsPage {
            generation: self.generation,
            source: self.source,
            since,
        })
    }

    fn switch_source(&mut self, forward: bool) -> Outcome {
        let at = SOURCES.iter().position(|s| *s == self.source).unwrap_or(0);
        let to = if forward {
            at.saturating_add(1)
        } else {
            at.saturating_sub(1)
        };
        match SOURCES.get(to) {
            Some(source) if to != at => {
                let source = *source;
                self.change(|q| q.source = source)
            }
            _ => Outcome::Ignored,
        }
    }

    /// Asks for the next older page, unless one is coming, there is none or the cap is hit.
    fn want_older(&mut self) -> Option<Action> {
        if self.loading || self.older_pending || !self.list.has_more {
            return None;
        }
        if self.list.events.len() >= EVENTS_CAP {
            self.list.has_more = false;
            return None;
        }
        let until = self.list.cursor()?.to_string();
        let since = self.since.clone()?;
        self.older_pending = true;
        self.older_error = None;
        Some(Action::LoadOlderEvents {
            generation: self.generation,
            source: self.source,
            since,
            until,
        })
    }

    /// Time, source and name. The date goes in front of the time for 7d and 30d, and for any
    /// event not from today.
    fn cells(&self, event: &StoredEvent, today: &str) -> Vec<String> {
        // No date is today's, so these always show one.
        let today = if dated(self.range) { "" } else { today };
        event_row(event, today).to_vec()
    }

    fn rows(&self) -> Vec<TableRow> {
        let needle = self.search.to_lowercase();
        let today = today_utc();
        self.list
            .events
            .iter()
            .zip(&self.list.meta)
            .filter(|(_, m)| m.matches(&needle))
            .map(|(event, m)| TableRow {
                key: row_key(m.id),
                cells: self.cells(event, &today),
                problem: false,
                indent: false,
            })
            .collect()
    }

    fn event(&self, id: u64) -> Option<&StoredEvent> {
        let at = self.list.meta.iter().position(|m| m.id == id)?;
        self.list.events.get(at)
    }

    /// Moves the highlight, and asks for older events when it lands on the last row.
    fn move_by(&mut self, delta: i32) -> Outcome {
        let rows = self.rows();
        self.state.move_by(delta, &rows);
        let last = self
            .state
            .resolve(&rows)
            .is_some_and(|i| i.saturating_add(1) == rows.len());
        last.then(|| self.want_older())
            .flatten()
            .map_or(Outcome::Handled, Outcome::Run)
    }

    fn page(&mut self, direction: i32) -> Outcome {
        let step = i32::try_from(self.state.view.max(1)).unwrap_or(i32::MAX);
        self.move_by(direction.saturating_mul(step))
    }

    fn search_key(&mut self, key: KeyEvent) -> Outcome {
        match key.code {
            KeyCode::Enter => self.searching = false,
            KeyCode::Esc => {
                self.search.clear();
                self.searching = false;
            }
            KeyCode::Backspace => {
                self.search.pop();
            }
            KeyCode::Char(c) if plain(key) => self.search.push(c),
            KeyCode::Up => return self.move_by(-1),
            KeyCode::Down => return self.move_by(1),
            _ => return Outcome::Ignored,
        }
        Outcome::Handled
    }

    fn list_key(&mut self, key: KeyEvent) -> Outcome {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => return self.move_by(-1),
            KeyCode::Down | KeyCode::Char('j') => return self.move_by(1),
            KeyCode::PageUp => return self.page(-1),
            KeyCode::PageDown => return self.page(1),
            KeyCode::Enter => {
                let rows = self.rows();
                let Some(row) = self.state.resolve(&rows).and_then(|i| rows.get(i)) else {
                    return Outcome::Ignored;
                };
                self.state.select(row.key.clone());
                self.open = id_of(&row.key);
                self.scroll = 0;
            }
            KeyCode::Char('/') => self.searching = true,
            KeyCode::Char('r') => {
                let range = self.range.next();
                return self.change(|q| q.range = range);
            }
            KeyCode::Left => return self.switch_source(false),
            KeyCode::Right => return self.switch_source(true),
            KeyCode::Esc if !self.search.is_empty() => self.search.clear(),
            _ => return Outcome::Ignored,
        }
        Outcome::Handled
    }

    fn item_key(&mut self, key: KeyEvent) -> Outcome {
        // The details' size comes from the last draw. A page is a screenful.
        let max_scroll = self.detail_lines.saturating_sub(self.detail_view);
        let page = self.detail_view.max(1);
        match key.code {
            KeyCode::Esc => {
                self.open = None;
                self.scroll = 0;
            }
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(page),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_add(page).min(max_scroll),
            _ => return Outcome::Ignored,
        }
        Outcome::Handled
    }

    fn render_item(&mut self, frame: &mut Frame, area: Rect, id: u64) {
        let focused = self.open.is_some();
        let Some(event) = self.event(id) else {
            let gone = Line::styled("This item is gone", Style::default().fg(theme::WARNING));
            render_item_panel(frame, area, "Gone", vec![gone], &[], focused, None, 0, None);
            return;
        };
        let title = one_line(&event.event, 200);
        if self.detail.as_ref().is_none_or(|(at, _)| *at != id) {
            self.detail = self.event(id).map(|e| (id, detail(e)));
        }
        let lines: Vec<Line> = self
            .detail
            .iter()
            .flat_map(|(_, l)| l.iter().map(|s| Line::from(s.as_str())))
            .collect();
        let panel = render_item_panel(
            frame,
            area,
            &title,
            lines,
            &[],
            focused,
            None,
            self.scroll,
            None,
        );
        self.detail_view = panel.view;
        self.detail_lines = panel.lines;
        self.scroll = panel.scroll;
    }

    fn header(&self) -> Line<'static> {
        let at = SOURCES.iter().position(|s| *s == self.source).unwrap_or(0);
        let name = self.source.map_or("All sources", source_label);
        let mut spans = vec![];
        if at > 0 {
            spans.push(dim("← "));
        }
        spans.push(Span::styled(
            name,
            Style::default()
                .fg(theme::ACCENT)
                .add_modifier(ratatui::style::Modifier::BOLD),
        ));
        if at.saturating_add(1) < SOURCES.len() {
            spans.push(dim(" →"));
        }
        spans.push(dim(format!("   r range: {}", self.range.label())));
        Line::from(spans)
    }

    /// What sits under the list: a failed or running older load, or how far it goes.
    fn status(&self) -> Option<(String, bool)> {
        if self.loading || self.list.events.is_empty() {
            return None;
        }
        if let Some(error) = &self.older_error {
            let error = one_line(error, 200);
            return Some((format!("Couldn't load older events: {error}"), true));
        }
        if self.older_pending {
            return Some(("Loading older events".to_string(), false));
        }
        if self.list.events.len() >= EVENTS_CAP {
            return Some((format!("Showing the newest {EVENTS_CAP} events"), false));
        }
        (!self.list.has_more).then(|| ("No older events in this range".to_string(), false))
    }

    fn empty_text(&self, ctx: &Ctx) -> Option<String> {
        if self.loading {
            // After a failure the notice says why.
            return ctx
                .store
                .events_status
                .error
                .is_none()
                .then(|| "Waiting for data".to_string());
        }
        Some(if self.search.is_empty() {
            format!("No events in the last {}", self.range.label())
        } else {
            format!(
                "No loaded events match \"{}\"",
                one_line(&self.search, SEARCH_CHARS)
            )
        })
    }
}

impl Page for EventsPage {
    fn key(&mut self, key: KeyEvent, _: &Ctx) -> Outcome {
        if self.open.is_none() {
            let rows = self.rows();
            self.state.settle(&rows);
        }
        if self.searching {
            self.search_key(key)
        } else if self.open.is_some() {
            self.item_key(key)
        } else {
            self.list_key(key)
        }
    }

    fn mouse(&mut self, mouse: MouseEvent, _: &Ctx) -> Outcome {
        match mouse.kind {
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let up = mouse.kind == MouseEventKind::ScrollUp;
                if self.open.is_some() {
                    let max = self.detail_lines.saturating_sub(self.detail_view);
                    self.scroll = if up {
                        self.scroll.saturating_sub(1)
                    } else {
                        self.scroll.saturating_add(1).min(max)
                    };
                } else {
                    return self.move_by(if up { -1 } else { 1 });
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let hit = self
                    .state
                    .hits
                    .iter()
                    .find(|(rect, _)| mouse_hit(mouse, *rect))
                    .map(|(_, key)| key.clone());
                let Some(key) = hit else {
                    return Outcome::Ignored;
                };
                self.state.select(key);
                self.open = None;
                self.scroll = 0;
            }
            _ => return Outcome::Ignored,
        }
        Outcome::Handled
    }

    fn render(&mut self, frame: &mut Frame, area: Rect, ctx: &Ctx) {
        self.state.hits.clear();
        let notice = feed_notice(&ctx.store.events_status, false);
        if let Some(open) = self.open
            && area.width < SIDE_PANEL_MIN_WIDTH
        {
            let [notice_area, body] = Layout::vertical([
                Constraint::Length(u16::from(notice.is_some())),
                Constraint::Min(0),
            ])
            .areas(area);
            if let Some(n) = notice {
                frame.render_widget(n, notice_area);
            }
            self.render_item(frame, body, open);
            return;
        }
        let status = self.status();
        let show_search = self.searching || !self.search.is_empty();
        let [head, notice_area, search_area, body, status_area] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(u16::from(notice.is_some())),
            Constraint::Length(u16::from(show_search)),
            Constraint::Min(0),
            Constraint::Length(u16::from(status.is_some())),
        ])
        .areas(area);
        frame.render_widget(self.header(), head);
        if let Some(n) = notice {
            frame.render_widget(n, notice_area);
        }
        if show_search {
            let cursor = if self.searching { "_" } else { "" };
            let text = format!("/ {}{cursor}", one_line(&self.search, SEARCH_CHARS));
            frame.render_widget(Paragraph::new(text), search_area);
        }
        if let Some((text, error)) = status {
            let color = if error {
                theme::DANGER
            } else {
                theme::TEXT_DIM
            };
            frame.render_widget(
                Paragraph::new(Span::styled(text, Style::default().fg(color))),
                status_area,
            );
        }
        let split = area.width >= SIDE_PANEL_MIN_WIDTH;
        let (left, right) = if split {
            Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)])
                .areas::<2>(body)
                .into()
        } else {
            (body, Rect::default())
        };
        let rows = self.rows();
        if rows.is_empty() {
            if let Some(text) = self.empty_text(ctx) {
                frame.render_widget(Paragraph::new(dim(text)), left);
            }
            return;
        }
        render_table(frame, left, &columns(), &rows, &mut self.state);
        if split {
            let shown = self.open.or_else(|| {
                let at = self.state.resolve(&rows)?;
                id_of(&rows.get(at)?.key)
            });
            if let Some(id) = shown {
                self.render_item(frame, right, id);
            }
        }
    }

    fn hints(&self, _: &Ctx) -> Vec<Hint> {
        if self.searching {
            return vec![Hint("Enter", "keep"), Hint("Esc", "clear")];
        }
        if self.open.is_some() {
            return vec![Hint("PgUp PgDn", "scroll"), Hint("Esc", "back")];
        }
        let mut hints = vec![];
        if !self.list.events.is_empty() {
            hints.extend([Hint("↑↓", "move"), Hint("Enter", "open")]);
        }
        hints.extend([
            Hint("←→", "source"),
            Hint("r", "range"),
            Hint("/", "search"),
        ]);
        if !self.search.is_empty() {
            hints.push(Hint("Esc", "clear"));
        }
        hints
    }

    fn help(&self) -> &'static [Hint] {
        &[
            Hint(
                "↑↓, j k",
                "Move through the list; older events load at the bottom",
            ),
            Hint("← →", "Change the source"),
            Hint("r", "Cycle the range: 1h, 24h, 7d, 30d"),
            Hint(
                "/",
                "Search loaded events; Enter keeps the filter, Esc clears it",
            ),
            Hint("Enter", "Show the event's details"),
            Hint("PgUp PgDn", "Page through the list, or scroll long details"),
            Hint("Esc", "Back to the list"),
        ]
    }

    fn typing(&self) -> bool {
        self.searching
    }
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;
