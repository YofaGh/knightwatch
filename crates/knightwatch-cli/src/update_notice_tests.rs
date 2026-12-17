#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use super::*;

const NOW: u64 = 1_800_000_000;

#[test]
fn checks_and_notices_are_a_day_apart() {
    assert!(a_day_apart(0, NOW));
    assert!(!a_day_apart(NOW - 100, NOW));
    assert!(a_day_apart(NOW - DAY, NOW));
    // a clock that went backwards doesn't block them forever
    assert!(a_day_apart(NOW + DAY * 2, NOW));
}

#[test]
fn the_notice_shows_a_newer_version_once_a_day() {
    let mut cache = Cache {
        checked_at: NOW,
        latest: Some("2.1.0".to_string()),
        shown_at: 0,
    };
    assert_eq!(
        due_notice(&cache, "2.0.0", NOW).as_deref(),
        Some("kwctl 2.1.0 is available (you have 2.0.0). Run \"kwctl update\" to install it.")
    );
    cache.shown_at = NOW - 100;
    assert_eq!(due_notice(&cache, "2.0.0", NOW), None);
    cache.shown_at = 0;
    assert_eq!(due_notice(&cache, "2.1.0", NOW), None);
    cache.latest = None;
    assert_eq!(due_notice(&cache, "2.0.0", NOW), None);
}

#[test]
fn update_itself_never_checks() {
    assert!(start(&Commands::Update).is_none());
}

#[test]
fn an_old_or_partial_cache_still_loads() {
    let cache: Cache = serde_json::from_str(r#"{"checked_at":5}"#).unwrap();
    assert_eq!(cache.checked_at, 5);
    assert_eq!(cache.latest, None);
    assert_eq!(cache.shown_at, 0);
}

#[test]
fn a_finished_check_waits_a_day_and_a_cut_off_one_an_hour() {
    let mut cache = Cache::default();
    record(&mut cache, Some(Ok(Some("2.1.0".to_string()))), NOW);
    assert_eq!(
        (cache.checked_at, cache.latest.as_deref()),
        (NOW, Some("2.1.0"))
    );

    // a failed check keeps what an earlier one found
    record(&mut cache, Some(Err(())), NOW + 5);
    assert_eq!(
        (cache.checked_at, cache.latest.as_deref()),
        (NOW + 5, Some("2.1.0"))
    );

    record(&mut cache, None, NOW);
    assert!(!a_day_apart(cache.checked_at, NOW + HOUR - 1));
    assert!(a_day_apart(cache.checked_at, NOW + HOUR));
}
