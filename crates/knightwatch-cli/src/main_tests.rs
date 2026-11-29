#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use super::*;

fn http(status: u16) -> Box<dyn Error> {
    kw_clients::HttpError {
        status,
        body: String::new(),
    }
    .into()
}

// drift D1: a locked-out login says to wait instead of a bare "HTTP 429: "
#[test]
fn a_locked_out_login_says_to_wait() {
    assert_eq!(
        login_error(http(429)).to_string(),
        "Too many failed sign-ins, try again in 15 minutes"
    );
}

#[test]
fn other_login_errors_are_unchanged() {
    assert_eq!(login_error(http(401)).to_string(), "HTTP 401: ");
    assert_eq!(login_error("refused".into()).to_string(), "refused");
}
