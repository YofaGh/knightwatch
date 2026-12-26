use std::{
    collections::{HashMap, HashSet},
    sync::{Mutex, OnceLock},
};
use sysinfo::System;
use tokio::sync::{broadcast, mpsc};

use kw_types::{
    polling::Poll,
    process::{ProcessSnapshot, ProcessState, ProcessesSortKey},
};

use super::{
    commands::{
        ProcessCommandAction, ProcessTrackerChannels, ProcessTrackerCommand, ProcessTrackerQuery,
    },
    event::ProcessTrackerEvent,
    process::{ProcessUsage, RootProcess},
    source::{ProcessSource, SysinfoSource},
};
use crate::prelude::*;

struct ProcessTrackerState {
    root_processes: HashMap<u32, RootProcess>,
    process_cache: HashMap<u32, ProcessSnapshot>,
    last_top_by_memory: Vec<u32>,
    last_top_by_cpu: Vec<u32>,
    last_top_by_disk: Vec<u32>,
}

impl ProcessTrackerState {
    pub fn new(root_pids: Vec<u32>) -> Self {
        Self {
            root_processes: root_pids
                .into_iter()
                .map(|pid| (pid, RootProcess::new(pid)))
                .collect(),
            process_cache: HashMap::new(),
            last_top_by_memory: Vec::new(),
            last_top_by_cpu: Vec::new(),
            last_top_by_disk: Vec::new(),
        }
    }
}

struct ProcessTracker<S = SysinfoSource> {
    state: ProcessTrackerState,
    channels: ProcessTrackerChannels,
    source: S,
    poll: Poll,
    track_top_processes: bool,
    limit_processes: usize,
}

impl ProcessTracker {
    pub fn new(pids: Vec<u32>) -> Self {
        let settings = get_settings();
        Self {
            state: ProcessTrackerState::new(pids),
            channels: ProcessTrackerChannels::new(),
            source: SysinfoSource(System::new()),
            poll: Poll::new(2),
            track_top_processes: settings.trackers.top_processes,
            limit_processes: settings.trackers.limit_processes,
        }
    }
}

impl<S: ProcessSource> ProcessTracker<S> {
    fn emit_event(&self, event: ProcessTrackerEvent) {
        // Err means no subscribers are listening right now — that's fine.
        let _ = self.channels.event_tx.send(event);
    }

    fn get_root_process_mut(&mut self, root_pid: u32) -> Result<&mut RootProcess> {
        self.state.root_processes.get_mut(&root_pid).ok_or_else(|| {
            Error::ProcessTracker(format!("Not Tracking a process with pid {root_pid}"))
        })
    }

