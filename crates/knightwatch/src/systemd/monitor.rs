use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, OnceLock},
};
use tokio::sync::{OnceCell, broadcast, mpsc};
use zbus::Connection;

use kw_types::{
    polling::Poll,
    systemd::{
        ServiceAction, SystemdSnapshot, UnitActiveState, UnitLoadState, UnitSnapshot, UnitType,
    },
};
use kw_utils::conv::usize_to_u32_saturating;

use super::{
    commands::{SystemdCommand, SystemdCommandAction, SystemdMonitorChannels, SystemdQuery},
    event::SystemdEvent,
    source::{DbusSource, UnitSource},
    systemd_snap::UnitFilter,
};
use crate::prelude::*;

#[cfg(not(feature = "container"))]
use super::helper_client::SystemdHelperClient;

struct SystemdMonitorState {
    snapshot: Option<SystemdSnapshot>,
    active_states: HashMap<String, UnitActiveState>,
    failed_units: HashSet<String>,
}

impl SystemdMonitorState {
    fn new() -> Self {
        Self {
            snapshot: None,
            active_states: HashMap::new(),
            failed_units: HashSet::new(),
        }
    }
}

/// What carries out unit control: the privileged helper on bare metal, or the
/// server's own system-bus connection in the container build (already root).
pub enum UnitController {
    #[cfg(not(feature = "container"))]
    Helper(SystemdHelperClient),
    #[cfg(feature = "container")]
    Direct(Connection),
}

impl UnitController {
    pub async fn control(&self, unit_name: &str, action: ServiceAction) -> Result<()> {
        match self {
            #[cfg(not(feature = "container"))]
            Self::Helper(helper) => helper.control(unit_name, action).await,
            #[cfg(feature = "container")]
            Self::Direct(conn) => kw_systemd_helper::control::control_unit(conn, unit_name, action)
                .await
                .map_err(|e| Error::Systemd(e.to_string())),
        }
    }
}

pub struct SystemdMonitor<S = DbusSource> {
    state: SystemdMonitorState,
    pub channels: SystemdMonitorChannels,
    source: S,
    poll: Poll,
    filter: UnitFilter,
    first_tick: bool,
    helper: Arc<OnceCell<UnitController>>,
}

impl SystemdMonitor {
    pub async fn new() -> Result<Self> {
        let conn = Connection::system()
            .await
            .map_err(|e| Error::Systemd(format!("D-Bus connection failed: {e}")))?;
        Ok(Self {
            state: SystemdMonitorState::new(),
            channels: SystemdMonitorChannels::new(),
            source: DbusSource(conn),
            poll: Poll::new(5),
            filter: UnitFilter::default(),
            first_tick: true,
            helper: Arc::new(OnceCell::new()),
        })
    }
}

impl<S: UnitSource> SystemdMonitor<S> {
    #[allow(dead_code)]
    pub fn with_filter(mut self, filter: UnitFilter) -> Self {
        self.filter = filter;
        self
    }

    fn emit_event(&self, event: SystemdEvent) {
        let _ = self.channels.event_tx.send(event);
    }

