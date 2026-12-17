use std::{error::Error, future::Future, sync::Arc, time::Duration};
use tokio::sync::mpsc::Sender;

use kw_clients::{ApiClient, HttpError};
use kw_types::{
    event::EventSource,
    history::HistoryQuery,
    process::ProcessSignal,
    resources::{RefreshMask, Thresholds},
    systemd::ServiceAction,
};

use crate::{
    commands::spawn_command,
    data::{FeedId, Monitor},
    events::{AppEvent, CommandOutcome, RequestError},
    pollers::{EVENTS_PAGE_SIZE, history_newest_first},
};

const TOAST_DURATION: Duration = Duration::from_secs(5);
const OLDER_EVENTS_LIMIT: usize = 150;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerAction {
    Start,
    Stop,
    Restart,
    Kill,
    Pause,
    Unpause,
}

impl ContainerAction {
    /// The label its result comes back under.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
            Self::Kill => "kill",
            Self::Pause => "pause-container",
            Self::Unpause => "unpause-container",
        }
    }
}

/// The label a unit action's result comes back under. Each action has its own,
/// and none is a container label, so a result is never filed under another action.
pub const fn service_label(kind: ServiceAction) -> &'static str {
    match kind {
        ServiceAction::Start => "start-unit",
        ServiceAction::Stop => "stop-unit",
        ServiceAction::Restart => "restart-unit",
        ServiceAction::Reload => "reload-unit",
    }
}

/// The label a signal's result comes back under. None is a container label, so
/// a result is never filed under another action.
pub const fn signal_label(signal: ProcessSignal) -> &'static str {
    match signal {
        ProcessSignal::Kill => "kill-process",
        ProcessSignal::Term => "terminate-process",
        ProcessSignal::Interrupt => "interrupt-process",
        ProcessSignal::Stop => "stop-process",
        ProcessSignal::Continue => "continue-process",
    }
}

/// Something the app wants done outside itself. `App` only returns these;
/// `main` runs them, so key handling can be tested without a network.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Container {
        id: String,
        kind: ContainerAction,
    },
    Service {
        unit: String,
        kind: ServiceAction,
    },
    Signal {
        pid: u32,
        signal: ProcessSignal,
    },
    KillTree {
        pid: u32,
    },
    Track {
        pid: u32,
    },
    Untrack {
        pid: u32,
    },
    Pause(Monitor),
    Resume(Monitor),
    SetInterval(Monitor, u64),
    SetThresholds(Thresholds),
    SetRefreshMask(RefreshMask),
    /// The first page for a new source or range, without waiting for the poller.
    LoadEventsPage {
        generation: u64,
        source: Option<EventSource>,
        since: String,
    },
    LoadOlderEvents {
        generation: u64,
        source: Option<EventSource>,
        since: String,
        until: String,
    },
    Login {
        username: String,
        password: String,
    },
    Logout,
    Shutdown,
    /// Update this kwtui binary, not the server.
    UpdateSelf,
    ExpireToast(u64),
}

/// One entry in an item's action list.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionItem {
    pub key: char,
    pub label: &'static str,
    pub risky: bool,
    pub action: Action,
}

