use std::{
    collections::HashMap,
    fmt,
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use tokio::sync::broadcast;

use crate::prelude::*;

const MUTE_LENGTH: Duration = Duration::from_hours(1);

/// What a mute silences. Containers go by name, as a recreated one gets a new ID.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MuteTarget {
    Cpu,
    Memory,
    Battery,
    /// Mount point
    Disk(String),
    Unit(String),
    Container(String),
}

impl MuteTarget {
    /// The kind, and the name for the kinds that have one, as button data carries them.
    pub const fn parts(&self) -> (&'static str, Option<&String>) {
        match self {
            Self::Cpu => ("cpu", None),
            Self::Memory => ("memory", None),
            Self::Battery => ("battery", None),
            Self::Disk(name) => ("disk", Some(name)),
            Self::Unit(name) => ("unit", Some(name)),
            Self::Container(name) => ("container", Some(name)),
        }
    }

    pub fn from_parts(kind: &str, name: Option<String>) -> Option<Self> {
        match (kind, name) {
            ("cpu", None) => Some(Self::Cpu),
            ("memory", None) => Some(Self::Memory),
            ("battery", None) => Some(Self::Battery),
            ("disk", Some(name)) => Some(Self::Disk(name)),
            ("unit", Some(name)) => Some(Self::Unit(name)),
            ("container", Some(name)) => Some(Self::Container(name)),
            _ => None,
        }
    }
}

impl fmt::Display for MuteTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cpu => f.write_str("CPU"),
            Self::Memory => f.write_str("memory"),
            Self::Battery => f.write_str("battery"),
            Self::Disk(name) => write!(f, "disk {name}"),
            Self::Unit(name) => f.write_str(name),
            Self::Container(name) => write!(f, "container {name}"),
        }
    }
}

/// Tells both bots that someone muted or unmuted a target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MuteNote {
    pub user: String,
    pub target: MuteTarget,
    pub muted: bool,
}

/// When each target was muted.
#[derive(Default)]
struct Mutes(HashMap<MuteTarget, Instant>);

impl Mutes {
    /// Muting again restarts the hour.
    fn mute(&mut self, target: MuteTarget, now: Instant) {
        self.0.retain(|_, since| still_on(*since, now));
        self.0.insert(target, now);
    }

    /// False if it was not muted.
    fn unmute(&mut self, target: &MuteTarget, now: Instant) -> bool {
        self.0
            .remove(target)
            .is_some_and(|since| still_on(since, now))
    }

    fn is_muted(&self, target: &MuteTarget, now: Instant) -> bool {
        self.0
            .get(target)
            .is_some_and(|since| still_on(*since, now))
    }
}

fn still_on(since: Instant, now: Instant) -> bool {
    now.saturating_duration_since(since) < MUTE_LENGTH
}

// Shared by both bots, and gone on restart.
static MUTES: LazyLock<Mutex<Mutes>> = LazyLock::new(Mutex::default);
static NOTES: LazyLock<broadcast::Sender<MuteNote>> = LazyLock::new(|| broadcast::channel(64).0);

fn mutes() -> MutexGuard<'static, Mutes> {
    MUTES.lock().unwrap_or_else(PoisonError::into_inner)
}

fn announce(user: &DisplayUser, target: MuteTarget, muted: bool) {
    // Err means no bot is listening, which is fine.
    let _ = NOTES.send(MuteNote {
        user: user.to_string(),
        target,
        muted,
    });
}

/// Silences the target's alerts for an hour, in both bots and for everyone.
pub fn mute(user: &DisplayUser, target: MuteTarget) {
    mutes().mute(target.clone(), Instant::now());
    info!(%user, %target, "alerts muted");
    announce(user, target, true);
}

/// False, telling no one, if the target was not muted.
pub fn unmute(user: &DisplayUser, target: &MuteTarget) -> bool {
    let was_muted = mutes().unmute(target, Instant::now());
    if was_muted {
        info!(%user, %target, "alerts unmuted");
        announce(user, target.clone(), false);
    }
    was_muted
}

pub fn is_muted(target: &MuteTarget) -> bool {
    mutes().is_muted(target, Instant::now())
}

pub fn subscribe_notes() -> broadcast::Receiver<MuteNote> {
    NOTES.subscribe()
}

#[cfg(test)]
#[path = "mutes_tests.rs"]
mod tests;
