use std::{
    future::Future,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};
use tokio::sync::mpsc::Sender;

use kw_clients::ApiClient;
use kw_types::{
    event::{EventSource, StoredEvent},
    history::HistoryQuery,
    process::ProcessesSortKey,
};

use crate::{
    data::{Controls, FeedId, Monitor, Wanted},
    events::{AppEvent, RequestError},
    utils::{iso_utc, newest_first},
};

const NOT_WANTED_RECHECK: Duration = Duration::from_millis(100);
const PAUSED_RECHECK: Duration = Duration::from_millis(250);
const STATUS_SYNC_INTERVAL: Duration = Duration::from_secs(5);
const SLOW_INTERVAL: Duration = Duration::from_secs(10);

/// Local pacing state for one poller, shared between the poller task and
/// the UI. Flipping either field here takes effect on the poller's next
/// loop iteration — no restart, no request needed.
#[derive(Clone, Copy)]
pub struct PollControl {
    pub paused: bool,
    pub interval_ms: u64,
}

impl PollControl {
    pub const fn new(interval_ms: u64) -> Self {
        Self {
            paused: false,
            interval_ms,
        }
    }
    pub fn new_arc(interval_ms: u64) -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self::new(interval_ms)))
    }
}

/// Which processes the Top poller asks for; the Processes page edits it.
#[derive(Clone, Copy)]
pub struct TopConfig {
    pub sort: ProcessesSortKey,
    pub limit: Option<usize>,
}

