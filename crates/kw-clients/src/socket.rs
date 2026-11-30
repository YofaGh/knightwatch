use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{
        TcpStream,
        tcp::{OwnedReadHalf, OwnedWriteHalf},
    },
    sync::{Mutex, broadcast, oneshot},
    task::JoinHandle,
};

use kw_types::{
    Info,
    docker::{ContainerSnapshot, DockerSortKey},
    event::StoredEvent,
    history::HistoryQuery,
    polling::PollStatus,
    process::{ProcessSignal, ProcessSnapshot, ProcessStatus, ProcessTree, ProcessesSortKey},
    resources::{
        AlarmSnapshot, BatterySnapshot, CpuSnapshot, DiskSnapshot, GpuSnapshot, HostInfo,
        MemorySnapshot, NetworkSnapshot, RefreshMask, SystemSnapshot, ThermalSnapshot, Thresholds,
    },
    screen::Screenshot,
    socket::{
        AuthFailedReason, Frame, SocketAction, SocketCommand, SocketCommandResponse, SocketMessage,
        SocketQuery, SocketQueryResponse,
    },
    systemd::{ServiceAction, SystemdSnapshot, UnitActiveState, UnitSnapshot},
};

type Result<T, E = Box<dyn std::error::Error + Send + Sync>> = std::result::Result<T, E>;

// Larger than the server's 16 MiB cap: the server is trusted and replies like Screenshots can be large.
const MAX_FRAME_LEN: usize = 256 * 1024 * 1024;
/// The server's own cap (`knightwatch::socket::framing::MAX_FRAME_LEN`); it drops bigger frames.
const MAX_SEND_LEN: usize = 16 * 1024 * 1024;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const EVENT_CAPACITY: usize = 256;

type BoxedError = Box<dyn std::error::Error + Send + Sync>;

fn unexpected_query(response: SocketQueryResponse) -> BoxedError {
    Box::new(SocketClientError::UnexpectedResponse(
        SocketMessage::QueryResponse { response },
    ))
}

fn unexpected_command(response: SocketCommandResponse) -> BoxedError {
    Box::new(SocketClientError::UnexpectedResponse(
        SocketMessage::CommandResponse {
            success: true,
            err: None,
            response,
        },
    ))
}

/// Expands one typed method: `query`/`command`, name and args, return type, request
/// expression, and `response pattern => value`. Any other reply is `UnexpectedResponse`.
macro_rules! typed {
    (query $name:ident($($arg:ident: $ty:ty),*) -> $ret:ty, $req:expr, $pat:pat => $val:expr) => {
        #[doc = concat!("Runs the `", stringify!($name), "` query.")]
        ///
        /// # Errors
        /// Any `query` error, or `UnexpectedResponse` if the reply is a different query response.
        pub async fn $name(&self, $($arg: $ty),*) -> Result<$ret> {
            match self.query($req).await? {
                $pat => Ok($val),
                other => Err(unexpected_query(other)),
            }
        }
    };
    (command $name:ident($($arg:ident: $ty:ty),*) -> $ret:ty, $req:expr, $pat:pat => $val:expr) => {
        #[doc = concat!("Runs the `", stringify!($name), "` command.")]
        ///
        /// # Errors
        /// Any `command` error, or `UnexpectedResponse` if the reply is a different command response.
        pub async fn $name(&self, $($arg: $ty),*) -> Result<$ret> {
            match self.command($req).await? {
                $pat => Ok($val),
                other => Err(unexpected_command(other)),
            }
        }
    };
}

/// Errors specific to socket client requests (distinct from I/O / (de)serialization
/// errors, which just bubble up as-is through `Result`'s boxed error).
#[derive(Debug)]
#[allow(
    clippy::large_enum_variant,
    reason = "only ever returned boxed, as `Box<dyn Error>`"
)]
pub enum SocketClientError {
    ConnectionClosed,
    Timeout,
    Unauthorized,
    AuthFailed(AuthFailedReason),
    CommandFailed(String),
    InvalidMessage,
    UnexpectedResponse(SocketMessage),
}

impl std::fmt::Display for SocketClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::ConnectionClosed => write!(f, "connection closed"),
            Self::Timeout => write!(f, "request timed out"),
            Self::Unauthorized => write!(f, "unauthorized"),
            Self::AuthFailed(reason) => write!(f, "authentication failed: {reason}"),
            Self::CommandFailed(err) => write!(f, "command failed: {err}"),
            Self::InvalidMessage => write!(f, "server rejected the message as invalid"),
            Self::UnexpectedResponse(msg) => write!(f, "unexpected response: {msg:?}"),
        }
    }
}

