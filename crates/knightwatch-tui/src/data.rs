use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::Instant,
};

use kw_types::{
    Info,
    docker::ContainerSnapshot,
    event::StoredEvent,
    process::{ProcessSnapshot, ProcessTree},
    resources::{AlarmSnapshot, RefreshMask, SystemSnapshot, Thresholds},
    systemd::SystemdSnapshot,
};
use kw_utils::conv;

use crate::{events::AppEvent, pollers::PollControl};

/// How many points the CPU and memory sparklines keep.
pub const HISTORY_LEN: usize = 90;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Monitor {
    Screen,
    Processes,
    System,
    Systemd,
    Docker,
}

impl Monitor {
    pub const ALL: [Self; 5] = [
        Self::Screen,
        Self::Processes,
        Self::System,
        Self::Systemd,
        Self::Docker,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Screen => "Screens",
            Self::Processes => "Processes",
            Self::System => "System",
            Self::Systemd => "Services",
            Self::Docker => "Containers",
        }
    }

    pub const fn enabled(self, info: &Info) -> bool {
        match self {
            Self::Screen => !info.blind,
            Self::Processes => {
                !info.pid.is_empty() || info.allow_process_commands || info.top_processes
            }
            Self::System => info.system_resources,
            Self::Systemd => info.systemd,
            Self::Docker => info.docker,
        }
    }

    pub const fn commands_allowed(self, info: &Info) -> bool {
        match self {
            Self::Screen => info.allow_screen_commands,
            Self::Processes => info.allow_process_commands,
            Self::System => info.allow_system_resources_commands,
            Self::Systemd => info.allow_systemd_commands,
            Self::Docker => info.allow_docker_commands,
        }
    }
}

/// Names one background request, so a failure can be filed on the right `Feed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedId {
    Screens,
    Trees,
    Top,
    System,
    Systemd,
    Containers,
    Alarms,
    Thresholds,
    RefreshMask,
    LatestEvents,
    Events,
    PollStatus(Monitor),
}

/// Last good value of one request, plus whether the latest attempt failed.
#[derive(Debug)]
pub struct Feed<T> {
    pub value: Option<T>,
    pub last_ok: Option<Instant>,
    pub error: Option<String>,
}

impl<T> Default for Feed<T> {
    fn default() -> Self {
        Self {
            value: None,
            last_ok: None,
            error: None,
        }
    }
}

impl<T> Feed<T> {
    pub fn set(&mut self, value: T) {
        self.value = Some(value);
        self.last_ok = Some(Instant::now());
        self.error = None;
    }

    /// Keeps the last value so the page can show it as stale.
    pub fn fail(&mut self, error: String) {
        self.error = Some(error);
    }

    pub fn clear_error(&mut self) {
        self.error = None;
    }

    const fn attempted(&self) -> bool {
        self.last_ok.is_some() || self.error.is_some()
    }
}

/// One shared pacing state per monitor, read by both pollers and the UI.
pub struct Controls {
    screen: Arc<Mutex<PollControl>>,
    processes: Arc<Mutex<PollControl>>,
    system: Arc<Mutex<PollControl>>,
    systemd: Arc<Mutex<PollControl>>,
    docker: Arc<Mutex<PollControl>>,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            screen: PollControl::new_arc(5000),
            processes: PollControl::new_arc(2000),
            system: PollControl::new_arc(1000),
            systemd: PollControl::new_arc(5000),
            docker: PollControl::new_arc(5000),
        }
    }
}

impl Controls {
    pub const fn get(&self, monitor: Monitor) -> &Arc<Mutex<PollControl>> {
        match monitor {
            Monitor::Screen => &self.screen,
            Monitor::Processes => &self.processes,
            Monitor::System => &self.system,
            Monitor::Systemd => &self.systemd,
            Monitor::Docker => &self.docker,
        }
    }
}

/// Which gated pollers currently have a page that wants their data.
#[derive(Default, Clone)]
pub struct Wanted {
    pub screens: Arc<AtomicBool>,
    pub top: Arc<AtomicBool>,
    pub events: Arc<AtomicBool>,
    pub latest_events: Arc<AtomicBool>,
}

