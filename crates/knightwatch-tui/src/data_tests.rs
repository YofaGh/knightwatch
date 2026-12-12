#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use super::*;
use crate::{
    events::{AppEvent, RequestError},
    test_fixtures::*,
};

fn err() -> RequestError {
    RequestError {
        message: "x".into(),
        unauthorized: false,
    }
}

fn fail(store: &mut Store, feed: FeedId) {
    store.apply(&AppEvent::FetchFailed { feed, error: err() });
}

#[test]
fn feed_fail_keeps_last_value() {
    let mut f = Feed::default();
    f.set(1);
    f.fail("x".into());
    assert_eq!(f.value, Some(1));
    assert_eq!(f.error.as_deref(), Some("x"));
}

#[test]
fn feed_set_clears_error() {
    let mut f = Feed::default();
    f.fail("x".into());
    f.set(2);
    assert_eq!(f.value, Some(2));
    assert!(f.error.is_none());
    assert!(f.last_ok.is_some());
}

#[test]
fn store_apply_records_failure_on_the_right_feed() {
    let mut s = store_with(info_all_on());
    s.apply(&AppEvent::FetchFailed {
        feed: FeedId::Systemd,
        error: err(),
    });
    assert!(s.systemd.error.is_some());
    assert!(s.containers.error.is_none());
    fail(&mut s, FeedId::PollStatus(Monitor::Docker));
    assert!(s.poll_status(Monitor::Docker).error.is_some());
    assert!(s.poll_status(Monitor::System).error.is_none());
    s.apply(&AppEvent::AlarmSnapshot(alarms_clear()));
    assert!(s.alarms.value.is_some());
    assert_eq!(s.active_alarm_count(), 0);
    s.apply(&AppEvent::PollStatusSynced {
        monitor: Monitor::Docker,
    });
    assert!(s.poll_status(Monitor::Docker).error.is_none());
}

#[test]
fn cpu_and_memory_history_grow_and_cap_at_history_len() {
    let mut s = store_with(info_all_on());
    for _ in 0..(HISTORY_LEN + 10) {
        s.apply(&AppEvent::SystemSnapshot(Box::new(snapshot())));
    }
    assert_eq!(s.cpu_history.len(), HISTORY_LEN);
    assert_eq!(s.mem_history.len(), HISTORY_LEN);
    assert_eq!(s.cpu_history.back(), Some(&34));
    assert_eq!(s.mem_history.back(), Some(&70));
    assert_eq!(s.hostname(), Some("atlas-01"));
}

#[test]
fn offline_false_before_any_request() {
    assert!(!store_with(info_all_on()).offline());
}

fn fail_everything(s: &mut Store) {
    for m in Monitor::ALL {
        fail(s, FeedId::PollStatus(m));
    }
    for f in [
        FeedId::Screens,
        FeedId::Trees,
        FeedId::System,
        FeedId::Systemd,
        FeedId::Containers,
    ] {
        fail(s, f);
    }
}

#[test]
fn offline_true_when_every_monitor_latest_request_failed() {
    let mut s = store_with(info_all_on());
    fail_everything(&mut s);
    assert!(s.offline());
}

#[test]
fn offline_false_when_one_monitor_still_answers() {
    let mut s = store_with(info_all_on());
    fail_everything(&mut s);
    s.apply(&AppEvent::DockerContainers(vec![]));
    assert!(!s.offline());
}

#[test]
fn offline_ignores_stale_data_error_on_paused_monitor() {
    let mut s = store_with(info_all_on());
    fail_everything(&mut s);
    s.controls.get(Monitor::Docker).lock().unwrap().paused = true;
    // A paused monitor's data feed is not asked again, so it cannot veto "offline".
    s.apply(&AppEvent::DockerContainers(vec![]));
    assert!(s.offline());
    assert_eq!(s.paused_count(), 1);
    assert!(s.paused(Monitor::Docker));
}

#[test]
fn monitor_enabled_follows_info_flags() {
    let on = info_all_on();
    let off = info_all_off();
    for m in Monitor::ALL {
        assert!(m.enabled(&on), "{m:?}");
        assert!(!m.enabled(&off), "{m:?}");
    }
    let mut only_top = info_all_off();
    only_top.top_processes = true;
    assert!(Monitor::Processes.enabled(&only_top));
    let mut blind = info_all_on();
    blind.blind = true;
    assert!(!Monitor::Screen.enabled(&blind));
    assert_eq!(Monitor::Systemd.label(), "Services");
    assert_eq!(Monitor::Docker.label(), "Containers");
    assert!(Monitor::Docker.commands_allowed(&on));
    assert!(!Monitor::Docker.commands_allowed(&off));
}

#[test]
fn offline_not_vetoed_by_stale_success_on_page_gated_feeds() {
    let mut s = store_with(info_all_on());
    s.apply(&AppEvent::ScreenImages(vec![]));
    s.apply(&AppEvent::TopProcesses(vec![]));
    fail_everything(&mut s);
    // fail_everything failed Screens too; restore its old success to mimic a closed page.
    s.apply(&AppEvent::ScreenImages(vec![]));
    s.apply(&AppEvent::TopProcesses(vec![]));
    assert!(s.screens_status.error.is_none() && s.top.error.is_none());
    assert!(s.offline());
}