impl std::error::Error for SocketClientError {}

/// A broadcast event from the server (not a response to any request).
pub type SocketEvent = kw_types::event::EventPayload;

/// Waiters keyed by request id; `None` once the reader has stopped.
type Waiters = Arc<Mutex<Option<HashMap<u64, oneshot::Sender<SocketMessage>>>>>;

/// A connected client to the knightwatch socket server.
///
/// Every request carries a fresh id and the server echoes it on the reply, so
/// requests can run concurrently and replies may arrive in any order. A background
/// task reads every frame, broadcasts events, and hands each reply to its waiter.
pub struct SocketClient {
    writer: Arc<Mutex<OwnedWriteHalf>>,
    waiters: Waiters,
    next_id: AtomicU64,
    events: broadcast::Sender<SocketEvent>,
    timeout: Duration,
    reader_handle: JoinHandle<()>,
}

impl SocketClient {
    /// Connects to `host:port`, performs the handshake, and spawns the background
    /// reader task. Gives up after 30 s.
    ///
    /// # Errors
    /// Returns an error if the connection or handshake fails or times out.
    pub async fn connect(addr: &str) -> Result<Self> {
        tokio::time::timeout(DEFAULT_TIMEOUT, Self::connect_inner(addr))
            .await
            .map_err(|_| SocketClientError::Timeout)?
    }

    async fn connect_inner(addr: &str) -> Result<Self> {
        let (mut reader, mut writer) = TcpStream::connect(addr).await?.into_split();

        // Handshake: server sends Handshake first, we reply HandshakeResponse.
        match receive_frame(&mut reader).await?.message {
            SocketMessage::Handshake => {}
            other => return Err(Box::new(SocketClientError::UnexpectedResponse(other))),
        }
        send_frame(&mut writer, &Frame::push(SocketMessage::HandshakeResponse)).await?;

        let waiters: Waiters = Arc::new(Mutex::new(Some(HashMap::new())));
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let reader_handle = tokio::spawn(read_loop(reader, waiters.clone(), events.clone()));

        Ok(Self {
            writer: Arc::new(Mutex::new(writer)),
            waiters,
            next_id: AtomicU64::new(1),
            events,
            timeout: DEFAULT_TIMEOUT,
            reader_handle,
        })
    }

