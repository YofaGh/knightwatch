#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use axum::{Extension, http::StatusCode, response::Json};
use kw_types::api::SetPollIntervalRequest;

use crate::config::DisplayUser;

fn user() -> Extension<DisplayUser> {
    Extension(DisplayUser {
        username: "alice".into(),
        telegram_chat_id: None,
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
