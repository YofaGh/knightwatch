//! Containers, services and processes: one list at a time, with a panel for the
//! highlighted item.
use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};
use std::{
    borrow::Cow,
    sync::{Arc, Mutex, PoisonError},
};

use kw_types::{
    Info,
    docker::ContainerSnapshot,
    process::{ProcessSnapshot, ProcessesSortKey},
    systemd::UnitSnapshot,
};
use kw_utils::conv::usize_to_u16_saturating;

use super::{Ctx, Hint, Outcome, Page};
use crate::{
    actions::{Action, ActionItem, service_label, signal_label},
    attention::Target,
    data::Monitor,
    events::{CommandOutcome, RequestError},
    pollers::TopConfig,
    widgets::{
        Column, ListState, SIDE_PANEL_MIN_WIDTH, TableRow, feed_notice, mouse_hit, one_line, plain,
        render_item_panel, render_table, theme,
    },
};

pub mod containers;
pub mod processes;
pub mod services;

use processes::ProcessView;

/// List width from which the tables show every column.
const WIDE_TABLE_WIDTH: u16 = 80;
const SEARCH_CHARS: usize = 60;
/// `]` and `[` change the Top limit by this much, and never below the minimum.
const LIMIT_STEP: usize = 10;
const LIMIT_MIN: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Containers,
    Services,
    Processes,
}

impl Kind {
    const ALL: [Self; 3] = [Self::Containers, Self::Services, Self::Processes];

    const fn label(self) -> &'static str {
        match self {
            Self::Containers => "Containers",
            Self::Services => "Services",
            Self::Processes => "Processes",
        }
    }

    const fn monitor(self) -> Monitor {
        match self {
            Self::Containers => Monitor::Docker,
            Self::Services => Monitor::Systemd,
            Self::Processes => Monitor::Processes,
        }
    }

    const fn enabled(self, info: &Info) -> bool {
        self.monitor().enabled(info)
    }

    const fn commands_allowed(self, info: &Info) -> bool {
        self.monitor().commands_allowed(info)
    }
}

#[derive(Default)]
pub struct WorkloadsPage {
    kind: Kind,
    containers: ListState,
    services: ListState,
    /// The Tracked view's list; the Top view has its own.
    processes: ListState,
    top: ListState,
    view: ProcessView,
    /// Sort and limit the Top poller reads; the page is the only writer.
    top_config: Arc<Mutex<TopConfig>>,
    state_filter: services::StateFilter,
    type_filter: services::TypeFilter,
    search: String,
    searching: bool,
    /// The PID typed after `w` in the Tracked list, while that prompt is open. Top only
    /// lists the busiest processes, so any other process is tracked by number.
    track_pid: Option<String>,
    /// Key of the item the user moved into. Drawing decides whether that is the
    /// side panel or the whole page, so a resize keeps it open.
    open: Option<String>,
    /// The picked action in the open item, by its letter. `None` on opening, so a held or
    /// doubled Enter can't run one; a letter that left the list reads as `None`.
    action: Option<char>,
    scroll: u16,
    /// What the last action said when it failed.
    note: Option<String>,
    /// Container and service actions sent and not yet answered, the latest per label, with
    /// the item each was for. // shortcut: two in-flight actions with the same
    /// label on different items show the later item's result; key the event if that matters.
    pending: Vec<(String, &'static str)>,
    action_hits: Vec<Rect>,
    tab_hits: Vec<(Rect, Kind)>,
    view_hits: Vec<(Rect, ProcessView)>,
    /// Rows the open item's details show and take, and from where, as last drawn.
    detail_view: u16,
    detail_lines: u16,
}

/// The label an action's result comes back under.
const fn kind_label(item: &ActionItem) -> &'static str {
    match &item.action {
        Action::Container { kind, .. } => kind.label(),
        Action::Service { kind, .. } => service_label(*kind),
        Action::Signal { signal, .. } => signal_label(*signal),
        Action::KillTree { .. } => "kill-tree",
        Action::Track { .. } => "track",
        Action::Untrack { .. } => "untrack",
        _ => "",
    }
}

fn dim(text: impl Into<String>) -> Span<'static> {
    Span::styled(text.into(), Style::default().fg(theme::TEXT_DIM))
}

impl WorkloadsPage {
    pub fn with_top_config(top_config: Arc<Mutex<TopConfig>>) -> Self {
        Self {
            top_config,
            ..Self::default()
        }
    }

