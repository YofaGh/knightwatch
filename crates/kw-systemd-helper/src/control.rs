use anyhow::Result;
use futures::StreamExt;
use zbus::Connection;

use kw_types::systemd::ServiceAction;

use crate::proxies::{SystemdManagerProxy, SystemdUnitProxy};

/// Starts, stops, restarts or reloads a unit and waits (up to 30 s) for its job
/// to finish. Needs a system-bus connection allowed to manage units (root).
///
/// # Errors
/// A D-Bus failure, a 30 s timeout, or a job that ends other than `done`
/// (the message then carries the unit's active and sub state).
pub async fn control_unit(conn: &Connection, unit_name: &str, action: ServiceAction) -> Result<()> {
    let manager = SystemdManagerProxy::new(conn).await?;

    // Subscribe BEFORE issuing the call, so we can't miss a fast completion.
    let mut job_removed = manager.receive_job_removed().await?;

    let mode = "replace";
    let job_path = match action {
        ServiceAction::Start => manager.start_unit(unit_name, mode).await?,
        ServiceAction::Stop => manager.stop_unit(unit_name, mode).await?,
        ServiceAction::Restart => manager.restart_unit(unit_name, mode).await?,
        ServiceAction::Reload => manager.reload_unit(unit_name, mode).await?,
    };

    let result = loop {
        let Some(signal) =
            tokio::time::timeout(std::time::Duration::from_secs(30), job_removed.next())
                .await
                .map_err(|_| anyhow::anyhow!("timed out waiting for systemd job to finish"))?
        else {
            anyhow::bail!("job signal stream ended unexpectedly");
        };

        let args = signal.args()?;
        if args.job() == &job_path {
            break args.result().clone();
        }
        // A JobRemoved for some other unit's job — keep waiting for ours.
    };

    match result.as_str() {
        "done" => Ok(()),
        "canceled" => {
            // Superseded by a later job (e.g. bus-activation bounced it
            // straight back). Not a failure of our call, but worth saying so.
            anyhow::bail!(
                "job for {unit_name} was superseded by another job before it completed \
                 (often caused by D-Bus/socket activation restarting the unit)"
            )
        }
        other => {
            let reason = fetch_failure_reason(conn, unit_name).await;
            anyhow::bail!("{unit_name} {action:?} finished with result '{other}'{reason}")
        }
    }
}

async fn fetch_failure_reason(conn: &Connection, unit_name: &str) -> String {
    let Ok(manager) = SystemdManagerProxy::new(conn).await else {
        return String::new();
    };
    let Ok(unit_path) = manager.get_unit(unit_name).await else {
        return String::new();
    };
    let Ok(builder) = SystemdUnitProxy::builder(conn).path(unit_path) else {
        return String::new();
    };
    let Ok(unit_proxy) = builder.build().await else {
        return String::new();
    };
    let active = unit_proxy.active_state().await.unwrap_or_default();
    let sub = unit_proxy.sub_state().await.unwrap_or_default();
    format!(" (active_state={active}, sub_state={sub})")
}
