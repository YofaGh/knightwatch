use crate::data::{FeedId, Monitor};

/// A failed request, reduced to what the UI needs: text to show, and whether
/// the server answered 401 (so the app can ask the user to sign in).
#[derive(Debug, Clone)]
pub struct RequestError {
    pub message: String,
    pub unauthorized: bool,
}

impl From<Box<dyn std::error::Error>> for RequestError {
    fn from(e: Box<dyn std::error::Error>) -> Self {
        let unauthorized = kw_clients::is_unauthorized(e.as_ref());
        Self {
            unauthorized,
            // The real server's 401 has no body, so its text would be a bare "HTTP 401: ".
            message: if unauthorized {
                "sign-in needed".to_string()
            } else {
                e.to_string()
            },
        }
    }
}

/// Everything that can happen while the app is running, from any source:
/// keyboard/mouse, background pollers, timers, etc.
pub enum AppEvent {
    /// Raw terminal input (key presses, mouse, resize, paste, focus).
    Input(crossterm::event::Event),

    /// A fresh screenshot of every monitor, for the Screens page.
    ScreenImages(Vec<kw_types::api::ScreenshotImage>),

    /// A fresh system resources snapshot.
    SystemSnapshot(Box<kw_types::resources::SystemSnapshot>),

    /// A fresh docker container snapshot.
    DockerContainers(Vec<kw_types::docker::ContainerSnapshot>),

    /// A fresh systemd snapshot.
    SystemdSnapshot(kw_types::systemd::SystemdSnapshot),

    /// A fresh alarm snapshot.
    AlarmSnapshot(kw_types::resources::AlarmSnapshot),

    /// Fresh process trees.
    ProcessTrees(Vec<kw_types::process::ProcessTree>),

    /// A fresh top processes snapshot.
    TopProcesses(Vec<kw_types::process::ProcessSnapshot>),

    /// The newest events, for the overview.
    LatestEvents(Vec<kw_types::event::StoredEvent>),

    /// First page of the Events page, newest first. `generation` identifies
    /// the filter it was requested with so stale pages can be dropped.
    EventsPage {
        generation: u64,
        events: Vec<kw_types::event::StoredEvent>,
    },

    /// Result of asking for events older than the ones already shown.
    OlderEvents {
        generation: u64,
        result: Result<Vec<kw_types::event::StoredEvent>, String>,
    },

    /// A background request failed.
    FetchFailed { feed: FeedId, error: RequestError },

    /// login result from the login screen.
    LoginResult(Result<(), String>),

    /// logout result from the logout action.
    LogoutResult,

    /// Result of any fire-and-forget command (poll pause/resume/interval,
    /// kill, track, ...).
    CommandResult {
        label: &'static str,
        result: Result<CommandOutcome, RequestError>,
    },

    /// result of the shutdown request.
    ShutdownResult(Result<(), String>),

    /// Result of `kwtui update`, run from the Settings page.
    UpdateResult(Result<kw_update::Outcome, String>),

    /// The startup check found a newer kwtui release.
    UpdateAvailable(String),

    /// Sent after a background poll-status check updates a `PollControl`
    /// in place. Carries no data: the shared `PollControl` is already
    /// updated by the time this arrives.
    PollStatusSynced { monitor: Monitor },

    /// A fresh thresholds snapshot, from periodic sync.
    ThresholdsSynced(kw_types::resources::Thresholds),

    /// A fresh refresh-mask snapshot, from periodic sync.
    RefreshMaskSynced(kw_types::resources::RefreshMask),

    /// The toast with this id has been on screen long enough.
    ToastExpired(u64),
}

/// Payload of a completed command. Most are `Ack`; a few endpoints return
/// data the caller needs (e.g. kill-tree reports which pids actually died).
pub enum CommandOutcome {
    Ack,
    /// pids that were actually killed, from `kill_process_tree`.
    KillTree(Vec<u32>),
}
