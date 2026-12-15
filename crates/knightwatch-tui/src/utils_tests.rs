#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use std::time::{Duration, UNIX_EPOCH};

use super::*;

fn at(secs: u64) -> String {
    iso_utc(UNIX_EPOCH + Duration::from_secs(secs))
}

#[test]
fn iso_utc_formats_epoch() {
    assert_eq!(iso_utc(UNIX_EPOCH), "1970-01-01T00:00:00+00:00");
}

#[test]
fn iso_utc_formats_known_date() {
    assert_eq!(at(1_762_257_600), "2025-11-04T12:00:00+00:00");
}

#[test]
fn iso_utc_handles_leap_day() {
    assert_eq!(at(1_709_164_800), "2024-02-29T00:00:00+00:00");
}

#[test]
fn iso_utc_clamps_before_epoch() {
    assert_eq!(
        iso_utc(UNIX_EPOCH - Duration::from_secs(5)),
        "1970-01-01T00:00:00+00:00"
    );
}

#[test]
fn newest_first_sorts_an_oldest_first_response() {
    use kw_types::event::{EventSource, StoredEvent};
    let at = |name: &str, t: &str| StoredEvent {
        event: name.into(),
        timestamp: t.into(),
        source: EventSource::Systemd,
        data: serde_json::json!({}),
    };
    let sorted = newest_first(vec![
        at("a", "2026-11-04T10:00:00+00:00"),
        at("b", "2026-11-04T11:00:00+00:00"),
        at("c", "2026-11-04T11:00:00+00:00"),
        at("d", "2026-11-05T01:00:00.5+00:00"),
    ]);
    let names: Vec<_> = sorted.iter().map(|e| e.event.as_str()).collect();
    assert_eq!(names, ["d", "c", "b", "a"]);
}