    /// True while the Top view is on screen, so the app polls for it only then.
    pub fn top_on_screen(&self, info: &Info) -> bool {
        self.kind == Kind::Processes
            && Kind::Processes.enabled(info)
            && self.view_for(info) == ProcessView::Top
    }

    /// Tracked exists when roots are configured or can be added; Top when the
    /// server lists top processes.
    const fn views(info: &Info) -> (bool, bool) {
        (
            !info.pid.is_empty() || info.allow_process_commands,
            info.top_processes,
        )
    }

    /// The view shown: the chosen one, or the other when only that one exists.
    const fn view_for(&self, info: &Info) -> ProcessView {
        match (self.view, Self::views(info)) {
            (ProcessView::Tracked, (false, true)) => ProcessView::Top,
            (ProcessView::Top, (true, false)) => ProcessView::Tracked,
            (view, _) => view,
        }
    }

    fn config(&self) -> TopConfig {
        *self
            .top_config
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn edit_config(&self, edit: impl FnOnce(&mut TopConfig)) {
        edit(
            &mut self
                .top_config
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
    }

    fn process<'a>(&self, ctx: &'a Ctx, key: &str) -> Option<Cow<'a, ProcessSnapshot>> {
        match self.view {
            ProcessView::Tracked => processes::find_tracked(ctx.store.trees.value.as_deref()?, key),
            ProcessView::Top => {
                processes::find_top(ctx.store.top.value.as_deref()?, key).map(Cow::Borrowed)
            }
        }
    }

    /// Jumps to what Needs attention pointed at and opens it, so its actions are
    /// ready. An item that is not in the list shows as gone.
    pub fn focus(&mut self, target: &Target) {
        let opened = match target {
            Target::Machine => return,
            Target::Container(id) => {
                self.kind = Kind::Containers;
                self.containers.select(id.clone());
                id.clone()
            }
            Target::Service(unit) => {
                self.kind = Kind::Services;
                self.services.select(unit.clone());
                unit.clone()
            }
            Target::Process(pid) => {
                self.kind = Kind::Processes;
                self.view = ProcessView::Tracked;
                self.processes.select(pid.to_string());
                pid.to_string()
            }
        };
        // The target may be hidden by a filter or the search.
        self.state_filter = services::StateFilter::All;
        self.type_filter = services::TypeFilter::All;
        self.search.clear();
        self.searching = false;
        self.track_pid = None;
        self.close();
        self.open = Some(opened);
    }

    /// Shows a failed container action in the item it was for, and a success
    /// clears that item's old error. Results of other actions, or for other
    /// items, change nothing.
    pub fn note_result(&mut self, label: &str, result: &Result<CommandOutcome, RequestError>) {
        let Some(at) = self.pending.iter().position(|(_, l)| *l == label) else {
            return;
        };
        let (key, _) = self.pending.remove(at);
        if self.open.as_deref() == Some(key.as_str()) {
            self.note = result
                .as_ref()
                .err()
                .map(|e| format!("{label} failed: {}", one_line(&e.message, 200)));
        }
    }

    fn close(&mut self) {
        self.open = None;
        self.action = None;
        self.scroll = 0;
        self.note = None;
    }

    const fn list(&mut self) -> &mut ListState {
        match self.kind {
            Kind::Containers => &mut self.containers,
            Kind::Services => &mut self.services,
            Kind::Processes => match self.view {
                ProcessView::Tracked => &mut self.processes,
                ProcessView::Top => &mut self.top,
            },
        }
    }

    fn fix_kind(&mut self, info: &Info) {
        self.view = self.view_for(info);
        if !self.kind.enabled(info)
            && let Some(first) = Kind::ALL.into_iter().find(|k| k.enabled(info))
        {
            self.kind = first;
        }
    }

    /// `←` and `→`: the next type in that direction whose monitor is on.
    fn switch(&mut self, forward: bool, info: &Info) -> bool {
        let from = self.kind;
        let next = if forward {
            Kind::ALL
                .into_iter()
                .skip_while(|k| *k != from)
                .skip(1)
                .find(|k| k.enabled(info))
        } else {
            Kind::ALL
                .into_iter()
                .rev()
                .skip_while(|k| *k != from)
                .skip(1)
                .find(|k| k.enabled(info))
        };
        let Some(next) = next else {
            return false;
        };
        self.select_kind(next);
        true
    }

