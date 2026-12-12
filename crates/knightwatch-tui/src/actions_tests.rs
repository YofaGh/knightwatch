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
    HttpError {
        status,
        body: String::new(),
    }
    .into()
}

#[test]
fn a_refused_request_says_sign_in_is_needed() {
    let refused = crate::events::RequestError::from(http(401));
    assert!(refused.unauthorized);
    assert_eq!(refused.message, "sign-in needed");
    let other = crate::events::RequestError::from(http(500));
    assert!(!other.unauthorized);
    assert_eq!(other.message, "HTTP 500: ");
}

#[test]
fn sign_in_failures_say_what_happened() {
    assert_eq!(
        login_error(http(401).as_ref()),
        "Wrong username or password"
    );
    assert_eq!(
        login_error(http(404).as_ref()),
        "No users are set up on this server"
    );
    // drift D1: the server's lockout answers 429 with no body
    assert_eq!(
        login_error(http(429).as_ref()),
        "Too many failed sign-ins, try again in 15 minutes"
    );
    assert_eq!(login_error(http(500).as_ref()), "HTTP 500: ");
    let other: Box<dyn Error> = "connection refused".into();
    assert_eq!(login_error(other.as_ref()), "connection refused");
}
