#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use axum::{Extension, http::StatusCode, response::Json};

use kw_types::api::{SetPollIntervalRequest, SetThresholdsRequest};

use crate::config::DisplayUser;

fn user() -> Extension<DisplayUser> {
    Extension(DisplayUser {
        username: "alice".into(),
        telegram_chat_id: None,
        slack_user_id: None,
    })
}

const fn zero() -> Json<SetPollIntervalRequest> {
    Json(SetPollIntervalRequest { interval_ms: 0 })
}

fn status(result: Result<StatusCode, (StatusCode, String)>) -> StatusCode {
    result.expect_err("a zero interval should be refused").0
}

// drift D6: a zero interval is the caller's mistake, so 400 rather than 500; the
// check runs before the tracker is asked, so none needs to be running here
#[tokio::test]
async fn a_zero_poll_interval_is_a_bad_request_on_every_monitor() {
    let bad = StatusCode::BAD_REQUEST;
    assert_eq!(
        status(super::docker::docker_set_poll_interval(user(), zero()).await),
        bad
    );
    assert_eq!(
        status(super::process::process_tracker_set_poll_interval(user(), zero()).await),
        bad
    );
    assert_eq!(
        status(super::screen::screen_capture_set_poll_interval(user(), zero()).await),
        bad
    );
    assert_eq!(
        status(super::systemd::systemd_set_poll_interval(user(), zero()).await),
        bad
    );
    assert_eq!(
        status(super::system_resources::resources_set_poll_interval(user(), zero()).await),
        bad
    );
}

// drift D7: out-of-range thresholds are the caller's mistake too
#[tokio::test]
async fn out_of_range_thresholds_are_a_bad_request() {
    let body = Json(SetThresholdsRequest {
        cpu_warn: 90.0,
        memory_warn: -5.0,
        disk_warn: 90.0,
        battery_low: 15.0,
    });
    let result = super::system_resources::resources_set_thresholds(user(), body).await;
    assert_eq!(status(result), StatusCode::BAD_REQUEST);
}

// the dashboard shows the body, so the reason must be in it, not just a 500
#[cfg(feature = "container")]
#[tokio::test]
async fn set_update_check_explains_the_refusal() {
    let request = Json(kw_types::api::UpdateCheckRequest { enabled: true });
    let (code, body) = super::common::set_update_check(request)
        .await
        .expect_err("the container build refuses the toggle");
    assert_eq!(code, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(body.contains(crate::update::IN_CONTAINER), "{body}");
}