    /// Sets how long each request waits for its reply (default 30 s).
    #[must_use]
    pub const fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Subscribes to server events. A receiver that falls more than 256 events
    /// behind gets `RecvError::Lagged`; replies are never held up by events.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<SocketEvent> {
        self.events.subscribe()
    }

    /// Sends `message` and waits for the reply carrying the same id.
    ///
    /// # Errors
    /// `Timeout` if no reply arrives in time, `ConnectionClosed` if the connection
    /// drops, `Unauthorized` / `InvalidMessage` if the server says so, or the
    /// underlying I/O error if the write fails.
    ///
    /// # Cancel safety
    /// Cancel safe: a dropped call still writes its frame whole, and its late reply is discarded.
    pub async fn request(&self, message: SocketMessage) -> Result<SocketMessage> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.waiters
            .lock()
            .await
            .as_mut()
            .ok_or(SocketClientError::ConnectionClosed)?
            .insert(id, tx);

        // spawned so the frame is written whole even if this future is dropped mid-write
        let writer = self.writer.clone();
        let frame = Frame::reply(Some(id), message);
        let written = tokio::spawn(async move {
            let mut writer = writer.lock().await;
            send_frame(&mut *writer, &frame).await
        })
        .await
        .unwrap_or_else(|_| Err(Box::new(SocketClientError::ConnectionClosed)));
        if let Err(err) = written {
            self.forget(id).await;
            return Err(err);
        }

        let reply = match tokio::time::timeout(self.timeout, rx).await {
            Ok(Ok(reply)) => reply,
            Ok(Err(_)) => return Err(Box::new(SocketClientError::ConnectionClosed)),
            Err(_) => {
                self.forget(id).await;
                return Err(Box::new(SocketClientError::Timeout));
            }
        };
        match reply {
            SocketMessage::Unauthorized => Err(Box::new(SocketClientError::Unauthorized)),
            SocketMessage::InvalidMessage => Err(Box::new(SocketClientError::InvalidMessage)),
            other => Ok(other),
        }
    }

    async fn forget(&self, id: u64) {
        if let Some(map) = self.waiters.lock().await.as_mut() {
            map.remove(&id);
        }
    }

    async fn action(&self, action: SocketAction) -> Result<SocketMessage> {
        self.request(SocketMessage::Action { action }).await
    }

    /// Runs a query.
    ///
    /// # Errors
    /// Any `request` error, or `UnexpectedResponse` if the reply isn't a query response.
    pub async fn query(&self, query: SocketQuery) -> Result<SocketQueryResponse> {
        match self.request(SocketMessage::Query { query }).await? {
            SocketMessage::QueryResponse { response } => Ok(response),
            other => Err(Box::new(SocketClientError::UnexpectedResponse(other))),
        }
    }

    /// Runs a command.
    ///
    /// # Errors
    /// Any `request` error, `CommandFailed` if the server reports failure, or
    /// `UnexpectedResponse` if the reply isn't a command response.
    pub async fn command(&self, command: SocketCommand) -> Result<SocketCommandResponse> {
        match self.request(SocketMessage::Command { command }).await? {
            SocketMessage::CommandResponse {
                success: true,
                response,
                ..
            } => Ok(response),
            SocketMessage::CommandResponse { err, .. } => Err(Box::new(
                SocketClientError::CommandFailed(err.unwrap_or_default()),
            )),
            other => Err(Box::new(SocketClientError::UnexpectedResponse(other))),
        }
    }

    // Typed queries: one method per `SocketQuery` variant.
    typed!(query info() -> Info, SocketQuery::Info, SocketQueryResponse::Info { info } => info);
    typed!(query history(query: HistoryQuery) -> Vec<StoredEvent>, SocketQuery::History { query }, SocketQueryResponse::History { events } => events);
    typed!(query screenshots() -> Vec<Screenshot>, SocketQuery::Screenshots, SocketQueryResponse::Screenshots { screenshots } => screenshots);
    typed!(query screen_capture_poll_status() -> Option<PollStatus>, SocketQuery::ScreenCapturePollStatus, SocketQueryResponse::ScreenCapturePollStatus { status } => status);
    typed!(query root_pids() -> Vec<u32>, SocketQuery::RootPids, SocketQueryResponse::RootPids { pids } => pids);
    typed!(query root(root_pid: u32) -> Option<ProcessSnapshot>, SocketQuery::Root { root_pid }, SocketQueryResponse::Root { snapshot } => snapshot);
    typed!(query children(root_pid: u32) -> Vec<ProcessSnapshot>, SocketQuery::Children { root_pid }, SocketQueryResponse::Children { snapshots } => snapshots);
    typed!(query is_process_done(root_pid: u32) -> Option<bool>, SocketQuery::IsProcessDone { root_pid }, SocketQueryResponse::IsProcessDone { done } => done);
    typed!(query process_tree(root_pid: u32) -> Option<ProcessTree>, SocketQuery::ProcessTree { root_pid }, SocketQueryResponse::ProcessTree { tree } => tree);
    typed!(query all_process_trees() -> Vec<ProcessTree>, SocketQuery::AllProcessTrees, SocketQueryResponse::AllProcessTrees { trees } => trees);
    typed!(query process_status(root_pid: u32) -> Option<ProcessStatus>, SocketQuery::ProcessStatus { root_pid }, SocketQueryResponse::ProcessStatus { status } => status);
    typed!(query top_processes(by: ProcessesSortKey, limit: usize) -> Vec<ProcessSnapshot>, SocketQuery::TopProcesses { by, limit }, SocketQueryResponse::TopProcesses { snapshots } => snapshots);
    typed!(query process_tracker_poll_status() -> Option<PollStatus>, SocketQuery::ProcessTrackerPollStatus, SocketQueryResponse::ProcessTrackerPollStatus { status } => status);
    typed!(query system_snapshot() -> Option<SystemSnapshot>, SocketQuery::SystemSnapshot, SocketQueryResponse::SystemSnapshot { snapshot } => *snapshot);
    typed!(query cpu() -> Option<CpuSnapshot>, SocketQuery::Cpu, SocketQueryResponse::Cpu { snapshot } => snapshot);
    typed!(query memory() -> Option<MemorySnapshot>, SocketQuery::Memory, SocketQueryResponse::Memory { snapshot } => snapshot);
    typed!(query disks() -> Vec<DiskSnapshot>, SocketQuery::Disks, SocketQueryResponse::Disks { snapshots } => snapshots);
    typed!(query networks() -> Vec<NetworkSnapshot>, SocketQuery::Networks, SocketQueryResponse::Networks { snapshots } => snapshots);
    typed!(query gpus() -> Vec<GpuSnapshot>, SocketQuery::Gpus, SocketQueryResponse::Gpus { snapshots } => snapshots);
    typed!(query battery() -> Option<BatterySnapshot>, SocketQuery::Battery, SocketQueryResponse::Battery { snapshot } => snapshot);
    typed!(query host_info() -> Option<HostInfo>, SocketQuery::HostInfo, SocketQueryResponse::HostInfo { info } => info);
    typed!(query temperatures() -> Vec<ThermalSnapshot>, SocketQuery::Temperatures, SocketQueryResponse::Temperatures { snapshots } => snapshots);
    typed!(query alarms() -> Option<AlarmSnapshot>, SocketQuery::Alarms, SocketQueryResponse::Alarms { snapshot } => snapshot);
    typed!(query thresholds() -> Option<Thresholds>, SocketQuery::Thresholds, SocketQueryResponse::Thresholds { thresholds } => thresholds);
    typed!(query refresh_mask() -> Option<RefreshMask>, SocketQuery::RefreshMask, SocketQueryResponse::RefreshMask { refresh_mask } => refresh_mask);
    typed!(query system_resources_poll_status() -> Option<PollStatus>, SocketQuery::SystemResourcesPollStatus, SocketQueryResponse::SystemResourcesPollStatus { status } => status);
    typed!(query systemd_snapshot() -> Option<SystemdSnapshot>, SocketQuery::SystemdSnapshot, SocketQueryResponse::SystemdSnapshot { snapshot } => snapshot);
    typed!(query unit(unit_name: String) -> Option<UnitSnapshot>, SocketQuery::Unit { unit_name }, SocketQueryResponse::Unit { snapshot } => snapshot);
    typed!(query units_by_active_state(state: UnitActiveState) -> Vec<UnitSnapshot>, SocketQuery::UnitsByActiveState { state }, SocketQueryResponse::UnitsByActiveState { snapshots } => snapshots);
    typed!(query failed_units() -> Vec<UnitSnapshot>, SocketQuery::FailedUnits, SocketQueryResponse::FailedUnits { snapshots } => snapshots);
    typed!(query systemd_poll_status() -> Option<PollStatus>, SocketQuery::SystemdPollStatus, SocketQueryResponse::SystemdPollStatus { status } => status);
    typed!(query list_containers() -> Vec<ContainerSnapshot>, SocketQuery::ListContainers, SocketQueryResponse::ListContainers { snapshots } => snapshots);
    typed!(query container(id_or_name: String) -> Option<ContainerSnapshot>, SocketQuery::Container { id_or_name }, SocketQueryResponse::Container { snapshot } => snapshot);
    typed!(query top_containers(by: DockerSortKey, limit: usize) -> Vec<ContainerSnapshot>, SocketQuery::TopContainers { by, limit }, SocketQueryResponse::TopContainers { snapshots } => snapshots);
    typed!(query docker_tracker_poll_status() -> Option<PollStatus>, SocketQuery::DockerTrackerPollStatus, SocketQueryResponse::DockerTrackerPollStatus { status } => status);

    // Typed commands: one method per `SocketCommand` variant.
    typed!(command screen_capture_poll_interval(interval: Duration) -> (), SocketCommand::ScreenCapturePollInterval { interval }, SocketCommandResponse::ScreenPollInterval => ());
    typed!(command screen_capture_poll_pause() -> (), SocketCommand::ScreenCapturePollPause, SocketCommandResponse::ScreenPollPause => ());
    typed!(command screen_capture_poll_resume() -> (), SocketCommand::ScreenCapturePollResume, SocketCommandResponse::ScreenPollResume => ());
    typed!(command kill_process(pid: u32, signal: ProcessSignal) -> bool, SocketCommand::KillProcess { pid, signal }, SocketCommandResponse::KillProcess { os_result } => os_result);
    typed!(command kill_tree(root_pid: u32) -> Vec<u32>, SocketCommand::KillTree { root_pid }, SocketCommandResponse::KillTree { killed_pids } => killed_pids);
    typed!(command track_pid(pid: u32) -> (), SocketCommand::TrackPid { pid }, SocketCommandResponse::TrackPid => ());
    typed!(command untrack_pid(pid: u32) -> (), SocketCommand::UntrackPid { pid }, SocketCommandResponse::UntrackPid => ());
    typed!(command process_tracker_poll_interval(interval: Duration) -> (), SocketCommand::ProcessTrackerPollInterval { interval }, SocketCommandResponse::ProcessTrackerPollInterval => ());
    typed!(command process_tracker_poll_pause() -> (), SocketCommand::ProcessTrackerPollPause, SocketCommandResponse::ProcessTrackerPollPause => ());
    typed!(command process_tracker_poll_resume() -> (), SocketCommand::ProcessTrackerPollResume, SocketCommandResponse::ProcessTrackerPollResume => ());
    typed!(command set_thresholds(thresholds: Thresholds) -> (), SocketCommand::SetThresholds { thresholds }, SocketCommandResponse::SetThresholds => ());
    typed!(command set_refresh_mask(refresh_mask: RefreshMask) -> (), SocketCommand::SetRefreshMask { refresh_mask }, SocketCommandResponse::SetRefreshMask => ());
    typed!(command system_resources_poll_interval(interval: Duration) -> (), SocketCommand::SystemResourcesPollInterval { interval }, SocketCommandResponse::SystemResourcesPollInterval => ());
    typed!(command system_resources_poll_pause() -> (), SocketCommand::SystemResourcesPollPause, SocketCommandResponse::SystemResourcesPollPause => ());
    typed!(command system_resources_poll_resume() -> (), SocketCommand::SystemResourcesPollResume, SocketCommandResponse::SystemResourcesPollResume => ());
    typed!(command control_unit(unit_name: String, action: ServiceAction) -> (), SocketCommand::ControlUnit { unit_name, action }, SocketCommandResponse::ControlUnit => ());
    typed!(command systemd_poll_interval(interval: Duration) -> (), SocketCommand::SystemdPollInterval { interval }, SocketCommandResponse::SystemdPollInterval => ());
    typed!(command systemd_poll_pause() -> (), SocketCommand::SystemdPollPause, SocketCommandResponse::SystemdPollPause => ());
    typed!(command systemd_poll_resume() -> (), SocketCommand::SystemdPollResume, SocketCommandResponse::SystemdPollResume => ());
    typed!(command stop_container(id_or_name: String, timeout_secs: Option<i32>) -> (), SocketCommand::StopContainer { id_or_name, timeout_secs }, SocketCommandResponse::StopContainer => ());
    typed!(command kill_container(id_or_name: String, signal: Option<String>) -> (), SocketCommand::KillContainer { id_or_name, signal }, SocketCommandResponse::KillContainer => ());
    typed!(command start_container(id_or_name: String) -> (), SocketCommand::StartContainer { id_or_name }, SocketCommandResponse::StartContainer => ());
    typed!(command restart_container(id_or_name: String, timeout_secs: Option<i32>) -> (), SocketCommand::RestartContainer { id_or_name, timeout_secs }, SocketCommandResponse::RestartContainer => ());
    typed!(command pause_container(id_or_name: String) -> (), SocketCommand::PauseContainer { id_or_name }, SocketCommandResponse::PauseContainer => ());
    typed!(command unpause_container(id_or_name: String) -> (), SocketCommand::UnpauseContainer { id_or_name }, SocketCommandResponse::UnpauseContainer => ());
    typed!(command docker_tracker_poll_interval(interval: Duration) -> (), SocketCommand::DockerTrackerPollInterval { interval }, SocketCommandResponse::DockerTrackerPollInterval => ());
    typed!(command docker_tracker_poll_pause() -> (), SocketCommand::DockerTrackerPollPause, SocketCommandResponse::DockerTrackerPollPause => ());
    typed!(command docker_tracker_poll_resume() -> (), SocketCommand::DockerTrackerPollResume, SocketCommandResponse::DockerTrackerPollResume => ());

    /// Logs in. Already being logged in counts as success.
    ///
    /// # Errors
    /// Any `request` error, or `AuthFailed` if the credentials are rejected.
    pub async fn login(&self, username: String, password: String) -> Result<()> {
        match self
            .action(SocketAction::Login { username, password })
            .await?
        {
            SocketMessage::AuthenticationSucceed | SocketMessage::AlreadyAuthenticated => Ok(()),
            SocketMessage::AuthenticationFailed { reason } => {
                Err(Box::new(SocketClientError::AuthFailed(reason)))
            }
            other => Err(Box::new(SocketClientError::UnexpectedResponse(other))),
        }
    }

    /// Logs out. Not being logged in counts as success.
    ///
    /// # Errors
    /// Any `request` error, or `UnexpectedResponse`.
    pub async fn logout(&self) -> Result<()> {
        match self.action(SocketAction::Logout).await? {
            SocketMessage::LoggedOut | SocketMessage::NotLoggedIn => Ok(()),
            other => Err(Box::new(SocketClientError::UnexpectedResponse(other))),
        }
    }

    /// Asks the server to shut down.
    ///
    /// # Errors
    /// Any `request` error, or `UnexpectedResponse` (including `ShutdownNotEnabled`).
    pub async fn shutdown(&self) -> Result<()> {
        match self.action(SocketAction::Shutdown).await? {
            SocketMessage::ShuttingDown => Ok(()),
            other => Err(Box::new(SocketClientError::UnexpectedResponse(other))),
        }
    }

    /// Turns events and/or ticks on or off for this connection; `None` leaves one as is.
    ///
    /// # Errors
    /// Any `request` error, or `UnexpectedResponse`.
    pub async fn set_event_preferences(
        &self,
        events: Option<bool>,
        ticks: Option<bool>,
    ) -> Result<()> {
        match self
            .action(SocketAction::SetEventPreferences {
                events_enabled: events,
                ticks_enabled: ticks,
            })
            .await?
        {
            SocketMessage::SetEventPreferences => Ok(()),
            other => Err(Box::new(SocketClientError::UnexpectedResponse(other))),
        }
    }
}

