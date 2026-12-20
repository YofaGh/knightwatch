//! Checks GitHub for a newer knightwatch on its own, and installs one when the
//! dashboard asks. Installing never restarts the server.

use std::{
    io,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use kw_types::api::UpdateStatus;

use crate::prelude::*;

pub const PACKAGE: kw_update::Package = kw_update::Package {
    crate_name: "knightwatch",
    bin_name: "knightwatch",
    current_version: env!("CARGO_PKG_VERSION"),
    headless: cfg!(not(feature = "screenshot")),
    with_helper: cfg!(target_os = "linux"),
};

/// Why the container build refuses to check, toggle or install updates.
pub const IN_CONTAINER: &str = "running in a container: pull a new image instead";

const CHECK_EVERY: Duration = Duration::from_hours(24);

static ENABLED: AtomicBool = AtomicBool::new(true);
static INSTALLING: AtomicBool = AtomicBool::new(false);
/// Wakes the check loop when the check is turned on.
static WAKE: Notify = Notify::const_new();
static STATE: Mutex<State> = Mutex::new(State {
    latest: None,
    installed: None,
    logged: None,
});

#[derive(Debug, Default)]
struct State {
    latest: Option<String>,
    installed: Option<String>,
    /// The last version written to the log, so each is logged once.
    logged: Option<String>,
}

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Sets the automatic check from the config file, before the loop starts.
pub fn init(enabled: bool) {
    ENABLED.store(enabled && !cfg!(feature = "container"), Ordering::Relaxed);
}

pub fn status() -> UpdateStatus {
    let state = state();
    UpdateStatus {
        current: PACKAGE.current_version.to_string(),
        latest: state.latest.clone(),
        installed: state.installed.clone(),
        check_enabled: ENABLED.load(Ordering::Relaxed),
    }
}

/// Turns the automatic check on or off and saves it to `config.toml`.
pub fn set_enabled(enabled: bool) -> Result<()> {
    if cfg!(feature = "container") {
        return Err(Error::Other(IN_CONTAINER.to_string()));
    }
    crate::config::set_update_check(crate::config::config_path()?, enabled)?;
    ENABLED.store(enabled, Ordering::Relaxed);
    if enabled {
        WAKE.notify_one();
    }
    Ok(())
}

/// Stores a check's result; returns the log line when the version is new to the log.
fn record(state: &mut State, current: &str, latest: Option<String>) -> Option<String> {
    state.latest.clone_from(&latest);
    let latest = latest?;
    if state.logged.as_deref() == Some(latest.as_str()) {
        return None;
    }
    state.logged = Some(latest.clone());
    Some(format!(
        "knightwatch {latest} is available (you have {current}). Run \"knightwatch update\" to install it. \
         To turn off this check: \"knightwatch config set update-check false\", or the dashboard's Settings page."
    ))
}

/// Checks at start, then every day or when the check is turned back on.
pub async fn run_check_loop(cancel: CancellationToken) {
    loop {
        if ENABLED.load(Ordering::Relaxed) {
            match kw_update::check(&PACKAGE).await {
                Ok(latest) => {
                    let line = record(&mut state(), PACKAGE.current_version, latest);
                    if let Some(line) = line {
                        info!("{line}");
                    }
                }
                Err(e) => debug!("update check failed: {e}"),
            }
        }
        tokio::select! {
            () = tokio::time::sleep(CHECK_EVERY) => {}
            () = WAKE.notified() => {}
            () = cancel.cancelled() => return,
        }
    }
}

pub enum InstallError {
    /// Another install is already running.
    Busy,
    Failed(String),
}

/// What the dashboard shows for a failed install.
fn install_error_text(e: &kw_update::UpdateError) -> String {
    match e {
        kw_update::UpdateError::Io { path, source }
            if source.kind() == io::ErrorKind::PermissionDenied =>
        {
            format!(
                "cannot write {}: run \"sudo knightwatch update\" on the machine",
                path.display()
            )
        }
        other => other.to_string(),
    }
}

/// Installs the newest release. Runs in its own task, so it finishes even if
/// the request that started it times out.
pub async fn install() -> std::result::Result<String, InstallError> {
    if cfg!(feature = "container") {
        return Err(InstallError::Failed(IN_CONTAINER.to_string()));
    }
    if INSTALLING.swap(true, Ordering::AcqRel) {
        return Err(InstallError::Busy);
    }
    let result = tokio::spawn(async {
        let result = kw_update::update(&PACKAGE).await;
        if let Ok(kw_update::Outcome::Updated { to, .. }) = &result {
            state().installed = Some(to.clone());
        }
        INSTALLING.store(false, Ordering::Release);
        result
    })
    .await;
    match result {
        Ok(Ok(outcome)) => Ok(kw_update::describe(&PACKAGE, &outcome)),
        Ok(Err(e)) => Err(InstallError::Failed(install_error_text(&e))),
        Err(e) => {
            INSTALLING.store(false, Ordering::Release);
            Err(InstallError::Failed(format!("update stopped: {e}")))
        }
    }
}

#[cfg(test)]
#[path = "update_tests.rs"]
mod tests;
