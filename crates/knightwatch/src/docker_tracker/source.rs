use bollard::Docker;
use futures::{Stream, StreamExt, future::BoxFuture};
use std::{
    collections::HashMap,
    future::Future,
    pin::pin,
    time::{Duration, UNIX_EPOCH},
};
use tokio::sync::mpsc;

use kw_types::docker::{ContainerSnapshot, ContainerStats};

use crate::prelude::*;

/// What the tracker needs from Docker, so its diff logic can run on a fake in tests.
pub trait DockerSource: Send + Sync {
    /// Every container in any state, without stats.
    fn list(&self) -> impl Future<Output = Result<Vec<ContainerSnapshot>>> + Send;
    /// `None` if the stats could not be read.
    fn stats(&self, id: &str) -> impl Future<Output = Option<ContainerStats>> + Send;
    fn stop(&self, id: &str, timeout_secs: Option<i32>) -> impl Future<Output = Result<()>> + Send;
    fn kill(&self, id: &str, signal: Option<&str>) -> impl Future<Output = Result<()>> + Send;
    fn start(&self, id: &str) -> impl Future<Output = Result<()>> + Send;
    fn restart(
        &self,
        id: &str,
        timeout_secs: Option<i32>,
    ) -> impl Future<Output = Result<()>> + Send;
    fn pause(&self, id: &str) -> impl Future<Output = Result<()>> + Send;
    fn unpause(&self, id: &str) -> impl Future<Output = Result<()>> + Send;
    /// A task that forwards `(id, name)` of each OOM-killed container to `oom_tx`.
    fn oom_listener(&self, oom_tx: mpsc::Sender<(String, String)>) -> BoxFuture<'static, ()>;
}

#[derive(Clone)]
pub struct BollardSource(pub Docker);

impl DockerSource for BollardSource {
    async fn list(&self) -> Result<Vec<ContainerSnapshot>> {
        let mut filters = HashMap::new();
        filters.insert(
            "status".to_string(),
            vec![
                "created".to_string(),
                "removing".to_string(),
                "running".to_string(),
                "paused".to_string(),
                "restarting".to_string(),
                "exited".to_string(),
                "dead".to_string(),
            ],
        );

        let options = bollard::query_parameters::ListContainersOptionsBuilder::default()
            .all(true)
            .filters(&filters)
            .build();

        let summaries = self
            .0
            .list_containers(Some(options))
            .await
            .map_err(|err| Error::bollard_error(&err))?;

        Ok(summaries
            .iter()
            .filter_map(ContainerSnapshot::from_summary)
            .collect())
    }

    async fn stats(&self, id: &str) -> Option<ContainerStats> {
        let options = bollard::query_parameters::StatsOptionsBuilder::default()
            .stream(false)
            .one_shot(true)
            .build();
        let stats = self.0.stats(id, Some(options)).next().await?.ok()?;
        Some(ContainerStats::from_bollard(&stats))
    }

    async fn stop(&self, id: &str, timeout_secs: Option<i32>) -> Result<()> {
        let opts = timeout_secs.map(|t| {
            bollard::query_parameters::StopContainerOptionsBuilder::default()
                .t(t)
                .build()
        });
        self.0
            .stop_container(id, opts)
            .await
            .map_err(|err| Error::bollard_error(&err))
    }

    async fn kill(&self, id: &str, signal: Option<&str>) -> Result<()> {
        let opts = signal.map(|s| {
            bollard::query_parameters::KillContainerOptionsBuilder::default()
                .signal(s)
                .build()
        });
        self.0
            .kill_container(id, opts)
            .await
            .map_err(|err| Error::bollard_error(&err))
    }

    async fn start(&self, id: &str) -> Result<()> {
        self.0
            .start_container(id, None)
            .await
            .map_err(|err| Error::bollard_error(&err))
    }

    async fn restart(&self, id: &str, timeout_secs: Option<i32>) -> Result<()> {
        let opts = timeout_secs.map(|t| {
            bollard::query_parameters::RestartContainerOptionsBuilder::default()
                .t(t)
                .build()
        });
        self.0
            .restart_container(id, opts)
            .await
            .map_err(|err| Error::bollard_error(&err))
    }