pub struct Store {
    pub info: Info,
    pub controls: Controls,
    pub system: Feed<SystemSnapshot>,
    pub alarms: Feed<AlarmSnapshot>,
    pub thresholds: Feed<Thresholds>,
    pub refresh_mask: Feed<RefreshMask>,
    pub systemd: Feed<SystemdSnapshot>,
    pub containers: Feed<Vec<ContainerSnapshot>>,
    pub trees: Feed<Vec<ProcessTree>>,
    pub top: Feed<Vec<ProcessSnapshot>>,
    pub latest_events: Feed<Vec<StoredEvent>>,
    /// Screen images are not kept here: the Screens page decodes and owns them.
    pub screens_status: Feed<()>,
    /// The Events page owns the list; this only tracks whether fetching works.
    pub events_status: Feed<()>,
    screen_poll: Feed<()>,
    processes_poll: Feed<()>,
    system_poll: Feed<()>,
    systemd_poll: Feed<()>,
    docker_poll: Feed<()>,
    pub cpu_history: VecDeque<u64>,
    pub mem_history: VecDeque<u64>,
    /// A newer kwtui release, from the startup check; cleared once updated.
    pub update_available: Option<String>,
}

fn push_history(history: &mut VecDeque<u64>, value: f32) {
    if history.len() == HISTORY_LEN {
        history.pop_front();
    }
    history.push_back(conv::f32_to_u64_saturating(value.round().clamp(0.0, 100.0)));
}

impl Store {
    pub fn new(info: Info, controls: Controls) -> Self {
        Self {
            info,
            controls,
            system: Feed::default(),
            alarms: Feed::default(),
            thresholds: Feed::default(),
            refresh_mask: Feed::default(),
            systemd: Feed::default(),
            containers: Feed::default(),
            trees: Feed::default(),
            top: Feed::default(),
            latest_events: Feed::default(),
            screens_status: Feed::default(),
            events_status: Feed::default(),
            screen_poll: Feed::default(),
            processes_poll: Feed::default(),
            system_poll: Feed::default(),
            systemd_poll: Feed::default(),
            docker_poll: Feed::default(),
            cpu_history: VecDeque::with_capacity(HISTORY_LEN),
            mem_history: VecDeque::with_capacity(HISTORY_LEN),
            update_available: None,
        }
    }

    pub const fn poll_status(&self, monitor: Monitor) -> &Feed<()> {
        match monitor {
            Monitor::Screen => &self.screen_poll,
            Monitor::Processes => &self.processes_poll,
            Monitor::System => &self.system_poll,
            Monitor::Systemd => &self.systemd_poll,
            Monitor::Docker => &self.docker_poll,
        }
    }

    const fn poll_status_mut(&mut self, monitor: Monitor) -> &mut Feed<()> {
        match monitor {
            Monitor::Screen => &mut self.screen_poll,
            Monitor::Processes => &mut self.processes_poll,
            Monitor::System => &mut self.system_poll,
            Monitor::Systemd => &mut self.systemd_poll,
            Monitor::Docker => &mut self.docker_poll,
        }
    }

    /// Forgets every failure, so feeds that never worked read as waiting again.
    /// Used after signing in, when what failed was only the missing session.
    pub fn clear_errors(&mut self) {
        self.system.clear_error();
        self.alarms.clear_error();
        self.thresholds.clear_error();
        self.refresh_mask.clear_error();
        self.systemd.clear_error();
        self.containers.clear_error();
        self.trees.clear_error();
        self.top.clear_error();
        self.latest_events.clear_error();
        self.screens_status.clear_error();
        self.events_status.clear_error();
        self.screen_poll.clear_error();
        self.processes_poll.clear_error();
        self.system_poll.clear_error();
        self.systemd_poll.clear_error();
        self.docker_poll.clear_error();
    }

