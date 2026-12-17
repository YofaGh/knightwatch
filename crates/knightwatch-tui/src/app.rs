use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};
use ratatui_image::picker::Picker;
use std::{
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use kw_types::Info;
use kw_utils::conv::usize_to_u16_saturating;

use crate::{
    actions::Action,
    attention::{self, Target},
    confirm::{ConfirmOutcome, ConfirmState},
    data::{Controls, Monitor, Store, Wanted},
    events::{AppEvent, CommandOutcome, RequestError},
    help,
    login::{LoginOutcome, LoginState},
    pages::{
        Ctx, Hint, Outcome, Page, PageId, events::EventsPage, machine::MachinePage,
        overview::OverviewPage, screens::ScreensPage, settings::SettingsPage,
        workloads::WorkloadsPage,
    },
    pollers::{EventsQuery, EventsRange, PollControl, TopConfig},
    widgets::{MIN_HEIGHT, MIN_WIDTH, SHORT_NAMES_WIDTH, mouse_hit, one_line, plain, rule, theme},
};

/// Requests sent before a sign-in can still come back 401 after it succeeds.
const LOGIN_GRACE: Duration = Duration::from_secs(5);

const TITLE: &str = " Knightwatch";
const SEPARATOR: &str = " · ";

/// The result of an action, shown on the bottom line in place of the hints.
pub struct Toast {
    /// Tells an expiry timer apart from the one of a newer toast.
    pub seq: u64,
    pub text: String,
    pub is_err: bool,
}

struct Pages {
    overview: Box<dyn Page>,
    machine: Box<dyn Page>,
    workloads: WorkloadsPage,
    screens: ScreensPage,
    events: EventsPage,
    settings: Box<dyn Page>,
}

impl Pages {
    fn new(
        top: Arc<Mutex<TopConfig>>,
        events_query: Arc<Mutex<EventsQuery>>,
        picker: Picker,
    ) -> Self {
        Self {
            overview: Box::new(OverviewPage::default()),
            machine: Box::new(MachinePage::default()),
            workloads: WorkloadsPage::with_top_config(top),
            screens: ScreensPage::new(picker),
            events: EventsPage::new(events_query),
            settings: Box::new(SettingsPage::default()),
        }
    }

    fn get_mut(&mut self, id: PageId) -> &mut dyn Page {
        match id {
            PageId::Overview => self.overview.as_mut(),
            PageId::Machine => self.machine.as_mut(),
            PageId::Workloads => &mut self.workloads,
            PageId::Screens => &mut self.screens,
            PageId::Events => &mut self.events,
            PageId::Settings => self.settings.as_mut(),
        }
    }
}

pub struct App {
    pub store: Store,
    pub current: PageId,
    /// `Some` while the sign-in screen is up; it takes all input.
    pub login: Option<LoginState>,
    /// The action is the one built when the prompt opened, so a list re-sorting
    /// behind the prompt can't change what gets confirmed.
    pub confirm: Option<(ConfirmState, Action)>,
    pub help_open: bool,
    pub toast: Option<Toast>,
    pub authenticated: bool,
    pub should_quit: bool,
    /// Set when the screen should be redrawn; `main` clears it after drawing.
    pub dirty: bool,
    pub wanted: Wanted,
    pub top: Arc<Mutex<TopConfig>>,
    pub events_query: Arc<Mutex<EventsQuery>>,
    pages: Pages,
    /// Where each page's name was last drawn.
    page_hits: Vec<(PageId, Rect)>,
    /// The last draw showed the "window too small" message.
    too_small: bool,
    toast_seq: u64,
    /// An update check is running; another press waits for it.
    pub updating: bool,
    last_login: Option<Instant>,
    /// The page last shown, to tell a page its user has left.
    shown: PageId,
}

impl App {
    /// Spawns nothing: `main` starts the pollers, so tests need no network.
    pub fn new(info: Info, picker: Picker) -> Self {
        let login = info.auth_enabled.then(|| LoginState::new(false));
        let top = Arc::<Mutex<TopConfig>>::default();
        let events_query = Arc::new(Mutex::new(EventsQuery {
            source: None,
            range: EventsRange::Day,
            generation: 0,
        }));
        let app = Self {
            store: Store::new(info, Controls::default()),
            current: PageId::Overview,
            login,
            confirm: None,
            help_open: false,
            toast: None,
            authenticated: false,
            should_quit: false,
            dirty: false,
            wanted: Wanted::default(),
            pages: Pages::new(top.clone(), events_query.clone(), picker),
            top,
            events_query,
            page_hits: vec![],
            too_small: false,
            toast_seq: 0,
            updating: false,
            last_login: None,
            shown: PageId::Overview,
        };
        app.sync_wanted();
        app
    }

    /// The single sign-in check, for drawing and key handling alike. The server wants a
    /// token on every command route, whatever `--enable-auth` says.
    pub const fn can_act(&self) -> bool {
        self.authenticated
    }

    /// Entry point for the main loop. Returns what `main` should go and run.
    pub fn handle_app_event(&mut self, event: AppEvent) -> Vec<Action> {
        // Capture asks the terminal for every pointer move; none does anything, so no redraw.
        if matches!(&event, AppEvent::Input(Event::Mouse(m)) if m.kind == MouseEventKind::Moved) {
            return vec![];
        }
        // A request sent before sign-in and answered 401 after it says nothing new.
        let late_401 = matches!(&event, AppEvent::FetchFailed { error, .. } if error.unauthorized)
            && self.in_login_grace();
        if !late_401 {
            self.store.apply(&event);
        }
        let actions = match event {
            AppEvent::Input(input) => self.input(&input),
            AppEvent::CommandResult { label, result } => self.command_result(label, result),
            AppEvent::FetchFailed { error, .. } => {
                self.note_request_error(&error);
                vec![]
            }
            AppEvent::LoginResult(result) => {
                if let Some(login) = &mut self.login {
                    match result {
                        Ok(()) => {
                            self.login = None;
                            self.authenticated = true;
                            self.last_login = Some(Instant::now());
                            self.store.clear_errors();
                        }
                        Err(message) => login.fail(message),
                    }
                }
                vec![]
            }
            AppEvent::ShutdownResult(result) => {
                match result {
                    // Server is going down: nothing left to poll or show.
                    Ok(()) => self.should_quit = true,
                    Err(message) => {
                        if let Some((confirm, _)) = &mut self.confirm {
                            confirm.fail(message);
                        }
                    }
                }
                vec![]
            }
            // Decoded only while Screens is open; a late batch for another page is dropped.
            AppEvent::ScreenImages(images) => {
                if self.current == PageId::Screens {
                    self.pages.screens.set_images(&images);
                }
                vec![]
            }
            AppEvent::EventsPage { generation, events } => {
                self.pages.events.on_page(generation, events);
                vec![]
            }
            AppEvent::OlderEvents { generation, result } => {
                self.pages.events.on_older(generation, result);
                vec![]
            }
            AppEvent::UpdateResult(result) => {
                self.updating = false;
                match result {
                    Ok(kw_update::Outcome::UpToDate { version }) => {
                        self.show_toast(format!("kwtui {version} is up to date"), false)
                    }
                    Ok(kw_update::Outcome::Updated { from, to }) => self.show_toast(
                        format!("Updated kwtui {from} → {to}, restart kwtui to use it"),
                        false,
                    ),
                    Err(e) => self.show_toast(format!("update failed: {e}"), true),
                }
            }
            AppEvent::ToastExpired(seq) => {
                if self.toast.as_ref().is_some_and(|t| t.seq == seq) {
                    self.toast = None;
                }
                vec![]
            }
            _ => vec![],
        };
        self.sync_wanted();
        if self.current != self.shown {
            let left = std::mem::replace(&mut self.shown, self.current);
            self.pages.get_mut(left).leave();
        }
        self.dirty = true;
        actions
    }

    fn sync_wanted(&self) {
        let set = |flag: &AtomicBool, page| flag.store(self.current == page, Ordering::Relaxed);
        set(&self.wanted.screens, PageId::Screens);
        let top = self.current == PageId::Workloads
            && self.pages.workloads.top_on_screen(&self.store.info);
        self.wanted.top.store(top, Ordering::Relaxed);
        set(&self.wanted.events, PageId::Events);
        set(&self.wanted.latest_events, PageId::Overview);
    }

    fn input(&mut self, event: &Event) -> Vec<Action> {
        // First of all: raw mode raises no signal, and a request with no timeout
        // can hold a prompt open forever.
        if let Event::Key(key) = event
            && key.kind == KeyEventKind::Press
            && key.code == KeyCode::Char('c')
            && key.modifiers.contains(KeyModifiers::CONTROL)
        {
            self.should_quit = true;
            return vec![];
        }
        // Nothing can be seen behind the message, so nothing can be acted on.
        if self.too_small {
            return vec![];
        }

        if let Some(login) = &mut self.login {
            match login.handle_event(event) {
                LoginOutcome::Submit { username, password } => {
                    return vec![Action::Login { username, password }];
                }
                LoginOutcome::Cancel => self.login = None,
                LoginOutcome::None => {}
            }
            return vec![];
        }

        if let Some((confirm, action)) = &mut self.confirm {
            match confirm.handle_event(event) {
                ConfirmOutcome::Confirm => {
                    let action = action.clone();
                    // Shutdown stays up to show "working" or the failure.
                    if action != Action::Shutdown {
                        self.confirm = None;
                    }
                    return self.dispatch(action);
                }
                ConfirmOutcome::Cancel => self.confirm = None,
                ConfirmOutcome::None => {}
            }
            return vec![];
        }

        match event {
            Event::Key(key) if key.kind == KeyEventKind::Press => self.key(*key),
            Event::Mouse(mouse) => self.mouse(*mouse),
            _ => vec![],
        }
    }

    fn key(&mut self, key: KeyEvent) -> Vec<Action> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let plain = plain(key);

        if self.help_open {
            if matches!(key.code, KeyCode::Esc | KeyCode::Char('?')) {
                self.help_open = false;
            }
            return vec![];
        }
        if self.pages.get_mut(self.current).typing() {
            return self.page_key(key);
        }

        match key.code {
            KeyCode::Char('q') if plain => self.should_quit = true,
            KeyCode::Char('?') if plain => self.help_open = true,
            KeyCode::Char('l') if ctrl => return self.apply_outcome(Outcome::OpenLogin),
            KeyCode::Char('o') if ctrl => return self.dispatch(Action::Logout),
            KeyCode::Tab => self.cycle_page(true),
            KeyCode::BackTab => self.cycle_page(false),
            KeyCode::Char(c) if plain => {
                let Some(page) = PageId::ALL
                    .into_iter()
                    .find(|p| c.to_digit(10) == Some(u32::from(p.number())))
                else {
                    return self.page_key(key);
                };
                if page.visible(&self.store.info) {
                    self.current = page;
                }
            }
            // Dropped here so Ctrl+K can't act as `k` on a page that only checks the letter.
            KeyCode::Char(_) => {}
            _ => return self.page_key(key),
        }
        vec![]
    }

    fn page_key(&mut self, key: KeyEvent) -> Vec<Action> {
        let ctx = Ctx {
            store: &self.store,
            can_act: self.can_act(),
        };
        let outcome = self.pages.get_mut(self.current).key(key, &ctx);
        self.apply_outcome(outcome)
    }

    fn mouse(&mut self, mouse: MouseEvent) -> Vec<Action> {
        if self.help_open {
            return vec![];
        }
        if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some((page, _)) = self
                .page_hits
                .iter()
                .find(|(_, rect)| mouse_hit(mouse, *rect))
        {
            self.current = *page;
            return vec![];
        }
        let ctx = Ctx {
            store: &self.store,
            can_act: self.can_act(),
        };
        let outcome = self.pages.get_mut(self.current).mouse(mouse, &ctx);
        self.apply_outcome(outcome)
    }

    fn apply_outcome(&mut self, outcome: Outcome) -> Vec<Action> {
        match outcome {
            Outcome::Ignored | Outcome::Handled => vec![],
            Outcome::Run(action) => self.dispatch(action),
            Outcome::Confirm {
                title,
                message,
                action,
            } => {
                self.confirm = Some((ConfirmState::new(title, message), action));
                vec![]
            }
            Outcome::Goto(target) => {
                self.current = match target {
                    Target::Machine => PageId::Machine,
                    Target::Container(_) | Target::Service(_) | Target::Process(_) => {
                        PageId::Workloads
                    }
                };
                self.pages.workloads.focus(&target);
                if target == Target::Machine {
                    // Lands at the top, where Active alarms is.
                    self.pages.machine = Box::new(MachinePage::default());
                }
                vec![]
            }
            Outcome::OpenLogin => {
                self.login = Some(LoginState::new(true));
                vec![]
            }
        }
    }

    /// Does the part of `action` that can't wait for the server, and passes it on.
    fn dispatch(&mut self, action: Action) -> Vec<Action> {
        match &action {
            Action::UpdateSelf => {
                if self.updating {
                    return vec![];
                }
                self.updating = true;
                let mut actions = self.show_toast("Checking for updates…".to_string(), false);
                actions.push(action);
                return actions;
            }
            Action::Pause(monitor) => self.control(*monitor).paused = true,
            Action::Resume(monitor) => self.control(*monitor).paused = false,
            Action::SetInterval(monitor, ms) => self.control(*monitor).interval_ms = *ms,
            // So the next change builds on this one; a failure is undone by the next sync.
            Action::SetThresholds(t) => self.store.thresholds.set(t.clone()),
            Action::SetRefreshMask(m) => self.store.refresh_mask.set(m.clone()),
            Action::Logout => {
                // Only a server that requires sign-in asks again; others stay browsable.
                if self.store.info.auth_enabled {
                    self.login = Some(LoginState::new(false));
                }
                self.authenticated = false;
            }
            _ => {}
        }
        vec![action]
    }

    fn control(&self, monitor: Monitor) -> MutexGuard<'_, PollControl> {
        self.store
            .controls
            .get(monitor)
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn cycle_page(&mut self, forward: bool) {
        let visible: Vec<_> = PageId::ALL
            .into_iter()
            .filter(|p| p.visible(&self.store.info))
            .collect();
        let len = visible.len();
        let at = visible.iter().position(|p| *p == self.current).unwrap_or(0);
        let next = if forward {
            at.saturating_add(1)
        } else {
            at.saturating_add(len.saturating_sub(1))
        };
        if let Some(page) = next.checked_rem(len).and_then(|i| visible.get(i)) {
            self.current = *page;
        }
    }

    /// Only where GETs need a token: without `--enable-auth` they never answer 401, so a
    /// 401 is a command one and always means the session is gone.
    // shortcut: requests are not tagged with the session they left under, so any 401 in the
    // seconds after sign-in is ignored; tag requests if a real expiry in that window matters.
    fn in_login_grace(&self) -> bool {
        self.store.info.auth_enabled && self.last_login.is_some_and(|t| t.elapsed() < LOGIN_GRACE)
    }

    fn note_request_error(&mut self, error: &RequestError) {
        if error.unauthorized && self.login.is_none() && !self.in_login_grace() {
            self.authenticated = false;
            // Without `--enable-auth` the app works signed out, so this can be dismissed.
            self.login = Some(LoginState::new(!self.store.info.auth_enabled));
        }
    }

    fn command_result(
        &mut self,
        label: &'static str,
        result: Result<CommandOutcome, RequestError>,
    ) -> Vec<Action> {
        self.pages.workloads.note_result(label, &result);
        let (text, is_err) = match result {
            Ok(CommandOutcome::Ack) => (format!("{label}: ok"), false),
            Ok(CommandOutcome::KillTree(pids)) => (
                format!("kill-tree: {} process(es) killed", pids.len()),
                false,
            ),
            Err(error) => {
                self.note_request_error(&error);
                (format!("{label} failed: {}", error.message), true)
            }
        };
        self.show_toast(text, is_err)
    }

    /// Shows `text` and returns the action that clears it later.
    fn show_toast(&mut self, text: String, is_err: bool) -> Vec<Action> {
        self.toast_seq = self.toast_seq.saturating_add(1);
        self.toast = Some(Toast {
            seq: self.toast_seq,
            text,
            is_err,
        });
        vec![Action::ExpireToast(self.toast_seq)]
    }

    pub fn render(&mut self, frame: &mut Frame) {
        let area = frame.area();
        self.too_small = area.width < MIN_WIDTH || area.height < MIN_HEIGHT;
        if self.too_small {
            frame.render_widget(
                Paragraph::new(format!(
                    "Window too small, needs at least {MIN_WIDTH}x{MIN_HEIGHT}"
                ))
                .wrap(Wrap { trim: true }),
                area,
            );
            return;
        }
        if let Some(login) = &self.login {
            login.render(frame, area);
            return;
        }
        if let Some((confirm, _)) = &self.confirm {
            confirm.render(frame, area);
            return;
        }

        let [top, pages, rule_above, body, rule_below, bottom] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(area);

        frame.render_widget(Paragraph::new(self.top_line(top.width)), top);
        let page_line = self.page_line(pages);
        frame.render_widget(Paragraph::new(page_line), pages);

        let rule = Paragraph::new(rule(usize::from(area.width)));
        frame.render_widget(rule.clone(), rule_above);
        frame.render_widget(rule, rule_below);

        let ctx = Ctx {
            store: &self.store,
            can_act: self.can_act(),
        };
        let page = self.pages.get_mut(self.current);
        page.render(frame, body, &ctx);
        if self.help_open {
            help::render(frame, body, self.current, page.help());
        }

        let bottom_line = self.bottom_line(bottom.width);
        frame.render_widget(Paragraph::new(bottom_line), bottom);
    }

    fn top_line(&self, width: u16) -> Line<'static> {
        let store = &self.store;
        let (status, color) = if store.offline() {
            ("Offline".to_string(), theme::DANGER)
        } else {
            match store.paused_count() {
                0 => ("Live".to_string(), theme::SUCCESS),
                n => (format!("{n} paused"), theme::WARNING),
            }
        };
        let alarms = match store.active_alarm_count() {
            0 => String::new(),
            1 => format!("{SEPARATOR}1 alarm"),
            n => format!("{SEPARATOR}{n} alarms"),
        };
        let update = store
            .update_available
            .as_ref()
            .map_or_else(String::new, |latest| {
                format!("{SEPARATOR}kwtui {latest} available")
            });

        let mut spans = vec![Span::styled(
            TITLE,
            Style::default()
                .fg(theme::ACCENT)
                .add_modifier(Modifier::BOLD),
        )];
        if let Some(host) = store.hostname() {
            // The hostname gets what's left, so the status always stays on screen.
            let used = format!("{TITLE}{SEPARATOR}{SEPARATOR}{status}{alarms}{update}");
            let room = usize::from(width).saturating_sub(used.chars().count());
            spans.push(Span::raw(format!("{SEPARATOR}{}", one_line(host, room))));
        }
        spans.push(Span::raw(SEPARATOR));
        spans.push(Span::styled(status, Style::default().fg(color)));
        spans.push(Span::styled(
            alarms,
            Style::default()
                .fg(theme::DANGER)
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(update, Style::default().fg(theme::ACCENT)));
        Line::from(spans)
    }

    /// Builds the page line and records where each name lands, for clicks.
    fn page_line(&mut self, area: Rect) -> Line<'static> {
        let short = area.width < SHORT_NAMES_WIDTH;
        let workload_count = attention::build(&self.store).workload_count;
        let mut x = area.x.saturating_add(1);
        let mut spans = vec![Span::raw(" ")];
        self.page_hits.clear();

        for page in PageId::ALL
            .into_iter()
            .filter(|p| p.visible(&self.store.info))
        {
            let label = if short {
                page.short_label()
            } else {
                page.label()
            };
            let name = format!("{} {label}", page.number());
            let count = if page == PageId::Workloads && workload_count > 0 {
                format!(" ({workload_count})")
            } else {
                String::new()
            };
            let width = usize_to_u16_saturating(name.len().saturating_add(count.len()));
            self.page_hits.push((
                page,
                Rect {
                    x,
                    y: area.y,
                    width,
                    height: 1,
                },
            ));
            x = x.saturating_add(width).saturating_add(2);

            let style = if page == self.current {
                Style::default()
                    .fg(theme::ACCENT)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme::TEXT_DIM)
            };
            spans.push(Span::styled(name, style));
            spans.push(Span::styled(count, Style::default().fg(theme::DANGER)));
            spans.push(Span::raw("  "));
        }
        Line::from(spans)
    }

    fn bottom_line(&mut self, width: u16) -> Line<'static> {
        if let Some(toast) = &self.toast {
            let color = if toast.is_err {
                theme::DANGER
            } else {
                theme::SUCCESS
            };
            let room = usize::from(width).saturating_sub(1);
            return Line::from(vec![
                Span::raw(" "),
                Span::styled(one_line(&toast.text, room), Style::default().fg(color)),
            ]);
        }

        let ctx = Ctx {
            store: &self.store,
            can_act: self.can_act(),
        };
        let page = self.pages.get_mut(self.current);
        let (hints, tail) = if self.help_open {
            (vec![Hint("Esc", "close")], vec![])
        } else if page.typing() {
            (page.hints(&ctx), vec![])
        } else {
            (page.hints(&ctx), vec![Hint("?", "help"), Hint("q", "quit")])
        };

        // Whole hints only, dropped from the end; `q quit` is kept when it can be.
        let cost = |h: &Hint| {
            h.0.chars()
                .count()
                .saturating_add(h.1.chars().count())
                .saturating_add(4)
        };
        let mut left = usize::from(width);
        if let Some(quit) = tail.last() {
            left = left.saturating_sub(cost(quit));
        }
        let mut shown = vec![];
        for hint in hints.into_iter().chain(tail.iter().take(1).copied()) {
            let Some(rest) = left.checked_sub(cost(&hint)) else {
                break;
            };
            left = rest;
            shown.push(hint);
        }
        shown.extend(tail.last().copied());
        let hints = shown;

        let mut spans = vec![];
        for Hint(key, what) in hints {
            spans.push(Span::raw(" "));
            spans.push(Span::styled(key, Style::default().fg(theme::ACCENT)));
            spans.push(Span::styled(
                format!(" {what}  "),
                Style::default().fg(theme::TEXT_DIM),
            ));
        }
        Line::from(spans)
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
