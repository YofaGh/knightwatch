//! Tells the user, at most once a day, when a newer kwctl is out. The check runs
//! in the background while the command does; its result is kept in a small
//! cache file, so most runs never touch the network.

use serde::{Deserialize, Serialize};
use std::{
    io::IsTerminal,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::task::JoinHandle;

use crate::{
    Commands, PACKAGE,
    colors::{DIM, RESET},
};

const HOUR: u64 = 60 * 60;
const DAY: u64 = 24 * HOUR;
/// How long a finished command waits for an unfinished check; one GitHub
/// request alone takes about two seconds.
const WAIT: Duration = Duration::from_secs(3);

type Check = JoinHandle<Result<Option<String>, kw_update::UpdateError>>;

#[derive(Serialize, Deserialize, Default)]
struct Cache {
    /// Unix seconds of the last finished check.
    #[serde(default)]
    checked_at: u64,
    /// Newest release found by the last finished check.
    #[serde(default)]
    latest: Option<String>,
    /// Unix seconds the notice was last printed.
    #[serde(default)]
    shown_at: u64,
}

/// A day or more apart, either way (a clock that went back doesn't block forever).
const fn a_day_apart(then: u64, now: u64) -> bool {
    now.abs_diff(then) >= DAY
}

fn notice(current: &str, latest: &str) -> String {
    format!("kwctl {latest} is available (you have {current}). Run \"kwctl update\" to install it.")
}

/// The notice to print now, if any.
fn due_notice(cache: &Cache, current: &str, now: u64) -> Option<String> {
    let latest = cache.latest.as_deref()?;
    (kw_update::newer(current, latest) && a_day_apart(cache.shown_at, now))
        .then(|| notice(current, latest))
}

fn cache_path() -> Option<PathBuf> {
    directories::ProjectDirs::from("com", "", "knightwatch")
        .map(|dirs| dirs.cache_dir().join("kwctl-update-check.json"))
}

fn read_cache() -> Cache {
    cache_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write_cache(cache: &Cache) {
    let Some(path) = cache_path() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string(cache) {
        let _ = std::fs::write(path, text);
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub struct Pending {
    cache: Cache,
    check: Option<Check>,
}

/// Starts a check in the background when one is due and someone will see the notice.
pub fn start(command: &Commands) -> Option<Pending> {
    if matches!(command, Commands::Update)
        || std::env::var_os("KW_NO_UPDATE_CHECK").is_some()
        || !std::io::stderr().is_terminal()
    {
        return None;
    }
    let cache = read_cache();
    let check = a_day_apart(cache.checked_at, now())
        .then(|| tokio::spawn(async { kw_update::check(&PACKAGE).await }));
    Some(Pending { cache, check })
}

/// Records a check's result. A failed one also counts, so being offline
/// doesn't slow every command; a cut-off one (`None`) is retried in an hour.
fn record(cache: &mut Cache, result: Option<Result<Option<String>, ()>>, now: u64) {
    match result {
        Some(Ok(latest)) => {
            cache.latest = latest;
            cache.checked_at = now;
        }
        Some(Err(())) => cache.checked_at = now,
        None => cache.checked_at = now.saturating_sub(DAY - HOUR),
    }
}

/// Prints the notice if one is due and saves the cache.
#[allow(clippy::print_stderr)]
fn settle(pending: &mut Pending) {
    let now = now();
    if let Some(line) = due_notice(&pending.cache, PACKAGE.current_version, now) {
        eprintln!("{DIM}{line}{RESET}");
        pending.cache.shown_at = now;
    }
    write_cache(&pending.cache);
}

/// After a command: waits briefly for the check, then maybe prints the notice.
pub async fn finish(pending: Option<Pending>) {
    let Some(mut pending) = pending else { return };
    if let Some(check) = pending.check.take() {
        let result = match tokio::time::timeout(WAIT, check).await {
            Ok(Ok(Ok(latest))) => Some(Ok(latest)),
            Ok(_) => Some(Err(())),
            Err(_) => None,
        };
        record(&mut pending.cache, result, now());
    }
    settle(&mut pending);
}

/// In interactive mode, before each prompt: never waits, prints the notice once.
pub fn show_if_ready(pending: &mut Option<Pending>) {
    let Some(p) = pending else { return };
    if p.check.as_ref().is_some_and(|c| !c.is_finished()) {
        return;
    }
    if let Some(check) = p.check.take() {
        let result = match futures::FutureExt::now_or_never(check) {
            Some(Ok(Ok(latest))) => Ok(latest),
            _ => Err(()),
        };
        record(&mut p.cache, Some(result), now());
    }
    settle(p);
    *pending = None;
}

#[cfg(test)]
#[path = "update_notice_tests.rs"]
mod tests;
