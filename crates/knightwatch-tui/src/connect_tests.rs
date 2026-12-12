#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use std::net::TcpListener;

use super::*;

#[tokio::test]
async fn a_server_that_never_answers_times_out() {
    // Accepts the connection and then says nothing.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let api = ApiClient::new(&url, None);
    let err = fetch_info(&api, Duration::from_millis(200))
        .await
        .unwrap_err();
    assert_eq!(err, "failed to connect: timed out");
}

#[tokio::test]
async fn a_refused_connection_reports_its_error() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let api = ApiClient::new(&url, None);
    let err = fetch_info(&api, Duration::from_secs(5)).await.unwrap_err();
    assert!(err.starts_with("failed to connect: "), "{err}");
    assert!(!err.contains("timed out"), "{err}");
}