    async fn start_tracking_loop(mut self) -> Result<()> {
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
                    self.handle_tick();
                }
            }
        }
    }

    fn handle_query(&self, query: ProcessTrackerQuery) {
        match query {
            ProcessTrackerQuery::GetRoot { root_pid, response } => {
                let _ = response.send(
                    self.state
                        .root_processes
                        .get(&root_pid)
                        .and_then(|rp| rp.last_root.clone()),
                );
            }
            ProcessTrackerQuery::GetChildren { root_pid, response } => {
                let _ = response.send(
                    self.state
                        .root_processes
                        .get(&root_pid)
                        .map_or_default(|process| process.last_children.clone()),
                );
            }
            ProcessTrackerQuery::IsWorkDone { root_pid, response } => {
                let _ = response.send(
                    self.state
                        .root_processes
                        .get(&root_pid)
                        .map(|process| process.work_done),
                );
            }
            ProcessTrackerQuery::GetProcessTree { root_pid, response } => {
                let _ = response.send(self.state.root_processes.get(&root_pid).map(Into::into));
            }
            ProcessTrackerQuery::GetAllProcessTrees { response } => {
                let _ = response.send(self.state.root_processes.values().map(Into::into).collect());
            }
            ProcessTrackerQuery::GetProcessStatus { root_pid, response } => {
                let _ = response.send(self.state.root_processes.get(&root_pid).map(Into::into));
            }
            ProcessTrackerQuery::GetTrackedPids { response } => {
                let _ = response.send(self.state.root_processes.keys().copied().collect());
            }
            ProcessTrackerQuery::GetTopProcesses {
                by,
                limit,
                response,
            } => {
                let _ = response.send(self.top_processes(by, limit).cloned().collect());
            }
            ProcessTrackerQuery::GetTopUsage {
                by,
                limit,
                response,
            } => {
                let result = if self.poll.is_paused() {
                    Vec::new()
                } else {
                    self.top_processes(by, limit)
                        // every process reads 0% until the second tick
                        .filter(|p| !matches!(by, ProcessesSortKey::Cpu) || p.cpu_usage > 0.0)
                        .filter_map(|p| {
                            Some(ProcessUsage {
                                pid: p.pid,
                                name: p.name.clone(),
                                cpu_usage: p.cpu_usage,
                                memory_bytes: p.memory_bytes,
                                start_time: self.source.start_time(p.pid)?,
                            })
                        })
                        .collect()
                };
                let _ = response.send(result);
            }
            ProcessTrackerQuery::PollStatus { response } => {
                let _ = response.send(Some((&self.poll).into()));
            }
        }
    }

    /// The last tick's top list. A `limit` of 0, or above the configured one, means the
    /// configured one.
    fn top_processes(
        &self,
        by: ProcessesSortKey,
        limit: usize,
    ) -> impl Iterator<Item = &ProcessSnapshot> {
        let limit = if limit == 0 || limit > self.limit_processes {
            self.limit_processes
        } else {
            limit
        };
        let pids = match by {
            ProcessesSortKey::Memory => &self.state.last_top_by_memory,
            ProcessesSortKey::Cpu => &self.state.last_top_by_cpu,
            ProcessesSortKey::Disk => &self.state.last_top_by_disk,
        };
        pids.iter()
            .take(limit)
            .filter_map(|pid| self.state.process_cache.get(pid))
    }

    fn handle_command(&mut self, command: ProcessTrackerCommand) {
        match command {
            // ----------------------------------------------------------------
            // Kill a single process with the given signal.
            // ----------------------------------------------------------------
            ProcessTrackerCommand::KillProcess {
                user,
                pid,
                signal,
                response,
            } => {
                let action = ProcessCommandAction::KillProcess { pid, signal };

                let Some(sysinfo_signal) = signal.sysinfo_signal() else {
                    let result = Err(Error::unsupported_signal(signal));
                    self.emit_command_event(user, action, &result);
                    let _ = response.send(result);
                    return;
                };

                self.source.refresh_pid(pid);
                let result = self.source.kill_with(pid, sysinfo_signal).map_or_else(
                    || Err(Error::ProcessTracker(format!("Process {pid} not found"))),
                    |success| {
                        self.emit_event(ProcessTrackerEvent::ProcessKilled { pid, success });
                        Ok(success)
                    },
                );
                self.emit_command_event(user, action, &result);
                let _ = response.send(result);
            }
            // ----------------------------------------------------------------
            // The same, unless the PID now belongs to another process.
            // ----------------------------------------------------------------
            ProcessTrackerCommand::KillSameProcess {
                user,
                pid,
                start_time,
                signal,
                response,
            } => {
                let action = ProcessCommandAction::KillProcess { pid, signal };

                let Some(sysinfo_signal) = signal.sysinfo_signal() else {
                    let result = Err(Error::unsupported_signal(signal));
                    self.emit_command_event(user, action, &result);
                    let _ = response.send(result);
                    return;
                };

                self.source.refresh_pid(pid);
                let sent = if self.source.start_time(pid) == Some(start_time) {
                    self.source.kill_with(pid, sysinfo_signal)
                } else {
                    None
                };
                let result = sent.map_or_else(
                    || Err(Error::ProcessTracker(format!("Process {pid} is gone"))),
                    |success| {
                        self.emit_event(ProcessTrackerEvent::ProcessKilled { pid, success });
                        Ok(success)
                    },
                );
                self.emit_command_event(user, action, &result);
                let _ = response.send(Ok(sent));
            }
            // ----------------------------------------------------------------
            // Kill a root process and its entire descendant subtree.
            // ----------------------------------------------------------------
            ProcessTrackerCommand::KillTree {
                user,
                root_pid,
                response,
            } => {
                self.source.refresh_all();
                let descendants = self.collect_descendants(root_pid);
                let mut killed = Vec::new();
                // Descendants come parents-first, so reverse them: every child is killed
                // before its parent, then the root.
                for snap in descendants.iter().rev() {
                    if self.source.kill(snap.pid) {
                        killed.push(snap.pid);
                        self.emit_event(ProcessTrackerEvent::ProcessKilled {
                            pid: snap.pid,
                            success: true,
                        });
                    }
                }
                if self.source.kill(root_pid) {
                    killed.push(root_pid);
                    self.emit_event(ProcessTrackerEvent::ProcessKilled {
                        pid: root_pid,
                        success: true,
                    });
                }
                let result = Ok(killed);
                self.emit_command_event(user, ProcessCommandAction::KillTree { root_pid }, &result);
                let _ = response.send(result);
            }
            // ----------------------------------------------------------------
            // Dynamically add / remove tracked root PIDs.
            // ----------------------------------------------------------------
            ProcessTrackerCommand::TrackPid {
                user,
                pid,
                response,
            } => {
                self.state
                    .root_processes
                    .entry(pid)
                    .or_insert_with(|| RootProcess::new(pid));
                let result = Ok(());
                self.emit_command_event(user, ProcessCommandAction::TrackPid { pid }, &result);
                let _ = response.send(result);
            }

            ProcessTrackerCommand::UntrackPid {
                user,
                pid,
                response,
            } => {
                self.state.root_processes.remove(&pid);
                let result = Ok(());
                self.emit_command_event(user, ProcessCommandAction::UntrackPid { pid }, &result);
                let _ = response.send(result);
            }
            // ----------------------------------------------------------------
            // Polling control.
            // ----------------------------------------------------------------
            ProcessTrackerCommand::SetPollInterval {
                user,
                interval,
                response,
            } => {
                let result = crate::utils::check_poll_interval(interval);
                if result.is_ok() {
                    self.poll.set_interval(interval);
                    info!(
                        ms = interval.as_millis(),
                        "process tracker poll interval updated"
                    );
                }
                self.emit_command_event(
                    user,
                    ProcessCommandAction::SetPollInterval { interval },
                    &result,
                );
                let _ = response.send(result);
            }

            ProcessTrackerCommand::PausePoll { user, response } => {
                self.poll.pause();
                info!("process tracker polling paused");
                let result = Ok(());
                self.emit_command_event(user, ProcessCommandAction::PausePoll, &result);
                let _ = response.send(result);
            }

            ProcessTrackerCommand::ResumePoll { user, response } => {
                self.poll.resume();
                info!("process tracker polling resumed");
                let result = Ok(());
                self.emit_command_event(user, ProcessCommandAction::ResumePoll, &result);
                let _ = response.send(result);
            }
        }
    }

    fn handle_tick(&mut self) {
        // ----------------------------------------------------------------
        // Refresh all processes (need parent links to walk subtree).
        // ----------------------------------------------------------------
        self.source.refresh_usage();
        let pids: Vec<u32> = self.state.root_processes.keys().copied().collect();
        for pid in pids {
            let _ = self.update_root_pid_state(pid);
        }
        if self.track_top_processes {
            self.set_top_processes();
        }
    }

    fn update_root_pid_state(&mut self, root_pid: u32) -> Result<()> {
        // ----------------------------------------------------------------
        // Check root.
        // ----------------------------------------------------------------
        if self
            .state
            .root_processes
            .get(&root_pid)
            .is_none_or(|r| r.work_done)
        {
            return Ok(());
        }
        let root_snap = self.source.snapshot(root_pid);

        if root_snap.is_some() {
            self.get_root_process_mut(root_pid)?.root_appeared = true;
        } else {
            // only on the transition, not on every tick while orphans live
            let first_exit = !self.get_root_process_mut(root_pid)?.root_exited;
            if first_exit {
                self.emit_event(ProcessTrackerEvent::RootExited { pid: root_pid });
            }
            let root_process = self.get_root_process_mut(root_pid)?;
            root_process.root_exited = true;
            if root_process.first_tick {
                error!(
                    root_pid,
                    "root process not found on first tick — bad PID or extremely short-lived process"
                );
            } else if first_exit {
                warn!(root_pid, "root process exited");
            }
            if let Some(ref mut snap) = root_process.last_root {
                snap.state = ProcessState::Gone;
            }
        }

        // ----------------------------------------------------------------
        // Collect full descendant subtree.
        // ----------------------------------------------------------------
        let child_snaps = self.collect_descendants(root_pid);
        let current_child_pids: HashSet<u32> = child_snaps.iter().map(|s| s.pid).collect();

        let root_process = self.get_root_process_mut(root_pid)?;

        // an exited root keeps its last snapshot, marked Gone above
        if root_snap.is_some() {
            root_process.last_root.clone_from(&root_snap);
        }
        // ----------------------------------------------------------------
        // Diff against previous tick.
        // ----------------------------------------------------------------
        let appeared_pids: Vec<u32> = current_child_pids
            .difference(&root_process.prev_child_pids)
            .copied()
            .collect();
        let disappeared_pids: Vec<u32> = root_process
            .prev_child_pids
            .difference(&current_child_pids)
            .copied()
            .collect();

        // ----------------------------------------------------------------
        // Emit events.
        // ----------------------------------------------------------------
        if root_process.first_tick {
            self.emit_event(ProcessTrackerEvent::InitialSnapshot {
                root: root_snap,
                children: child_snaps.clone(),
            });
            if child_snaps.is_empty() {
                info!(
                    root_pid,
                    "no child processes found yet — waiting for them to spawn"
                );
            } else {
                info!(
                    root_pid,
                    count = child_snaps.len(),
                    "discovered initial child processes"
                );
                for child in &child_snaps {
                    info!(root_pid, pid = child.pid, name = %child.name, state = %child.state, "  └─ child");
                }
            }
        } else {
            // Appeared
            if !appeared_pids.is_empty() {
                let appeared_snaps: Vec<ProcessSnapshot> = appeared_pids
                    .iter()
                    .filter_map(|pid| child_snaps.iter().find(|s| s.pid == *pid).cloned())
                    .collect();
                for s in &appeared_snaps {
                    info!(root_pid, pid = s.pid, name = %s.name, "child process appeared");
                }
                self.emit_event(ProcessTrackerEvent::ChildrenAppeared {
                    pid: root_pid,
                    children: appeared_snaps,
                });
            }

            // Disappeared
            if !disappeared_pids.is_empty() {
                for pid in &disappeared_pids {
                    warn!(root_pid, pid, "child process exited");
                }
                self.emit_event(ProcessTrackerEvent::ChildrenExited {
                    pid: root_pid,
                    children: disappeared_pids,
                });
            }
        }

        let root_process = self.get_root_process_mut(root_pid)?;

        // ----------------------------------------------------------------
        // Track whether we've ever seen children.
        // ----------------------------------------------------------------
        if !current_child_pids.is_empty() {
            root_process.children_ever_seen = true;
        }

        // ----------------------------------------------------------------
        // All children gone? Only fire on the transition, and only after
        // we've seen at least one child.
        // ----------------------------------------------------------------
        let all_children_gone = root_process.children_ever_seen
            && !root_process.prev_child_pids.is_empty()
            && current_child_pids.is_empty();
        let work_done =
            root_process.root_exited && root_process.root_appeared && current_child_pids.is_empty();

        if all_children_gone {
            info!(root_pid, "all child processes have exited");
            self.emit_event(ProcessTrackerEvent::AllChildrenGone { pid: root_pid });
        }
        if work_done {
            info!(root_pid, "work is done");
            self.get_root_process_mut(root_pid)?.work_done = true;
            self.emit_event(ProcessTrackerEvent::WorkComplete { pid: root_pid });
        }

        let root_process = self.get_root_process_mut(root_pid)?;
        root_process.last_children = child_snaps;
        root_process.prev_child_pids = current_child_pids;
        root_process.first_tick = false;
        Ok(())
    }

    fn set_top_processes(&mut self) {
        let mut all = self.source.usage();
        // Rebuild the cache fresh each tick so stale/reused pids never linger.
        let mut new_cache: HashMap<u32, ProcessSnapshot> = HashMap::new();
        let mut get_or_create = |pid: u32| -> Option<ProcessSnapshot> {
            if let Some(cached) = new_cache.get(&pid) {
                return Some(cached.clone());
            }
            self.source.snapshot(pid).inspect(|process| {
                new_cache.insert(pid, process.clone());
            })
        };
        all.sort_unstable_by_key(|b| std::cmp::Reverse(b.2));
        self.state.last_top_by_memory = all
            .iter()
            .take(self.limit_processes)
            .filter_map(|&(pid, _, _, _)| get_or_create(pid).map(|_| pid))
            .collect();
        all.sort_unstable_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        self.state.last_top_by_cpu = all
            .iter()
            .take(self.limit_processes)
            .filter_map(|&(pid, _, _, _)| get_or_create(pid).map(|_| pid))
            .collect();
        all.sort_unstable_by_key(|b| std::cmp::Reverse(b.3));
        self.state.last_top_by_disk = all
            .iter()
            .take(self.limit_processes)
            .filter_map(|&(pid, _, _, _)| get_or_create(pid).map(|_| pid))
            .collect();
        self.state.process_cache = new_cache;
    }

    fn collect_descendants(&self, root_pid: u32) -> Vec<ProcessSnapshot> {
        let mut children_map: HashMap<u32, Vec<u32>> = HashMap::new();
        for (pid, parent) in self.source.parents() {
            children_map.entry(parent).or_default().push(pid);
        }
        let mut result = Vec::new();
        let mut queue = vec![root_pid];
        while let Some(parent) = queue.pop() {
            if let Some(children) = children_map.get(&parent) {
                for pid in children {
                    if let Some(snap) = self.source.snapshot(*pid) {
                        result.push(snap);
                        queue.push(*pid);
                    }
                }
            }
        }
        result
    }

    /// Emits a `CommandExecuted` event for any mutating command.
    fn emit_command_event<T>(
        &self,
        user: DisplayUser,
        action: ProcessCommandAction,
        result: &Result<T>,
    ) {
        let (success, error) = match result {
            Ok(_) => (true, None),
            Err(e) => (false, Some(e.to_string())),
        };

        if success {
            info!(%user, action = %action, "process command executed");
        } else {
            warn!(%user, action = %action, error, "process command failed");
        }

        self.emit_event(ProcessTrackerEvent::CommandExecuted {
            user,
            action,
            success,
            error,
        });
    }
}