impl Drop for SocketClient {
    fn drop(&mut self) {
        self.reader_handle.abort();
    }
}

async fn read_loop(
    mut reader: OwnedReadHalf,
    waiters: Waiters,
    events: broadcast::Sender<SocketEvent>,
) {
    // I/O errors and oversize frames are fatal; an unparsable body is skipped
    while let Ok(body) = receive_body(&mut reader).await {
        let Ok(frame) = serde_json::from_slice::<Frame>(&body) else {
            continue;
        };
        match frame {
            Frame {
                message: SocketMessage::Event { event },
                ..
            } => {
                // no subscribers is fine
                let _ = events.send(event);
            }
            Frame {
                id: Some(id),
                message,
            } => {
                let waiter = waiters.lock().await.as_mut().and_then(|m| m.remove(&id));
                // unknown id (e.g. a reply that arrived after its request timed out): drop it
                if let Some(tx) = waiter {
                    let _ = tx.send(message);
                }
            }
            // an id-less non-event (e.g. InvalidMessage for an unparseable frame) has no owner
            Frame { id: None, .. } => {}
        }
    }
    // dropping the senders fails every pending request with ConnectionClosed
    *waiters.lock().await = None;
}

// ── Framing (mirrors knightwatch::socket::framing, so the wire format matches) ──