    fn select_kind(&mut self, kind: Kind) {
        self.kind = kind;
        self.search.clear();
        self.searching = false;
        self.track_pid = None;
        self.close();
    }

    fn select_view(&mut self, view: ProcessView) {
        self.view = view;
        self.search.clear();
        self.searching = false;
        self.track_pid = None;
        self.close();
    }

    fn rows(&self, ctx: &Ctx, wide: bool) -> Vec<TableRow> {
        match self.kind {
            Kind::Containers => ctx
                .store
                .containers
                .value
                .as_deref()
                .map_or_else(Vec::new, |c| containers::rows(c, &self.search, wide)),
            Kind::Services => ctx.store.systemd.value.as_ref().map_or_else(Vec::new, |s| {
                services::rows(
                    &s.units,
                    &self.search,
                    self.state_filter,
                    self.type_filter,
                    wide,
                )
            }),
            Kind::Processes => match self.view {
                ProcessView::Tracked => ctx
                    .store
                    .trees
                    .value
                    .as_deref()
                    .map_or_else(Vec::new, |t| processes::tracked_rows(t, &self.search, wide)),
                ProcessView::Top => ctx.store.top.value.as_deref().map_or_else(Vec::new, |p| {
                    processes::top_rows(p, &self.search, self.config().sort, wide)
                }),
            },
        }
    }