pub static PROCESS_TRACKER_QUERY_SENDER: OnceLock<mpsc::Sender<ProcessTrackerQuery>> =
    OnceLock::new();
pub static PROCESS_TRACKER_EVENT_SENDER: OnceLock<broadcast::Sender<ProcessTrackerEvent>> =
    OnceLock::new();
pub static PROCESS_TRACKER_COMMAND_SENDER: OnceLock<mpsc::Sender<ProcessTrackerCommand>> =
    OnceLock::new();

static PROCESS_TRACKER: OnceLock<Mutex<Option<ProcessTracker>>> = OnceLock::new();

pub fn init_process_tracker() {
    let settings = get_settings();
    if settings.trackers.pids.is_empty()
        && !settings.trackers.top_processes
        && !settings.commands.process
    {
        return;
    }
    let process_tracker = ProcessTracker::new(settings.trackers.pids.clone());
    let _ = PROCESS_TRACKER_QUERY_SENDER.set(process_tracker.channels.query_tx.clone());
    let _ = PROCESS_TRACKER_EVENT_SENDER.set(process_tracker.channels.event_tx.clone());
    if settings.commands.process {
        let _ = PROCESS_TRACKER_COMMAND_SENDER.set(process_tracker.channels.command_tx.clone());
    }
    let _ = PROCESS_TRACKER.set(Mutex::new(Some(process_tracker)));
}

pub fn start_process_tracker() {
    let Some(process_tracker) = PROCESS_TRACKER
        .get()
        .and_then(|cell| cell.lock().ok())
        .and_then(|mut guard| guard.take())
    else {
        return;
    };
    let settings = get_settings();
    tokio::spawn(async move {
        if let Err(e) = process_tracker.start_tracking_loop().await {
            error!(?e, "process tracker loop exited with error");
        }
    });
    info!("Process Tracker started");
    let pids: Vec<String> = settings
        .trackers
        .pids
        .iter()
        .map(std::string::ToString::to_string)
        .collect();
    if !pids.is_empty() {
        info!(
            pids = pids.join(", "),
            "Tracking process trees rooted at PID(s)"
        );
    }
    if settings.trackers.top_processes {
        info!(
            "Tracking top processes (limit {})",
            settings.trackers.limit_processes
        );
    }
}

#[cfg(test)]
#[path = "tracker_tests.rs"]
mod tests;