    pub async fn start_monitor_loop(mut self) -> Result<()> {
        let mut query_rx = self.channels.take_query_rx()?;
        let mut command_rx = self.channels.take_command_rx()?;
        self.poll.resume();
        loop {
            let tick = async {
                match self.poll.interval_timer.as_mut() {
                    Some(timer) => timer.tick().await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                Some(query) = query_rx.recv() => {
                    self.handle_query(query);
                }
                Some(command) = command_rx.recv() => {
                    self.handle_command(command);
                }
                _ = tick => {
                    self.handle_tick().await;
                }
            }
        }
    }

    fn handle_query(&self, query: SystemdQuery) {
        match query {
            SystemdQuery::Snapshot { response } => {
                let _ = response.send(self.state.snapshot.clone());
            }
            SystemdQuery::Unit {
                unit_name,
                response,
            } => {
                let unit = self
                    .state
                    .snapshot
                    .as_ref()
                    .and_then(|s| s.units.iter().find(|u| u.unit_name == unit_name).cloned());
                let _ = response.send(unit);
            }
            SystemdQuery::ByActiveState { state, response } => {
                let units = self.state.snapshot.as_ref().map_or_default(|s| {
                    s.units
                        .iter()
                        .filter(|u| u.active_state == state)
                        .cloned()
                        .collect()
                });
                let _ = response.send(units);
            }
            SystemdQuery::PollStatus { response } => {
                let _ = response.send(Some((&self.poll).into()));
            }
        }
    }

    fn handle_command(&mut self, command: SystemdCommand) {
        match command {
            // ----------------------------------------------------------------
            // Polling control.
            // ----------------------------------------------------------------
            SystemdCommand::SetPollInterval {
                user,
                interval,
                response,
            } => {
                let result = crate::utils::check_poll_interval(interval);
                if result.is_ok() {
                    self.poll.set_interval(interval);
                    info!(ms = interval.as_millis(), "systemd poll interval updated");
                }
                self.emit_command_event(
                    user,
                    SystemdCommandAction::SetPollInterval { interval },
                    &result,
                );
                let _ = response.send(result);
            }
            SystemdCommand::PausePoll { user, response } => {
                self.poll.pause();
                info!("systemd polling paused");
                let result = Ok(());
                self.emit_command_event(user, SystemdCommandAction::PausePoll, &result);
                let _ = response.send(result);
            }
            SystemdCommand::ResumePoll { user, response } => {
                self.poll.resume();
                info!("systemd polling resumed");
                let result = Ok(());
                self.emit_command_event(user, SystemdCommandAction::ResumePoll, &result);
                let _ = response.send(result);
            }
            SystemdCommand::Control {
                user,
                unit_name,
                action,
                response,
            } => {
                let helper = self.helper.clone();
                let event_tx = self.channels.event_tx.clone();

                tokio::spawn(async move {
                    let result = match helper.get() {
                        Some(h) => h.control(&unit_name, action).await,
                        None => Err(Error::Systemd(
                            "systemd command helper is not ready (auth pending, cancelled, or unavailable)".into(),
                        )),
                    };

                    Self::emit_command_event_with_tx(
                        &event_tx,
                        user,
                        SystemdCommandAction::Control { unit_name, action },
                        &result,
                    );
                    let _ = response.send(result);
                });
            }
        }
    }

    async fn handle_tick(&mut self) {
        match self.build_snapshot().await {
            Ok((snapshot, recovered_out_of_view)) => {
                self.diff_and_emit_events(&snapshot, &recovered_out_of_view);
                if self.first_tick {
                    info!(
                        "Systemd Monitor: initial snapshot ready ({} units)",
                        snapshot.units.len()
                    );
                    self.emit_event(SystemdEvent::InitialSnapshot {
                        snapshot: snapshot.clone(),
                    });
                    self.first_tick = false;
                } else {
                    self.emit_event(SystemdEvent::Tick {
                        snapshot: snapshot.clone(),
                    });
                }
                self.state.snapshot = Some(snapshot);
            }
            Err(e) => {
                error!(?e, "systemd monitor: failed to build snapshot");
            }
        }
    }

    /// `recovered_out_of_view`: units failed last tick that are still listed but
    /// left the filter because they are no longer failed.
    fn diff_and_emit_events(
        &mut self,
        snapshot: &SystemdSnapshot,
        recovered_out_of_view: &HashSet<String>,
    ) {
        let current_names: HashSet<String> =
            snapshot.units.iter().map(|u| u.unit_name.clone()).collect();
        let previous_names: HashSet<String> = self.state.active_states.keys().cloned().collect();

        // Units that appeared since last tick; on the first tick InitialSnapshot already lists them all
        for name in current_names.difference(&previous_names) {
            if self.first_tick {
                break;
            }
            if let Some(unit) = snapshot.units.iter().find(|u| &u.unit_name == name) {
                info!(unit_name = %name, "systemd unit appeared");
                self.emit_event(SystemdEvent::UnitAppeared { unit: unit.clone() });
            }
        }

        // Units that disappeared
        for name in previous_names.difference(&current_names) {
            if recovered_out_of_view.contains(name) {
                info!(unit_name = %name, "systemd unit recovered from failed state");
                self.emit_event(SystemdEvent::UnitRecovered {
                    unit_name: name.clone(),
                });
                continue;
            }
            info!(unit_name = %name, "systemd unit disappeared");
            self.emit_event(SystemdEvent::UnitDisappeared {
                unit_name: name.clone(),
            });
        }

        // State transitions for existing units
        for unit in &snapshot.units {
            let prev = self.state.active_states.get(&unit.unit_name);

            let was_failed = self.state.failed_units.contains(&unit.unit_name);
            let now_failed = unit.active_state == UnitActiveState::Failed;

            if now_failed && !was_failed {
                let previous_state = prev.cloned().unwrap_or(UnitActiveState::Inactive);
                warn!(unit_name = %unit.unit_name, ?previous_state, "systemd unit entered failed state");
                self.emit_event(SystemdEvent::UnitFailed {
                    unit_name: unit.unit_name.clone(),
                    previous_state,
                });
            } else if !now_failed && was_failed {
                info!(unit_name = %unit.unit_name, "systemd unit recovered from failed state");
                self.emit_event(SystemdEvent::UnitRecovered {
                    unit_name: unit.unit_name.clone(),
                });
            }
        }

        // Update state maps for next tick
        self.state.active_states = snapshot
            .units
            .iter()
            .map(|u| (u.unit_name.clone(), u.active_state.clone()))
            .collect();
        self.state.failed_units = snapshot
            .units
            .iter()
            .filter(|u| u.active_state == UnitActiveState::Failed)
            .map(|u| u.unit_name.clone())
            .collect();
    }

    /// The snapshot, and the failed units that left the filter by recovering.
    async fn build_snapshot(&self) -> Result<(SystemdSnapshot, HashSet<String>)> {
        let raw_units = self.source.list_units().await?;

        let mut units: Vec<UnitSnapshot> = Vec::new();
        let mut recovered_out_of_view = HashSet::new();

        for raw in raw_units {
            let unit_name = raw.0.clone();
            let unit_type = UnitType::from_name(&unit_name);

            if !self.filter.matches(&unit_type, &raw.3, &unit_name) {
                if raw.3 != "failed" && self.state.failed_units.contains(&unit_name) {
                    recovered_out_of_view.insert(unit_name);
                }
                continue;
            }

            let active_state = UnitActiveState::from(raw.3.as_str());
            let load_state = UnitLoadState::from(raw.2.as_str());

            // Fetch per-unit extended properties for active services only
            let (main_pid, memory_bytes, cpu_usage_ns, restart_count, since, fragment_path) =
                if matches!(unit_type, UnitType::Service)
                    && matches!(
                        active_state,
                        UnitActiveState::Active
                            | UnitActiveState::Reloading
                            | UnitActiveState::Refreshing
                    )
                {
                    self.source.service_details(&unit_name, &raw.6)
                } else {
                    (None, None, None, None, None, None)
                };

            units.push(UnitSnapshot {
                unit_name,
                unit_type,
                load_state,
                active_state,
                sub_state: raw.4.clone(),
                description: raw.1,
                main_pid,
                memory_bytes,
                cpu_usage_ns,
                restart_count,
                since,
                fragment_path,
            });
        }
        units.sort_by(|a, b| {
            Self::rank(a)
                .cmp(&Self::rank(b))
                .then(a.unit_name.cmp(&b.unit_name))
        });

        let failed_count = usize_to_u32_saturating(
            units
                .iter()
                .filter(|u| u.active_state == UnitActiveState::Failed)
                .count(),
        );
        let active_count = usize_to_u32_saturating(
            units
                .iter()
                .filter(|u| u.active_state == UnitActiveState::Active)
                .count(),
        );
        let inactive_count = usize_to_u32_saturating(
            units
                .iter()
                .filter(|u| u.active_state == UnitActiveState::Inactive)
                .count(),
        );

        let snapshot = SystemdSnapshot {
            timestamp: crate::utils::now_rfc3339(),
            units,
            failed_count,
            active_count,
            inactive_count,
        };
        Ok((snapshot, recovered_out_of_view))
    }

    // Sort: failed first, then active, then by name
    const fn rank(u: &UnitSnapshot) -> u8 {
        match u.active_state {
            UnitActiveState::Failed => 0,
            UnitActiveState::Active => 1,
            UnitActiveState::Reloading | UnitActiveState::Refreshing => 2,
            UnitActiveState::Activating => 3,
            UnitActiveState::Deactivating | UnitActiveState::Maintenance => 4,
            UnitActiveState::Inactive => 5,
        }
    }

    /// Handle used by `init_systemd_monitor` to inject the helper once
    /// `pkexec` resolves, without blocking the monitor loop while waiting.
    pub fn helper_handle(&self) -> Arc<OnceCell<UnitController>> {
        self.helper.clone()
    }

    /// Emits a `CommandExecuted` event for any mutating command
    fn emit_command_event(
        &self,
        user: DisplayUser,
        action: SystemdCommandAction,
        result: &Result<()>,
    ) {
        Self::emit_command_event_with_tx(&self.channels.event_tx, user, action, result);
    }

    fn emit_command_event_with_tx(
        event_tx: &broadcast::Sender<SystemdEvent>,
        user: DisplayUser,
        action: SystemdCommandAction,
        result: &Result<()>,
    ) {
        let (success, error) = match result {
            Ok(()) => (true, None),
            Err(e) => (false, Some(e.to_string())),
        };

        if success {
            info!(
                %user,
                action = %action,
                "systemd command executed"
            );
        } else {
            warn!(
                %user,
                action = %action,
                error,
                "systemd command failed"
            );
        }

        let _ = event_tx.send(SystemdEvent::CommandExecuted {
            user,
            action,
            success,
            error,
        });
    }
}

pub static SYSTEMD_QUERY_SENDER: OnceLock<mpsc::Sender<SystemdQuery>> = OnceLock::new();
pub static SYSTEMD_EVENT_SENDER: OnceLock<broadcast::Sender<SystemdEvent>> = OnceLock::new();
pub static SYSTEMD_COMMAND_SENDER: OnceLock<mpsc::Sender<SystemdCommand>> = OnceLock::new();

static SYSTEMD_MONITOR: OnceLock<Mutex<Option<SystemdMonitor>>> = OnceLock::new();

pub async fn init_systemd_monitor() {
    if !get_settings().is_systemd_enabled() {
        return;
    }
    match SystemdMonitor::new().await {
        Ok(m) => {
            let _ = SYSTEMD_QUERY_SENDER.set(m.channels.query_tx.clone());
            let _ = SYSTEMD_EVENT_SENDER.set(m.channels.event_tx.clone());
            let _ = SYSTEMD_MONITOR.set(Mutex::new(Some(m)));
        }
        Err(e) => {
            error!(
                ?e,
                "failed to initialise systemd monitor — is D-Bus available?"
            );
        }
    }
}

pub fn start_systemd_monitor() {
    let Some(monitor) = SYSTEMD_MONITOR
        .get()
        .and_then(|cell| cell.lock().ok())
        .and_then(|mut guard| guard.take())
    else {
        return;
    };
    if get_settings().systemd_commands_active() {
        #[cfg(feature = "container")]
        let controller =
            std::future::ready(Ok(Some(UnitController::Direct(monitor.source.0.clone()))));
        #[cfg(not(feature = "container"))]
        let controller = async {
            Ok(SystemdHelperClient::spawn()
                .await?
                .map(UnitController::Helper))
        };
        enable_commands(&monitor, controller);
    }
    tokio::spawn(async move {
        info!("Systemd Monitor started");
        if let Err(e) = monitor.start_monitor_loop().await {
            error!(?e, "systemd monitor loop exited with error");
        }
    });
}

/// Publishes the command channel at once, so poll control works even if the
/// helper is refused; unit control answers "helper is not ready" until it is up.
fn enable_commands<S: UnitSource>(
    monitor: &SystemdMonitor<S>,
    helper: impl Future<Output = Result<Option<UnitController>>> + Send + 'static,
) {
    let _ = SYSTEMD_COMMAND_SENDER.set(monitor.channels.command_tx.clone());
    let helper_slot = monitor.helper_handle();
    tokio::spawn(async move {
        match helper.await {
            Ok(Some(controller)) => {
                let how = if cfg!(feature = "container") {
                    "directly over D-Bus"
                } else {
                    "through kw-systemd-helper"
                };
                if helper_slot.set(controller).is_ok() {
                    info!("Systemd unit control ready ({how})");
                }
            }
            Ok(None) => {
                warn!("Systemd command helper was not authorized — unit control stays disabled");
            }
            Err(e) => error!(?e, "failed to start systemd command helper"),
        }
    });
}

#[cfg(test)]
#[path = "monitor_tests.rs"]
mod tests;