    fn container<'a>(&self, ctx: &'a Ctx, key: &str) -> Option<&'a ContainerSnapshot> {
        match self.kind {
            Kind::Containers => ctx
                .store
                .containers
                .value
                .as_deref()?
                .iter()
                .find(|c| c.id == key),
            Kind::Services | Kind::Processes => None,
        }
    }

    fn unit<'a>(ctx: &'a Ctx, key: &str) -> Option<&'a UnitSnapshot> {
        ctx.store
            .systemd
            .value
            .as_ref()?
            .units
            .iter()
            .find(|u| u.unit_name == key)
    }

    fn has_rows(&self, ctx: &Ctx) -> bool {
        match self.kind {
            Kind::Containers => ctx
                .store
                .containers
                .value
                .as_deref()
                .is_some_and(|c| containers::any_shown(c, &self.search)),
            Kind::Services => ctx.store.systemd.value.as_ref().is_some_and(|s| {
                services::any_shown(&s.units, &self.search, self.state_filter, self.type_filter)
            }),
            Kind::Processes => !self.rows(ctx, false).is_empty(),
        }
    }

    /// While nothing is open, the selection follows what the highlight shows.
    fn settle(&mut self, ctx: &Ctx) {
        if self.open.is_none() {
            let rows = self.rows(ctx, false);
            self.list().settle(&rows);
        }
    }

    fn highlighted(&mut self, ctx: &Ctx) -> Option<String> {
        let rows = self.rows(ctx, false);
        let at = self.list().resolve(&rows)?;
        rows.get(at).map(|r| r.key.clone())
    }

    /// Empty when signed out, when the server doesn't allow commands, or when
    /// the item is gone.
    fn actions(&self, ctx: &Ctx, key: &str) -> Vec<ActionItem> {
        if !ctx.can_act || !self.kind.commands_allowed(&ctx.store.info) {
            return vec![];
        }
        match self.kind {
            Kind::Containers => self
                .container(ctx, key)
                .map_or_else(Vec::new, containers::actions),
            Kind::Services => Self::unit(ctx, key).map_or_else(Vec::new, services::actions),
            Kind::Processes => self.process(ctx, key).map_or_else(Vec::new, |p| {
                let root = ctx
                    .store
                    .trees
                    .value
                    .as_deref()
                    .is_some_and(|t| t.iter().any(|t| t.root_pid == p.pid));
                processes::actions(&p, self.view, root)
            }),
        }
    }

    fn run(&mut self, index: usize, ctx: &Ctx) -> Outcome {
        let Some(key) = self.open.clone() else {
            return Outcome::Ignored;
        };
        let Some(item) = self.actions(ctx, &key).into_iter().nth(index) else {
            return Outcome::Ignored;
        };
        let (noun, name) = match self.kind {
            Kind::Services => (
                "unit",
                Self::unit(ctx, &key).map_or_else(String::new, |u| one_line(&u.unit_name, 80)),
            ),
            Kind::Processes => (
                "process",
                self.process(ctx, &key).map_or_else(String::new, |p| {
                    format!("{} (PID {})", one_line(&p.name, 80), p.pid)
                }),
            ),
            Kind::Containers => (
                "container",
                self.container(ctx, &key)
                    .map_or_else(String::new, |c| one_line(&c.name, 80)),
            ),
        };
        self.action = Some(item.key);
        self.note = None;
        self.searching = false;
        let label = kind_label(&item);
        self.pending.retain(|(_, l)| *l != label);
        self.pending.push((key, label));
        if item.risky {
            Outcome::Confirm {
                title: item.label,
                message: format!("{} {noun} {name}?", item.label),
                action: item.action,
            }
        } else {
            Outcome::Run(item.action)
        }
    }

    fn search_key(&mut self, key: KeyEvent, ctx: &Ctx) -> Outcome {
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
            KeyCode::Up | KeyCode::Down => {
                let rows = self.rows(ctx, false);
                self.list()
                    .move_by(if key.code == KeyCode::Up { -1 } else { 1 }, &rows);
            }
            _ => return Outcome::Ignored,
        }
        Outcome::Handled
    }

    /// Tracking by PID needs the Tracked list, a sign-in and process commands allowed.
    fn can_track(&self, ctx: &Ctx) -> bool {
        self.kind == Kind::Processes
            && self.view_for(&ctx.store.info) == ProcessView::Tracked
            && ctx.can_act
            && Kind::Processes.commands_allowed(&ctx.store.info)
    }

    fn track_key(&mut self, key: KeyEvent) -> Outcome {
        let Some(buf) = &mut self.track_pid else {
            return Outcome::Ignored;
        };
        match key.code {
            KeyCode::Esc => self.track_pid = None,
            KeyCode::Backspace => {
                buf.pop();
            }
            // Ten digits hold every u32.
            KeyCode::Char(c) if plain(key) && c.is_ascii_digit() && buf.len() < 10 => buf.push(c),
            KeyCode::Enter => {
                // An empty or out-of-range PID keeps the prompt open to fix.
                if let Ok(pid) = buf.parse::<u32>() {
                    self.track_pid = None;
                    return Outcome::Run(Action::Track { pid });
                }
            }
            KeyCode::Char(_) => {}
            _ => return Outcome::Ignored,
        }
        Outcome::Handled
    }

    fn list_key(&mut self, key: KeyEvent, ctx: &Ctx) -> Outcome {
        let rows = self.rows(ctx, false);
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.list().move_by(-1, &rows),
            KeyCode::Down | KeyCode::Char('j') => self.list().move_by(1, &rows),
            KeyCode::PageUp => self.page(-1, &rows),
            KeyCode::PageDown => self.page(1, &rows),
            KeyCode::Enter => {
                let Some(row) = self.list().resolve(&rows).and_then(|i| rows.get(i)) else {
                    return Outcome::Ignored;
                };
                self.list().select(row.key.clone());
                self.close();
                self.open = Some(row.key.clone());
            }
            KeyCode::Char('/') => self.searching = true,
            KeyCode::Char('w') if self.can_track(ctx) => self.track_pid = Some(String::new()),
            KeyCode::Char('f') if self.kind == Kind::Services => {
                self.state_filter = self.state_filter.next();
            }
            KeyCode::Char('u') if self.kind == Kind::Services => {
                self.type_filter = self.type_filter.next();
            }
            KeyCode::Char('t')
                if self.kind == Kind::Processes && Self::views(&ctx.store.info) == (true, true) =>
            {
                self.select_view(match self.view {
                    ProcessView::Tracked => ProcessView::Top,
                    ProcessView::Top => ProcessView::Tracked,
                });
            }
            KeyCode::Char(c @ ('c' | 'm' | 'd')) if self.top_open() => {
                let sort = match c {
                    'c' => ProcessesSortKey::Cpu,
                    'm' => ProcessesSortKey::Memory,
                    _ => ProcessesSortKey::Disk,
                };
                self.edit_config(|t| t.sort = sort);
            }
            KeyCode::Char(']') if self.top_open() => self.edit_config(|t| {
                t.limit = Some(t.limit.unwrap_or(LIMIT_MIN).saturating_add(LIMIT_STEP));
            }),
            KeyCode::Char('[') if self.top_open() => self.edit_config(|t| {
                t.limit = Some(
                    t.limit
                        .unwrap_or(LIMIT_MIN)
                        .saturating_sub(LIMIT_STEP)
                        .max(LIMIT_MIN),
                );
            }),
            KeyCode::Char('0') if self.top_open() => self.edit_config(|t| t.limit = None),
            KeyCode::Esc if !self.search.is_empty() => self.search.clear(),
            KeyCode::Left | KeyCode::Right => {
                let forward = key.code == KeyCode::Right;
                if !self.switch(forward, &ctx.store.info) {
                    return Outcome::Ignored;
                }
            }
            _ => return Outcome::Ignored,
        }
        Outcome::Handled
    }

    /// The Top view is the one showing (`key` has already fixed the view).
    fn top_open(&self) -> bool {
        self.kind == Kind::Processes && self.view == ProcessView::Top
    }

    fn page(&mut self, direction: i32, rows: &[TableRow]) {
        let list = self.list();
        let step = i32::try_from(list.view.max(1)).unwrap_or(i32::MAX);
        list.move_by(direction.saturating_mul(step), rows);
    }

    fn item_key(&mut self, key: KeyEvent, ctx: &Ctx, open: &str) -> Outcome {
        let actions = self.actions(ctx, open);
        // The details' size comes from the last draw. A page is a screenful.
        let max_scroll = self.detail_lines.saturating_sub(self.detail_view);
        let page = self.detail_view.max(1);
        let picked = self
            .action
            .and_then(|c| actions.iter().position(|a| a.key == c));
        if picked.is_none() {
            self.action = None;
        }
        match key.code {
            KeyCode::Esc => self.close(),
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(page),
            KeyCode::PageDown => {
                self.scroll = self.scroll.saturating_add(page).min(max_scroll);
            }
            KeyCode::Up | KeyCode::Down if !actions.is_empty() => {
                let last = actions.len().saturating_sub(1);
                let to = match (picked, key.code == KeyCode::Up) {
                    (None, true) => last,
                    (None, false) => 0,
                    (Some(i), true) => i.saturating_sub(1),
                    (Some(i), false) => i.saturating_add(1).min(last),
                };
                self.action = actions.get(to).map(|a| a.key);
            }
            // Nothing is picked on opening, so Enter pressed twice runs nothing.
            KeyCode::Enter => return picked.map_or(Outcome::Handled, |at| self.run(at, ctx)),
            KeyCode::Char(c) => {
                let Some(at) = actions.iter().position(|a| a.key == c) else {
                    return Outcome::Ignored;
                };
                return self.run(at, ctx);
            }
            _ => return Outcome::Ignored,
        }
        Outcome::Handled
    }

    fn render_tabs(&mut self, frame: &mut Frame, area: Rect, info: &Info) {
        let kinds: Vec<Kind> = Kind::ALL.into_iter().filter(|k| k.enabled(info)).collect();
        let mut spans = vec![];
        let mut hits = vec![];
        let at = kinds.iter().position(|k| *k == self.kind).unwrap_or(0);
        if at > 0 {
            spans.push(dim("← "));
        }
        for (i, kind) in kinds.iter().enumerate() {
            if i > 0 {
                spans.push(Span::raw("  "));
            }
            let tab = if *kind == self.kind {
                Span::styled(
                    format!("[{}]", kind.label()),
                    Style::default()
                        .fg(theme::ACCENT)
                        .add_modifier(Modifier::BOLD),
                )
            } else {
                dim(kind.label())
            };
            let before: usize = spans.iter().map(Span::width).sum();
            let left = area.x.saturating_add(usize_to_u16_saturating(before));
            let width = usize_to_u16_saturating(tab.width());
            hits.push((Rect::new(left, area.y, width, 1), *kind));
            spans.push(tab);
        }
        self.tab_hits = hits;
        if at.saturating_add(1) < kinds.len() {
            spans.push(dim(" →"));
        }
        frame.render_widget(Paragraph::new(Line::from(spans)), area);
    }

    /// Tracked and Top, like the tabs above, so the Top list can be found and clicked.
    fn render_views(&mut self, frame: &mut Frame, area: Rect) {
        let mut spans = vec![];
        let mut left = area.x;
        for (view, label) in [(ProcessView::Tracked, "Tracked"), (ProcessView::Top, "Top")] {
            let tab = if view == self.view {
                Span::styled(
                    format!("[{label}]"),
                    Style::default()
                        .fg(theme::ACCENT)
                        .add_modifier(Modifier::BOLD),
                )
            } else {
                dim(label)
            };
            let width = usize_to_u16_saturating(tab.width());
            self.view_hits
                .push((Rect::new(left, area.y, width, 1), view));
            left = left.saturating_add(width).saturating_add(2);
            spans.extend([tab, Span::raw("  ")]);
        }
        frame.render_widget(Paragraph::new(Line::from(spans)), area);
    }

    fn render_item(&mut self, frame: &mut Frame, area: Rect, ctx: &Ctx, key: &str) {
        let focused = self.open.is_some();
        let item = match self.kind {
            Kind::Containers => self
                .container(ctx, key)
                .map(|c| (c.name.clone(), containers::detail(c))),
            Kind::Services => {
                Self::unit(ctx, key).map(|u| (one_line(&u.unit_name, 200), services::detail(u)))
            }
            Kind::Processes => self.process(ctx, key).map(|p| {
                (
                    format!("{} ({})", one_line(&p.name, 200), p.pid),
                    processes::detail(&p),
                )
            }),
        };
        let Some((title, detail)) = item else {
            // On Top the list is a ranking: the process may still run, it just fell off it.
            let what = if self.kind == Kind::Processes && self.view == ProcessView::Top {
                "No longer in the Top list"
            } else {
                "This item is gone"
            };
            let gone = Line::styled(what, Style::default().fg(theme::WARNING));
            render_item_panel(frame, area, "Gone", vec![gone], &[], focused, None, 0, None);
            return;
        };
        let actions = self.actions(ctx, key);
        let picked = self
            .action
            .and_then(|c| actions.iter().position(|a| a.key == c));
        let signed_out = !ctx.can_act && self.kind.commands_allowed(&ctx.store.info);
        let note = if signed_out {
            Some(("Sign in to use actions (Ctrl+L)", false))
        } else {
            self.note.as_deref().map(|n| (n, true))
        };
        let panel = render_item_panel(
            frame,
            area,
            &title,
            detail,
            &actions,
            focused,
            picked,
            self.scroll,
            note,
        );
        self.action_hits = panel.actions;
        self.detail_view = panel.view;
        self.detail_lines = panel.lines;
        self.scroll = panel.scroll;
    }

    /// The list, with the open or highlighted item's panel beside it when wide.
    fn render_list(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        ctx: &Ctx,
        noun: &str,
        columns: fn(bool) -> Vec<Column>,
    ) {
        let split = area.width >= SIDE_PANEL_MIN_WIDTH;
        let (left, right) = if split {
            Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)])
                .areas::<2>(area)
                .into()
        } else {
            (area, Rect::default())
        };
        let wide = left.width >= WIDE_TABLE_WIDTH;
        let rows = self.rows(ctx, wide);
        if rows.is_empty() {
            let default_filters = self.state_filter == services::StateFilter::All
                && self.type_filter == services::TypeFilter::Service;
            let text = if !self.search.is_empty() {
                format!(
                    "No {noun} match \"{}\"",
                    one_line(&self.search, SEARCH_CHARS)
                )
            } else if self.kind == Kind::Services && !default_filters {
                format!("No {noun} match the filters")
            } else {
                format!("No {noun}")
            };
            frame.render_widget(Paragraph::new(dim(text)), left);
        } else {
            render_table(frame, left, &columns(wide), &rows, self.list());
        }
        if !split {
            return;
        }
        let shown = self.open.clone().or_else(|| {
            let at = self.list().resolve(&rows)?;
            rows.get(at).map(|r| r.key.clone())
        });
        if let Some(key) = shown {
            self.render_item(frame, right, ctx, &key);
        }
    }

    /// `Waiting for data` until the first answer; after a failure the notice says why.
    fn render_feed(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        ctx: &Ctx,
        noun: &str,
        columns: fn(bool) -> Vec<Column>,
    ) {
        let store = ctx.store;
        let (loaded, failed) = match (self.kind, self.view) {
            (Kind::Containers, _) => (
                store.containers.value.is_some(),
                store.containers.error.is_some(),
            ),
            (Kind::Services, _) => (store.systemd.value.is_some(), store.systemd.error.is_some()),
            (Kind::Processes, ProcessView::Tracked) => {
                (store.trees.value.is_some(), store.trees.error.is_some())
            }
            (Kind::Processes, ProcessView::Top) => {
                (store.top.value.is_some(), store.top.error.is_some())
            }
        };
        if loaded {
            self.render_list(frame, area, ctx, noun, columns);
        } else if !failed {
            frame.render_widget(Paragraph::new(dim("Waiting for data")), area);
        }
    }
}