impl Default for TopConfig {
    fn default() -> Self {
        Self {
            sort: ProcessesSortKey::Cpu,
            limit: Some(5),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventsRange {
    Hour,
    Day,
    Week,
    Month,
}

impl EventsRange {
    pub const fn seconds(self) -> u64 {
        match self {
            Self::Hour => 3_600,
            Self::Day => 86_400,
            Self::Week => 604_800,
            Self::Month => 2_592_000,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Hour => "1h",
            Self::Day => "24h",
            Self::Week => "7d",
            Self::Month => "30d",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Hour => Self::Day,
            Self::Day => Self::Week,
            Self::Week => Self::Month,
            Self::Month => Self::Hour,
        }
    }
}

/// Asks `/history` and returns the events newest first. Every events request goes through
/// here, because the server answers oldest first and a missed sort shows up as a reversed list.
pub async fn history_newest_first(
    api: &ApiClient,
    query: &HistoryQuery,
) -> Result<Vec<StoredEvent>, Box<dyn std::error::Error>> {
    api.history(query).await.map(newest_first)
}

/// Events a first page asks for.
pub const EVENTS_PAGE_SIZE: usize = 100;

/// The start of `range`, as the Events poller and the page both ask the server for it.
pub fn events_since(range: EventsRange) -> String {
    // A wrong clock can't underflow: clamp to the epoch.
    let since = SystemTime::now()
        .checked_sub(Duration::from_secs(range.seconds()))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    iso_utc(since)
}

/// The filter the Events poller uses. Bump `generation` on every change so
/// pages that arrive for an older filter can be told apart and dropped.
pub struct EventsQuery {
    pub source: Option<EventSource>,
    pub range: EventsRange,
    pub generation: u64,
}

/// Calls `fetch` and forwards what it produces to `tx` while this poller is
/// wanted. Fetches first, then sleeps, so data arrives at once.
/// - not wanted: nothing is fetched; re-checked every 100 ms.
/// - not paused: fetch every interval.
/// - paused: fetch once after each switch from not wanted to wanted (or once
///   at start when there is no gate), then wait for a resume. Failing
///   counts as not having fetched, so it is tried again.
///
/// A failed fetch is reported as `FetchFailed`; the loop keeps going.
async fn run_poller_loop<F, Fut>(
    tx: Sender<AppEvent>,
    feed: FeedId,
    control: Arc<Mutex<PollControl>>,
    wanted: Option<Arc<AtomicBool>>,
    mut fetch: F,
) where
    F: FnMut() -> Fut + Send,
    Fut: Future<Output = Result<AppEvent, RequestError>> + Send,
{
    let mut fetched_since_opening = false;
    loop {
        if !wanted.as_ref().is_none_or(|w| w.load(Ordering::Relaxed)) {
            fetched_since_opening = false;
            tokio::time::sleep(NOT_WANTED_RECHECK).await;
            continue;
        }
        let PollControl {
            paused,
            interval_ms,
        } = *control
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if paused && fetched_since_opening {
            tokio::time::sleep(PAUSED_RECHECK).await;
            continue;
        }
        let result = fetch().await;
        // Only a success counts, so a paused monitor whose fetch failed tries again.
        fetched_since_opening = result.is_ok();
        let event = result.unwrap_or_else(|error| AppEvent::FetchFailed { feed, error });
        if tx.send(event).await.is_err() {
            break;
        }
        // A failed fetch while paused waits a full interval, or it would retry four times a second.
        tokio::time::sleep(if paused && fetched_since_opening {
            PAUSED_RECHECK
        } else {
            Duration::from_millis(interval_ms)
        })
        .await;
    }
}

fn spawn_poller<F, Fut>(
    tx: Sender<AppEvent>,
    feed: FeedId,
    control: Arc<Mutex<PollControl>>,
    wanted: Option<Arc<AtomicBool>>,
    fetch: F,
) where
    F: FnMut() -> Fut + Send + 'static,
    Fut: Future<Output = Result<AppEvent, RequestError>> + Send + 'static,
{
    tokio::spawn(run_poller_loop(tx, feed, control, wanted, fetch));
}

/// `spawn_poller` for the common case: one API call whose Ok value maps
/// straight to an event.
fn spawn_api_poller<T, Fut>(
    tx: Sender<AppEvent>,
    feed: FeedId,
    control: Arc<Mutex<PollControl>>,
    wanted: Option<Arc<AtomicBool>>,
    call: impl Fn() -> Fut + Send + 'static,
    event: fn(T) -> AppEvent,
) where
    T: Send + 'static,
    Fut: Future<Output = Result<T, Box<dyn std::error::Error>>> + Send + 'static,
{
    spawn_poller(tx, feed, control, wanted, move || {
        let request = call();
        async move { request.await.map(event).map_err(RequestError::from) }
    });
}

/// Periodically fetches server-side poll status for one monitor and syncs it
/// into the shared `PollControl` in place, so pause/resume/interval changes
/// made elsewhere (another client, a server-side default) are reflected
/// here too. Runs an immediate check on startup, then every `check_interval`.
fn spawn_poll_status_sync<F, Fut>(
    tx: Sender<AppEvent>,
    monitor: Monitor,
    control: Arc<Mutex<PollControl>>,
    check_interval: Duration,
    mut fetch_status: F,
) where
    F: FnMut() -> Fut + Send + 'static,
    Fut: Future<Output = Result<kw_types::polling::PollStatus, RequestError>> + Send + 'static,
{
    tokio::spawn(async move {
        loop {
            let event = match fetch_status().await {
                Ok(status) => {
                    {
                        let mut ctrl = control
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        ctrl.paused = status.paused;
                        ctrl.interval_ms = u64::try_from(status.interval).unwrap_or(u64::MAX);
                    }
                    AppEvent::PollStatusSynced { monitor }
                }
                Err(error) => AppEvent::FetchFailed {
                    feed: FeedId::PollStatus(monitor),
                    error,
                },
            };
            if tx.send(event).await.is_err() {
                break;
            }
            tokio::time::sleep(check_interval).await;
        }
    });
}

/// Periodically fetches some value from the server and forwards it as an
/// `AppEvent`, so settings changed elsewhere are reflected here too. Runs an
/// immediate fetch on startup, then every `interval`; never paused or gated.
fn spawn_value_sync<T, Fut>(
    tx: Sender<AppEvent>,
    feed: FeedId,
    interval: Duration,
    call: impl Fn() -> Fut + Send + 'static,
    event: fn(T) -> AppEvent,
) where
    T: Send + 'static,
    Fut: Future<Output = Result<T, Box<dyn std::error::Error>>> + Send + 'static,
{
    let control = PollControl::new_arc(u64::try_from(interval.as_millis()).unwrap_or(u64::MAX));
    spawn_api_poller(tx, feed, control, None, call, event);
}

pub fn spawn_input(tx: Sender<AppEvent>) {
    tokio::spawn(async move {
        let mut stream = crossterm::event::EventStream::new();
        while let Some(Ok(event)) = futures::StreamExt::next(&mut stream).await {
            if tx.send(AppEvent::Input(event)).await.is_err() {
                break;
            }
        }
    });
}

/// Starts every poller the server's `info` allows, under the same conditions
/// the old `App::new` used, plus the gated Screens, Top and events pollers.
/// Gated pollers only fetch while their `wanted` flag is set.
pub fn spawn_all(
    info: &kw_types::Info,
    controls: &Controls,
    wanted: &Wanted,
    top: Arc<Mutex<TopConfig>>,
    events: Arc<Mutex<EventsQuery>>,
    api: Arc<ApiClient>,
    tx: Sender<AppEvent>,
) {
    let ctl = |m: Monitor| controls.get(m).clone();

    spawn_input(tx.clone());

    if Monitor::Screen.enabled(info) {
        let a = api.clone();
        spawn_api_poller(
            tx.clone(),
            FeedId::Screens,
            ctl(Monitor::Screen),
            Some(wanted.screens.clone()),
            move || {
                let a = a.clone();
                async move { a.screenshot().await.map(|r| r.screens) }
            },
            AppEvent::ScreenImages,
        );
        let a = api.clone();
        spawn_poll_status_sync(
            tx.clone(),
            Monitor::Screen,
            ctl(Monitor::Screen),
            STATUS_SYNC_INTERVAL,
            move || {
                let a = a.clone();
                async move {
                    a.screen_capture_poll_status()
                        .await
                        .map_err(RequestError::from)
                }
            },
        );
    }

    if Monitor::Processes.enabled(info) {
        // Trees and Top share the Processes control, as before.
        if !info.pid.is_empty() || info.allow_process_commands {
            let a = api.clone();
            spawn_api_poller(
                tx.clone(),
                FeedId::Trees,
                ctl(Monitor::Processes),
                None,
                move || {
                    let a = a.clone();
                    async move { a.process_trees().await }
                },
                AppEvent::ProcessTrees,
            );
        }
        if info.top_processes {
            let a = api.clone();
            spawn_api_poller(
                tx.clone(),
                FeedId::Top,
                ctl(Monitor::Processes),
                Some(wanted.top.clone()),
                move || {
                    let a = a.clone();
                    let cfg = *top
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    async move { a.top_processes(cfg.sort, cfg.limit).await }
                },
                AppEvent::TopProcesses,
            );
        }
        let a = api.clone();
        spawn_poll_status_sync(
            tx.clone(),
            Monitor::Processes,
            ctl(Monitor::Processes),
            STATUS_SYNC_INTERVAL,
            move || {
                let a = a.clone();
                async move {
                    a.process_tracker_poll_status()
                        .await
                        .map_err(RequestError::from)
                }
            },
        );
    }

    if info.system_resources {
        let a = api.clone();
        spawn_api_poller(
            tx.clone(),
            FeedId::System,
            ctl(Monitor::System),
            None,
            move || {
                let a = a.clone();
                async move { a.system_snapshot().await }
            },
            |s| AppEvent::SystemSnapshot(Box::new(s)),
        );
        let a = api.clone();
        spawn_poll_status_sync(
            tx.clone(),
            Monitor::System,
            ctl(Monitor::System),
            STATUS_SYNC_INTERVAL,
            move || {
                let a = a.clone();
                async move {
                    a.system_resources_poll_status()
                        .await
                        .map_err(RequestError::from)
                }
            },
        );
        let a = api.clone();
        spawn_value_sync(
            tx.clone(),
            FeedId::Alarms,
            SLOW_INTERVAL,
            move || {
                let a = a.clone();
                async move { a.alarms().await }
            },
            AppEvent::AlarmSnapshot,
        );
        let a = api.clone();
        spawn_value_sync(
            tx.clone(),
            FeedId::Thresholds,
            STATUS_SYNC_INTERVAL,
            move || {
                let a = a.clone();
                async move { a.system_resources_thresholds().await }
            },
            AppEvent::ThresholdsSynced,
        );
        let a = api.clone();
        spawn_value_sync(
            tx.clone(),
            FeedId::RefreshMask,
            STATUS_SYNC_INTERVAL,
            move || {
                let a = a.clone();
                async move { a.system_resources_refresh_mask().await }
            },
            AppEvent::RefreshMaskSynced,
        );
    }

    if info.systemd {
        let a = api.clone();
        spawn_api_poller(
            tx.clone(),
            FeedId::Systemd,
            ctl(Monitor::Systemd),
            None,
            move || {
                let a = a.clone();
                async move { a.systemd_snapshot().await }
            },
            AppEvent::SystemdSnapshot,
        );
        let a = api.clone();
        spawn_poll_status_sync(
            tx.clone(),
            Monitor::Systemd,
            ctl(Monitor::Systemd),
            STATUS_SYNC_INTERVAL,
            move || {
                let a = a.clone();
                async move { a.systemd_poll_status().await.map_err(RequestError::from) }
            },
        );
    }

    if info.docker {
        let a = api.clone();
        spawn_api_poller(
            tx.clone(),
            FeedId::Containers,
            ctl(Monitor::Docker),
            None,
            move || {
                let a = a.clone();
                async move { a.docker_containers().await }
            },
            AppEvent::DockerContainers,
        );
        let a = api.clone();
        spawn_poll_status_sync(
            tx.clone(),
            Monitor::Docker,
            ctl(Monitor::Docker),
            STATUS_SYNC_INTERVAL,
            move || {
                let a = a.clone();
                async move {
                    a.docker_tracker_poll_status()
                        .await
                        .map_err(RequestError::from)
                }
            },
        );
    }

    // Events come from /history, which has no monitor of its own. The
    // control is only a 10 s interval: never paused.
    let a = api.clone();
    spawn_api_poller(
        tx.clone(),
        FeedId::LatestEvents,
        PollControl::new_arc(10_000),
        Some(wanted.latest_events.clone()),
        move || {
            let a = a.clone();
            async move {
                history_newest_first(
                    &a,
                    &HistoryQuery {
                        limit: Some(20),
                        ..HistoryQuery::default()
                    },
                )
                .await
            }
        },
        AppEvent::LatestEvents,
    );
    spawn_api_poller(
        tx,
        FeedId::Events,
        PollControl::new_arc(10_000),
        Some(wanted.events.clone()),
        move || {
            let (source, range, generation) = {
                let q = events
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                (q.source, q.range, q.generation)
            };
            // No `until`: the newest page. The server answers oldest first, so it is sorted.
            let query = HistoryQuery {
                since: Some(events_since(range)),
                source,
                limit: Some(EVENTS_PAGE_SIZE),
                ..HistoryQuery::default()
            };
            let a = api.clone();
            async move {
                history_newest_first(&a, &query)
                    .await
                    .map(|events| (generation, events))
            }
        },
        |(generation, events)| AppEvent::EventsPage { generation, events },
    );
}

#[cfg(test)]
#[path = "pollers_tests.rs"]
mod tests;
