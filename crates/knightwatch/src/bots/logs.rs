//! The last log lines of a failed unit or crashed container, for the bots only: they
//! never go into an event, so webhooks, history and the API cannot pass them on.

use std::{io, process::Stdio, time::Duration};
use tokio::{process::Command, time::Instant};

use crate::{prelude::*, utils::cut};

const MAX_LINES: usize = 10;
const MAX_LINE_CHARS: usize = 200;
/// UTF-16 units, which is how Telegram measures a message.
const MAX_UNITS: usize = 2_000;
const MAX_AGE: Duration = Duration::from_hours(1);
const READ_TIMEOUT: Duration = Duration::from_secs(2);
/// How long to skip reading after a timeout, so that a hanging journal cannot hold up
/// the notifier until its event queue overflows.
const PAUSE: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogTarget {
    Unit(String),
    /// The full container ID.
    Container(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogLines {
    /// Oldest first, never empty.
    Lines(Vec<String>),
    Empty,
    NoPermission,
    NoJournalctl,
    Failed,
}

impl LogLines {
    /// What to say instead of lines, with no full stop: `MarkdownV2` has to escape it.
    pub const fn missing(&self) -> &'static str {
        match self {
            Self::Empty => "No log lines in the last hour",
            Self::NoPermission => {
                "Can't read the logs: add the server's user to the `systemd-journal` group"
            }
            Self::NoJournalctl => "Can't read the logs: `journalctl` was not found",
            Self::Lines(_) | Self::Failed => "Can't read the logs",
        }
    }
}

/// The target to read, if anyone would see its lines.
pub fn wanted(enabled: bool, target: Option<LogTarget>, any_linked: bool) -> Option<LogTarget> {
    target.filter(|_| enabled && any_linked)
}

/// The version of an alert for one recipient: only linked people may see log lines.
pub fn pick<'a, T: ?Sized>(linked: bool, plain: &'a T, with_logs: Option<&'a T>) -> &'a T {
    with_logs.filter(|_| linked).unwrap_or(plain)
}

pub struct LogReader {
    paused_until: Option<Instant>,
}

impl LogReader {
    pub const fn new() -> Self {
        Self { paused_until: None }
    }

    pub async fn read(&mut self, target: &LogTarget) -> LogLines {
        self.limited(async {
            match target {
                LogTarget::Unit(name) => unit_lines(|system| journalctl(name, system)).await,
                LogTarget::Container(id) => container_lines(id).await,
            }
        })
        .await
    }

    async fn limited(&mut self, read: impl Future<Output = LogLines>) -> LogLines {
        if self.paused_until.is_some_and(|t| Instant::now() < t) {
            return LogLines::Failed;
        }
        if let Ok(lines) = tokio::time::timeout(READ_TIMEOUT, read).await {
            return lines;
        }
        warn!("reading logs for an alert timed out; skipping log lines for a minute");
        self.paused_until = Instant::now().checked_add(PAUSE);
        LogLines::Failed
    }
}

async fn container_lines(id: &str) -> LogLines {
    match crate::docker_tracker::container_logs(id, MAX_LINES, MAX_AGE).await {
        Ok(raw) => {
            let lines = clean(&raw);
            if lines.is_empty() {
                LogLines::Empty
            } else {
                LogLines::Lines(lines)
            }
        }
        Err(e) => {
            warn!(%e, id, "could not read a container's logs for an alert");
            LogLines::Failed
        }
    }
}

/// One finished run of `journalctl`.
struct Run {
    ok: bool,
    stdout: Vec<u8>,
    stderr: String,
}

/// `run` takes whether to add `--system`. The plain run comes first: the output of a
/// unit running as a normal user can be in that user's journal, which `--system` leaves
/// out. But without permission the plain run can print nothing and still succeed, while
/// `--system` fails.
async fn unit_lines<F>(run: impl Fn(bool) -> F) -> LogLines
where
    F: Future<Output = io::Result<Run>>,
{
    for system in [false, true] {
        let result = match run(system).await {
            Ok(result) => result,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return LogLines::NoJournalctl,
            Err(e) => {
                warn!(%e, "could not run journalctl for an alert");
                return LogLines::Failed;
            }
        };
        let lines = clean(&result.stdout);
        if !lines.is_empty() {
            return LogLines::Lines(lines);
        }
        if !result.ok {
            if result.stderr.contains("insufficient permissions") {
                return LogLines::NoPermission;
            }
            warn!(stderr = %result.stderr.trim(), "journalctl failed for an alert");
            return LogLines::Failed;
        }
    }
    LogLines::Empty
}

async fn journalctl(unit: &str, system: bool) -> io::Result<Run> {
    let mut command = Command::new("journalctl");
    command
        .arg(format!("--unit={unit}"))
        .arg(format!("--lines={MAX_LINES}"))
        .arg(format!("--since=-{}s", MAX_AGE.as_secs()))
        .args(["--output=cat", "--no-pager"])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    if system {
        command.arg("--system");
    }
    let output = command.output().await?;
    Ok(Run {
        ok: output.status.success(),
        stdout: output.stdout,
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// The last lines as plain text. Counts lines again: a journal entry can hold several.
fn clean(raw: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(raw);
    let mut lines: Vec<String> = text
        .lines()
        .rev()
        .map(plain)
        .filter(|line| !line.is_empty())
        .take(MAX_LINES)
        .collect();
    lines.reverse();
    lines
}

/// `line` without terminal escape sequences and control characters, cut to length.
fn plain(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => skip_escape(&mut chars),
            '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    cut(out.trim_end(), MAX_LINE_CHARS)
}

/// Skips the rest of a terminal escape sequence, whose ESC is already taken.
fn skip_escape(chars: &mut std::str::Chars) {
    match chars.next() {
        // colours and cursor moves, up to a letter
        Some('[') => {
            chars.find(|c| ('@'..='~').contains(c));
        }
        // titles and links, up to BEL or ESC \
        Some(']') => {
            if chars.find(|c| matches!(c, '\x07' | '\x1b')) == Some('\x1b') {
                chars.next();
            }
        }
        // character sets take one more character
        Some('(' | ')') => {
            chars.next();
        }
        _ => {}
    }
}

/// The lines escaped and joined, without the oldest ones if they are too long together.
/// Never cuts inside a line, which could break an escape.
pub fn fit(lines: &[String], escape: impl Fn(&str) -> String) -> String {
    let mut used: usize = 0;
    let mut kept: Vec<String> = lines
        .iter()
        .rev()
        .map(|line| escape(line))
        .take_while(|line| {
            used = used.saturating_add(line.encode_utf16().count().saturating_add(1));
            used <= MAX_UNITS
        })
        .collect();
    kept.reverse();
    kept.join("\n")
}

#[cfg(test)]
#[path = "logs_tests.rs"]
mod tests;