async fn send_frame<W>(writer: &mut W, frame: &Frame) -> Result<()>
where
    W: AsyncWriteExt + Unpin + Send,
{
    let data = serde_json::to_vec(frame)?;
    if data.len() > MAX_SEND_LEN {
        return Err(format!(
            "frame too large to send: {} bytes, the server takes 16 MiB",
            data.len()
        )
        .into());
    }
    let length = u32::try_from(data.len()).map_err(|_| "frame too large to send")?;
    writer.write_all(&length.to_be_bytes()).await?;
    writer.write_all(&data).await?;
    writer.flush().await?;
    Ok(())
}

async fn receive_frame<R>(reader: &mut R) -> Result<Frame>
where
    R: AsyncReadExt + Unpin + Send,
{
    let message_buf = receive_body(reader).await?;
    // serde messages can quote values, so report position only
    serde_json::from_slice(&message_buf).map_err(|err| {
        format!(
            "failed to deserialize frame: {:?} at line {} column {}",
            err.classify(),
            err.line(),
            err.column()
        )
        .into()
    })
}

async fn receive_body<R>(reader: &mut R) -> Result<Vec<u8>>
where
    R: AsyncReadExt + Unpin + Send,
{
    let mut length_buf = [0u8; 4];
    reader.read_exact(&mut length_buf).await?;
    let message_length = usize::try_from(u32::from_be_bytes(length_buf))?;
    if message_length > MAX_FRAME_LEN {
        return Err(format!("frame too large: {message_length} bytes").into());
    }
    let mut message_buf = vec![0u8; message_length];
    reader.read_exact(&mut message_buf).await?;
    Ok(message_buf)
}