/// What the sign-in screen says when the server refuses, in place of `HTTP 401: `.
fn login_error(e: &(dyn Error + 'static)) -> String {
    match e.downcast_ref::<HttpError>().map(|h| h.status) {
        Some(401) => "Wrong username or password".to_string(),
        Some(404) => "No users are set up on this server".to_string(),
        Some(429) => kw_types::socket::AuthFailedReason::TooManyAttempts.to_string(),
        _ => e.to_string(),
    }
}

fn ack<Fut>(tx: &Sender<AppEvent>, label: &'static str, request: Fut)
where
    Fut: Future<Output = Result<(), Box<dyn Error>>> + Send + 'static,
{
    spawn_command(tx.clone(), label, request, |()| CommandOutcome::Ack);
}

/// Runs `action` in the background; its result comes back as an `AppEvent`.
pub fn execute(action: Action, api: &Arc<ApiClient>, tx: &Sender<AppEvent>) {
    let api = api.clone();
    match action {
        Action::Container { id, kind } => container(kind, id, api, tx),
        Action::Service { unit, kind } => ack(tx, service_label(kind), async move {
            api.control_unit(&unit, kind).await
        }),
        Action::Signal { pid, signal } => ack(tx, signal_label(signal), async move {
            api.kill_process(pid, signal).await
        }),
        Action::KillTree { pid } => spawn_command(
            tx.clone(),
            "kill-tree",
            async move { api.kill_process_tree(pid).await },
            CommandOutcome::KillTree,
        ),
        Action::Track { pid } => ack(tx, "track", async move { api.track_pid(pid).await }),
        Action::Untrack { pid } => ack(tx, "untrack", async move { api.untrack_pid(pid).await }),
        Action::Pause(monitor) => ack(tx, "pause", async move {
            match monitor {
                Monitor::Screen => api.screen_capture_poll_pause().await,
                Monitor::Processes => api.process_poll_pause().await,
                Monitor::System => api.resources_poll_pause().await,
                Monitor::Systemd => api.systemd_poll_pause().await,
                Monitor::Docker => api.docker_poll_pause().await,
            }
        }),
        Action::Resume(monitor) => ack(tx, "resume", async move {
            match monitor {
                Monitor::Screen => api.screen_capture_poll_resume().await,
                Monitor::Processes => api.process_poll_resume().await,
                Monitor::System => api.resources_poll_resume().await,
                Monitor::Systemd => api.systemd_poll_resume().await,
                Monitor::Docker => api.docker_poll_resume().await,
            }
        }),
        Action::SetInterval(monitor, ms) => ack(tx, "interval", async move {
            match monitor {
                Monitor::Screen => api.screen_capture_interval(ms).await,
                Monitor::Processes => api.process_poll_interval(ms).await,
                Monitor::System => api.resources_poll_interval(ms).await,
                Monitor::Systemd => api.systemd_poll_interval(ms).await,
                Monitor::Docker => api.docker_poll_interval(ms).await,
            }
        }),
        Action::SetThresholds(t) => ack(tx, "thresholds", async move {
            api.set_thresholds(t.cpu_warn, t.memory_warn, t.disk_warn, t.battery_low)
                .await
        }),
        Action::SetRefreshMask(m) => ack(tx, "refresh-mask", async move {
            api.set_refresh_mask(m.cpu, m.memory, m.disks, m.networks, m.temperatures, m.gpus)
                .await
        }),
        Action::LoadEventsPage {
            generation,
            source,
            since,
        } => {
            let tx = tx.clone();
            tokio::spawn(async move {
                // Same query as the poller's, and a failure is reported the same way.
                let query = HistoryQuery {
                    since: Some(since),
                    source,
                    limit: Some(EVENTS_PAGE_SIZE),
                    ..HistoryQuery::default()
                };
                let event = match history_newest_first(&api, &query).await {
                    Ok(events) => AppEvent::EventsPage { generation, events },
                    Err(e) => AppEvent::FetchFailed {
                        feed: FeedId::Events,
                        error: RequestError::from(e),
                    },
                };
                let _ = tx.send(event).await;
            });
        }
        Action::LoadOlderEvents {
            generation,
            source,
            since,
            until,
        } => {
            let tx = tx.clone();
            tokio::spawn(async move {
                let query = HistoryQuery {
                    since: Some(since),
                    until: Some(until),
                    source,
                    limit: Some(OLDER_EVENTS_LIMIT),
                    ..HistoryQuery::default()
                };
                let result = history_newest_first(&api, &query)
                    .await
                    .map_err(|e| e.to_string());
                let _ = tx.send(AppEvent::OlderEvents { generation, result }).await;
            });
        }
        Action::Login { username, password } => {
            let tx = tx.clone();
            tokio::spawn(async move {
                let result = api
                    .login(username, password)
                    .await
                    .map(|_| ())
                    .map_err(|e| login_error(e.as_ref()));
                let _ = tx.send(AppEvent::LoginResult(result)).await;
            });
        }
        Action::Logout => {
            let tx = tx.clone();
            tokio::spawn(async move {
                // The sign-in screen is already up, so the result is dropped. `logout`
                // clears the token only after the POST succeeds: if it fails, this
                // client keeps the old token and the server's session stays open.
                let _ = api.logout().await;
                let _ = tx.send(AppEvent::LogoutResult).await;
            });
        }
        Action::Shutdown => {
            let tx = tx.clone();
            tokio::spawn(async move {
                let result = api.shutdown().await.map(|_| ()).map_err(|e| e.to_string());
                let _ = tx.send(AppEvent::ShutdownResult(result)).await;
            });
        }
        Action::UpdateSelf => {
            let tx = tx.clone();
            tokio::spawn(async move {
                let result = kw_update::update(&crate::PACKAGE)
                    .await
                    .map_err(|e| e.to_string());
                let _ = tx.send(AppEvent::UpdateResult(result)).await;
            });
        }
        Action::ExpireToast(seq) => {
            let tx = tx.clone();
            tokio::spawn(async move {
                tokio::time::sleep(TOAST_DURATION).await;
                let _ = tx.send(AppEvent::ToastExpired(seq)).await;
            });
        }
    }
}

/// Asks GitHub once whether a newer kwtui exists; says nothing when it can't.
pub fn spawn_update_check(tx: &Sender<AppEvent>) {
    if std::env::var_os("KW_NO_UPDATE_CHECK").is_some() {
        return;
    }
    let tx = tx.clone();
    tokio::spawn(async move {
        if let Ok(Some(latest)) = kw_update::check(&crate::PACKAGE).await {
            let _ = tx.send(AppEvent::UpdateAvailable(latest)).await;
        }
    });
}

fn container(kind: ContainerAction, id: String, api: Arc<ApiClient>, tx: &Sender<AppEvent>) {
    match kind {
        ContainerAction::Start => ack(
            tx,
            kind.label(),
            async move { api.start_container(&id).await },
        ),
        ContainerAction::Stop => ack(tx, kind.label(), async move {
            api.stop_container(&id, None).await
        }),
        ContainerAction::Restart => ack(tx, kind.label(), async move {
            api.restart_container(&id, None).await
        }),
        ContainerAction::Kill => ack(tx, kind.label(), async move {
            api.kill_container(&id, None).await
        }),
        ContainerAction::Pause => ack(
            tx,
            kind.label(),
            async move { api.pause_container(&id).await },
        ),
        ContainerAction::Unpause => {
            ack(
                tx,
                kind.label(),
                async move { api.unpause_container(&id).await },
            );
        }
    }
}

#[cfg(test)]
#[path = "actions_tests.rs"]
mod tests;