impl Page for WorkloadsPage {
    fn key(&mut self, key: KeyEvent, ctx: &Ctx) -> Outcome {
        self.fix_kind(&ctx.store.info);
        self.settle(ctx);
        if self.track_pid.is_some() {
            return self.track_key(key);
        }
        if self.searching {
            return self.search_key(key, ctx);
        }
        match self.open.clone() {
            Some(open) => self.item_key(key, ctx, &open),
            None => self.list_key(key, ctx),
        }
    }

    fn mouse(&mut self, mouse: MouseEvent, ctx: &Ctx) -> Outcome {
        self.fix_kind(&ctx.store.info);
        self.settle(ctx);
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
                    let rows = self.rows(ctx, false);
                    self.list().move_by(if up { -1 } else { 1 }, &rows);
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let tab = self
                    .tab_hits
                    .iter()
                    .find(|(rect, _)| mouse_hit(mouse, *rect))
                    .map(|(_, kind)| *kind);
                if let Some(kind) = tab {
                    if kind != self.kind {
                        self.select_kind(kind);
                    }
                    return Outcome::Handled;
                }
                let view = self
                    .view_hits
                    .iter()
                    .find(|(rect, _)| mouse_hit(mouse, *rect))
                    .map(|(_, view)| *view);
                if let Some(view) = view {
                    if view != self.view {
                        self.select_view(view);
                    }
                    return Outcome::Handled;
                }
                if let Some(at) = self.action_hits.iter().position(|r| mouse_hit(mouse, *r)) {
                    // The panel previews the highlighted item, so clicking
                    // there is acting on it.
                    if self.open.is_none() {
                        self.open = self.highlighted(ctx);
                    }
                    return self.run(at, ctx);
                }
                let hit = self
                    .list()
                    .hits
                    .iter()
                    .find(|(rect, _)| mouse_hit(mouse, *rect))
                    .map(|(_, key)| key.clone());
                let Some(key) = hit else {
                    return Outcome::Ignored;
                };
                self.list().select(key);
                self.close();
            }
            _ => return Outcome::Ignored,
        }
        Outcome::Handled
    }

    fn render(&mut self, frame: &mut Frame, area: Rect, ctx: &Ctx) {
        let store = ctx.store;
        self.fix_kind(&store.info);
        self.list().hits.clear();
        self.action_hits.clear();
        self.tab_hits.clear();
        self.view_hits.clear();
        let notice = match self.kind {
            Kind::Containers => feed_notice(&store.containers, store.paused(Monitor::Docker)),
            Kind::Services => feed_notice(&store.systemd, store.paused(Monitor::Systemd)),
            Kind::Processes => match self.view {
                ProcessView::Tracked => feed_notice(&store.trees, store.paused(Monitor::Processes)),
                ProcessView::Top => feed_notice(&store.top, store.paused(Monitor::Processes)),
            },
        };
        if let Some(open) = self.open.clone()
            && area.width < SIDE_PANEL_MIN_WIDTH
        {
            // The list is not drawn, but its failures still matter next to live actions.
            let [notice_area, body] = Layout::vertical([
                Constraint::Length(u16::from(notice.is_some())),
                Constraint::Min(0),
            ])
            .areas(area);
            if let Some(n) = notice {
                frame.render_widget(n, notice_area);
            }
            self.render_item(frame, body, ctx, &open);
            return;
        }
        let summary = match self.kind {
            Kind::Containers => store.containers.value.as_deref().map(containers::summary),
            Kind::Services => store.systemd.value.as_ref().map(services::summary),
            Kind::Processes => match self.view {
                ProcessView::Tracked => {
                    store.trees.value.as_deref().map(processes::tracked_summary)
                }
                ProcessView::Top => store.top.value.as_deref().map(|p| {
                    let top = self.config();
                    processes::top_summary(p.len(), top.sort, top.limit)
                }),
            },
        };
        let filters = match (self.kind, &store.systemd.value) {
            (Kind::Services, Some(s)) => Some(services::filter_line(
                &s.units,
                &self.search,
                self.state_filter,
                self.type_filter,
            )),
            _ => None,
        };
        let show_search = self.searching || !self.search.is_empty() || self.track_pid.is_some();
        let show_views = self.kind == Kind::Processes && Self::views(&store.info) == (true, true);
        let [
            tabs,
            views,
            notice_area,
            summary_area,
            filter_area,
            search_area,
            body,
        ] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(u16::from(show_views)),
            Constraint::Length(u16::from(notice.is_some())),
            Constraint::Length(u16::from(summary.is_some())),
            Constraint::Length(u16::from(filters.is_some())),
            Constraint::Length(u16::from(show_search)),
            Constraint::Min(0),
        ])
        .areas(area);
        self.render_tabs(frame, tabs, &store.info);
        if show_views {
            self.render_views(frame, views);
        }
        if let Some(n) = notice {
            frame.render_widget(n, notice_area);
        }
        if let Some(s) = summary {
            frame.render_widget(Paragraph::new(s), summary_area);
        }
        if let Some(f) = filters {
            frame.render_widget(Paragraph::new(f), filter_area);
        }
        if let Some(pid) = &self.track_pid {
            frame.render_widget(Paragraph::new(format!("Track PID: {pid}_")), search_area);
        } else if show_search {
            let cursor = if self.searching { "_" } else { "" };
            let text = format!("/ {}{cursor}", one_line(&self.search, SEARCH_CHARS));
            frame.render_widget(Paragraph::new(text), search_area);
        }
        match self.kind {
            Kind::Containers => {
                self.render_feed(frame, body, ctx, "containers", containers::columns);
            }
            Kind::Services => self.render_feed(frame, body, ctx, "services", services::columns),
            Kind::Processes => {
                let noun = match self.view {
                    ProcessView::Tracked => "tracked processes",
                    ProcessView::Top => "processes",
                };
                self.render_feed(frame, body, ctx, noun, processes::columns);
            }
        }
    }

    fn hints(&self, ctx: &Ctx) -> Vec<Hint> {
        if self.track_pid.is_some() {
            return vec![Hint("Enter", "track"), Hint("Esc", "cancel")];
        }
        if self.searching {
            return vec![Hint("Enter", "keep"), Hint("Esc", "clear")];
        }
        if let Some(open) = &self.open {
            let mut hints = vec![];
            let actions = self.actions(ctx, open);
            if self
                .action
                .is_some_and(|c| actions.iter().any(|a| a.key == c))
            {
                hints.extend([Hint("↑↓", "action"), Hint("Enter", "run")]);
            } else if !actions.is_empty() {
                hints.push(Hint("↑↓", "pick action"));
            }
            hints.extend([Hint("PgUp PgDn", "scroll"), Hint("Esc", "back")]);
            return hints;
        }
        let mut hints = vec![];
        if self.has_rows(ctx) {
            hints.extend([Hint("↑↓", "move"), Hint("Enter", "open")]);
        }
        let types = Kind::ALL
            .into_iter()
            .filter(|k| k.enabled(&ctx.store.info))
            .count();
        if types > 1 {
            hints.push(Hint("←→", "type"));
        }
        hints.push(Hint("/", "search"));
        if self.kind == Kind::Services {
            hints.extend([Hint("f", "state"), Hint("u", "type")]);
        }
        if self.kind == Kind::Processes {
            if Self::views(&ctx.store.info) == (true, true) {
                hints.push(Hint("t", "view"));
            }
            if self.view_for(&ctx.store.info) == ProcessView::Top {
                hints.extend([
                    Hint("c m d", "sort"),
                    Hint("[ ]", "limit"),
                    Hint("0", "all"),
                ]);
            }
            if self.can_track(ctx) {
                hints.push(Hint("w", "track PID"));
            }
        }
        if !self.search.is_empty() {
            hints.push(Hint("Esc", "clear"));
        }
        hints
    }

    fn help(&self) -> &'static [Hint] {
        &[
            Hint("↑↓, j k", "Move in the list (j k work only there)"),
            Hint("← →", "Switch between containers, services and processes"),
            Hint("/", "Search; Enter keeps the filter, Esc clears it"),
            Hint("f u", "Services: filter by state, or by type"),
            Hint("t", "Processes: switch between Tracked and Top"),
            Hint("c m d [ ] 0", "Top: sort, raise or lower the limit, or all"),
            Hint("w", "Tracked: track a process by its PID"),
            Hint("Enter", "Open the item"),
            Hint("↑↓ in an item", "Pick an action, then Enter runs it"),
            Hint("Action letter", "Run it in an open item (k may be Kill)"),
            Hint("PgUp PgDn", "Scroll long details"),
            Hint("Esc", "Back to the list"),
        ]
    }

    fn typing(&self) -> bool {
        self.searching || self.track_pid.is_some()
    }
}

#[cfg(test)]
#[path = "workloads_tests.rs"]
mod tests;