    async fn pause(&self, id: &str) -> Result<()> {
        self.0
            .pause_container(id)
            .await
            .map_err(|err| Error::bollard_error(&err))
    }

    async fn unpause(&self, id: &str) -> Result<()> {
        self.0
            .unpause_container(id)
            .await
            .map_err(|err| Error::bollard_error(&err))
    }

    fn oom_listener(&self, oom_tx: mpsc::Sender<(String, String)>) -> BoxFuture<'static, ()> {
        Box::pin(docker_event_listener(self.0.clone(), oom_tx))
    }
}

/// The container's last `lines` lines of output that are younger than `since`.
pub async fn read_logs(
    docker: &Docker,
    id: &str,
    lines: usize,
    since: Duration,
) -> Result<Vec<u8>> {
    let from = UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .saturating_sub(since);
    let options = bollard::query_parameters::LogsOptionsBuilder::default()
        .stdout(true)
        .stderr(true)
        .tail(&lines.to_string())
        .since(i32::try_from(from.as_secs()).unwrap_or_default())
        .build();
    let mut chunks = pin!(docker.logs(id, Some(options)));
    let mut logs = Vec::new();
    while let Some(chunk) = chunks.next().await {
        logs.extend(
            chunk
                .map_err(|err| Error::bollard_error(&err))?
                .into_bytes(),
        );
    }
    Ok(logs)
}

// ============================================================================
// Docker event stream listener (OOM events only)
// ============================================================================

async fn docker_event_listener(docker: Docker, oom_tx: mpsc::Sender<(String, String)>) {
    let mut filters = HashMap::new();
    filters.insert("type".to_string(), vec!["container".to_string()]);
    filters.insert("event".to_string(), vec!["oom".to_string()]);

    let opts = bollard::query_parameters::EventsOptionsBuilder::default()
        .filters(&filters)
        .build();

    listen_for_oom(|| docker.events(Some(opts.clone())), oom_tx).await;
}

const RECONNECT_DELAY: std::time::Duration = std::time::Duration::from_secs(5);

type EventItem = std::result::Result<bollard::models::EventMessage, bollard::errors::Error>;

/// Forwards OOM events from `connect`'s stream, opening a new one `RECONNECT_DELAY`
/// after each error or end, until nobody is listening.
// shortcut: OOM events during the 5 s gap are missed, pass `since` to the new stream if that matters.
pub async fn listen_for_oom<S: Stream<Item = EventItem>>(
    mut connect: impl FnMut() -> S,
    oom_tx: mpsc::Sender<(String, String)>,
) {
    loop {
        forward_oom_events(connect(), &oom_tx).await;
        if oom_tx.is_closed() {
            return;
        }
        tokio::select! {
            () = oom_tx.closed() => return,
            () = tokio::time::sleep(RECONNECT_DELAY) => {}
        }
    }
}

/// Forwards until the stream errors or ends, or nobody is listening.
pub async fn forward_oom_events(
    stream: impl Stream<Item = EventItem>,
    oom_tx: &mpsc::Sender<(String, String)>,
) {
    let mut stream = pin!(stream);

    while let Some(event_result) = stream.next().await {
        match event_result {
            Ok(event) => {
                let id = event
                    .actor
                    .as_ref()
                    .and_then(|a| a.id.clone())
                    .unwrap_or_default();
                let name = event
                    .actor
                    .as_ref()
                    .and_then(|a| a.attributes.as_ref())
                    .and_then(|attrs| attrs.get("name"))
                    .cloned()
                    .unwrap_or_else(|| id.chars().take(12).collect());

                if oom_tx.send((id, name)).await.is_err() {
                    return;
                }
            }
            Err(e) => {
                error!(?e, "docker event stream error; reconnecting in 5 s");
                return;
            }
        }
    }
    warn!("docker event stream ended; reconnecting in 5 s");
}
