#![allow(
    clippy::unwrap_used,
    clippy::unreachable,
    clippy::unnecessary_wraps,
    clippy::future_not_send
)]

use std::{
    cell::RefCell,
    future::{pending, ready},
    io,
    time::Duration,
};
use tokio::time::Instant;

use super::*;

const NO_PERMISSION: &str = "No journal files were opened due to insufficient permissions.\n";

fn units(s: &str) -> usize {
    s.encode_utf16().count()
}

// ─────────────────────────────────────────────────────────────────────────────
// cleaning and fitting
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn cleaning_removes_colours_and_control_characters() {
    assert_eq!(
        clean(b"\x1b[31mred\x1b[0m\ta\x07\r\n\n  \nb"),
        ["red a", "b"]
    );
    assert_eq!(
        clean(b"\x1b]0;title\x07text\n\x1b]8;;http://x\x1b\\link\n\x1b(Bplain"),
        ["text", "link", "plain"]
    );
}

#[test]
fn cleaning_keeps_the_last_ten_lines_and_cuts_long_ones() {
    let raw: Vec<String> = (0..12)
        .map(|n| format!("{n:02}{}", "x".repeat(298)))
        .collect();

    let lines = clean(raw.join("\n").as_bytes());

    assert_eq!(lines.len(), 10);
    assert!(lines.first().unwrap().starts_with("02"));
    assert!(lines.last().unwrap().starts_with("11"));
    for line in &lines {
        assert_eq!(line.chars().count(), 200);
        assert!(line.ends_with('…'));
    }
}

#[test]
fn cleaning_survives_bytes_that_are_not_utf8() {
    assert_eq!(clean(b"a\xffb").len(), 1);
}

#[test]
fn fit_keeps_short_logs_whole() {
    assert_eq!(fit(&["a".into(), "b".into()], str::to_string), "a\nb");
}

#[test]
fn fit_drops_the_oldest_lines_first() {
    let lines: Vec<String> = (0..10)
        .map(|n| format!("{n}{}", "😀".repeat(199)))
        .collect();

    let text = fit(&lines, str::to_string);

    assert!(units(&text) <= 2_000, "{}", units(&text));
    let kept: Vec<&str> = text.lines().collect();
    assert!(!kept.is_empty() && kept.len() < 10);
    assert!(lines.ends_with(&kept.iter().map(ToString::to_string).collect::<Vec<_>>()));
}

#[test]
fn fit_counts_the_escaped_text() {
    let lines = vec!["&".repeat(200); 10];
    let text = fit(&lines, |l| l.replace('&', "&amp;"));
    assert!(!text.is_empty() && units(&text) <= 2_000);
}

// ─────────────────────────────────────────────────────────────────────────────
// the journal
// ─────────────────────────────────────────────────────────────────────────────

fn ran(ok: bool, stdout: &str, stderr: &str) -> io::Result<Run> {
    Ok(Run {
        ok,
        stdout: stdout.into(),
        stderr: stderr.into(),
    })
}

/// The result, and whether each run was the `--system` one.
async fn journal(
    plain: impl Fn() -> io::Result<Run>,
    system: impl Fn() -> io::Result<Run>,
) -> (LogLines, Vec<bool>) {
    let runs = RefCell::new(Vec::new());
    let lines = unit_lines(|with_system| {
        runs.borrow_mut().push(with_system);
        ready(if with_system { system() } else { plain() })
    })
    .await;
    (lines, runs.into_inner())
}

#[tokio::test]
async fn journal_lines_are_returned() {
    let (lines, runs) = journal(|| ran(true, "one\ntwo\n", ""), || unreachable!()).await;
    assert_eq!(lines, LogLines::Lines(vec!["one".into(), "two".into()]));
    assert_eq!(runs, [false]);
}

#[tokio::test]
async fn silent_lack_of_permission_is_reported() {
    let (lines, runs) = journal(|| ran(true, "", ""), || ran(false, "", NO_PERMISSION)).await;
    assert_eq!(lines, LogLines::NoPermission);
    assert_eq!(runs, [false, true]);
}

#[tokio::test]
async fn an_open_refusal_is_reported() {
    let (lines, _) = journal(|| ran(false, "", NO_PERMISSION), || unreachable!()).await;
    assert_eq!(lines, LogLines::NoPermission);
}

#[tokio::test]
async fn a_quiet_unit_is_empty() {
    let (lines, _) = journal(|| ran(true, "", ""), || ran(true, "", "")).await;
    assert_eq!(lines, LogLines::Empty);
}

#[tokio::test]
async fn a_missing_journalctl_is_reported() {
    let (lines, _) = journal(|| Err(io::ErrorKind::NotFound.into()), || unreachable!()).await;
    assert_eq!(lines, LogLines::NoJournalctl);
}

#[tokio::test]
async fn other_journal_failures_are_failed() {
    let (lines, _) = journal(|| ran(false, "", "Failed to parse"), || unreachable!()).await;
    assert_eq!(lines, LogLines::Failed);
    let (lines, _) = journal(|| Err(io::Error::other("no")), || unreachable!()).await;
    assert_eq!(lines, LogLines::Failed);
}

// ─────────────────────────────────────────────────────────────────────────────
// the time limit
// ─────────────────────────────────────────────────────────────────────────────

#[tokio::test(start_paused = true)]
async fn a_timeout_pauses_reading() {
    let mut reader = LogReader::new();
    let start = Instant::now();

    assert_eq!(reader.limited(pending()).await, LogLines::Failed);
    assert_eq!(start.elapsed().as_secs(), 2);

    // still paused: this reader would panic if it ran
    let skipped = reader.limited(async { unreachable!() }).await;
    assert_eq!(skipped, LogLines::Failed);
    assert_eq!(start.elapsed().as_secs(), 2);

    tokio::time::advance(Duration::from_secs(60)).await;
    assert_eq!(
        reader.limited(async { LogLines::Empty }).await,
        LogLines::Empty
    );
}

#[tokio::test(start_paused = true)]
async fn a_failed_read_does_not_pause_reading() {
    let mut reader = LogReader::new();
    let _ = reader.limited(async { LogLines::Failed }).await;
    assert_eq!(
        reader.limited(async { LogLines::Empty }).await,
        LogLines::Empty
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// who gets lines
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn lines_are_wanted_only_when_on_and_someone_is_linked() {
    let target = || Some(LogTarget::Unit("a.service".into()));
    assert_eq!(wanted(true, target(), true), target());
    assert_eq!(wanted(false, target(), true), None);
    assert_eq!(wanted(true, None, true), None);
    assert_eq!(wanted(true, target(), false), None);
}

#[test]
fn only_linked_recipients_get_lines() {
    assert_eq!(pick(true, "plain", Some("logs")), "logs");
    assert_eq!(pick(false, "plain", Some("logs")), "plain");
    assert_eq!(pick(true, "plain", None), "plain");
}