    /// Files a data event into its feed.
    pub fn apply(&mut self, event: &AppEvent) {
        match event {
            AppEvent::UpdateAvailable(latest) => self.update_available = Some(latest.clone()),
            AppEvent::UpdateResult(Ok(_)) => self.update_available = None,
            AppEvent::ScreenImages(_) => self.screens_status.set(()),
            AppEvent::SystemSnapshot(snap) => {
                push_history(&mut self.cpu_history, snap.cpu.usage_percent);
                push_history(&mut self.mem_history, snap.memory.used_percent);
                self.system.set(snap.as_ref().clone());
            }
            AppEvent::DockerContainers(v) => self.containers.set(v.clone()),
            AppEvent::SystemdSnapshot(s) => self.systemd.set(s.clone()),
            AppEvent::AlarmSnapshot(a) => self.alarms.set(a.clone()),
            AppEvent::ProcessTrees(v) => self.trees.set(v.clone()),
            AppEvent::TopProcesses(v) => self.top.set(v.clone()),
            AppEvent::LatestEvents(v) => self.latest_events.set(v.clone()),
            AppEvent::EventsPage { .. } => self.events_status.set(()),
            AppEvent::ThresholdsSynced(t) => self.thresholds.set(t.clone()),
            AppEvent::RefreshMaskSynced(m) => self.refresh_mask.set(m.clone()),
            AppEvent::PollStatusSynced { monitor } => self.poll_status_mut(*monitor).set(()),
            AppEvent::FetchFailed { feed, error } => {
                let message = error.message.clone();
                match feed {
                    FeedId::Screens => self.screens_status.fail(message),
                    FeedId::Trees => self.trees.fail(message),
                    FeedId::Top => self.top.fail(message),
                    FeedId::System => self.system.fail(message),
                    FeedId::Systemd => self.systemd.fail(message),
                    FeedId::Containers => self.containers.fail(message),
                    FeedId::Alarms => self.alarms.fail(message),
                    FeedId::Thresholds => self.thresholds.fail(message),
                    FeedId::RefreshMask => self.refresh_mask.fail(message),
                    FeedId::LatestEvents => self.latest_events.fail(message),
                    FeedId::Events => self.events_status.fail(message),
                    FeedId::PollStatus(m) => self.poll_status_mut(*m).fail(message),
                }
            }
            _ => {}
        }
    }

    pub fn paused(&self, monitor: Monitor) -> bool {
        self.controls
            .get(monitor)
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .paused
    }

    /// Enabled monitors the user has paused.
    pub fn paused_count(&self) -> usize {
        Monitor::ALL
            .into_iter()
            .filter(|m| m.enabled(&self.info) && self.paused(*m))
            .count()
    }

    /// True when the server looks unreachable: the latest request to every
    /// enabled monitor failed. A paused monitor's data feeds are skipped
    /// (nothing refreshes them), as are page-gated feeds (Screens, Top) and feeds never asked yet; its poll-status
    /// check still counts because that one never pauses.
    pub fn offline(&self) -> bool {
        // (attempted, failed) per feed.
        const fn st<T>(f: &Feed<T>) -> (bool, bool) {
            (f.attempted(), f.error.is_some())
        }
        let mut states = vec![];
        for m in Monitor::ALL.into_iter().filter(|m| m.enabled(&self.info)) {
            states.push(st(self.poll_status(m)));
            if self.paused(m) {
                continue;
            }
            match m {
                // Screens and Top are gated on their page: they go stale when it
                // closes, so only the always-running poll-status feed speaks for them.
                Monitor::Screen => {}
                Monitor::Processes => states.push(st(&self.trees)),
                Monitor::System => states.push(st(&self.system)),
                Monitor::Systemd => states.push(st(&self.systemd)),
                Monitor::Docker => states.push(st(&self.containers)),
            }
        }
        let mut asked = states
            .into_iter()
            .filter(|(attempted, _)| *attempted)
            .peekable();
        asked.peek().is_some() && asked.all(|(_, failed)| failed)
    }

    pub fn hostname(&self) -> Option<&str> {
        self.system.value.as_ref()?.host.hostname.as_deref()
    }

    pub fn active_alarm_count(&self) -> usize {
        let Some(a) = &self.alarms.value else {
            return 0;
        };
        [&a.cpu, &a.memory, &a.battery_low]
            .into_iter()
            .chain(a.disks.iter().map(|(_, s)| s))
            .filter(|s| s.active)
            .count()
    }
}

#[cfg(test)]
#[path = "data_tests.rs"]
mod tests;
