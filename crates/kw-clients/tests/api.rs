#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

use kw_clients::{ApiClient, HttpError, is_unauthorized};
use kw_types::{event::EventSource, history::HistoryQuery};

/// Serves one canned response; returns the client and a handle yielding the request line.
async fn one_shot(status: &str, body: &str) -> (ApiClient, tokio::task::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let response = format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    let handle = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 8192];
        let n = sock.read(&mut buf).await.unwrap();
        sock.write_all(response.as_bytes()).await.unwrap();
        sock.shutdown().await.unwrap();
        String::from_utf8_lossy(&buf[..n])
            .lines()
            .next()
            .unwrap_or_default()
            .to_string()
    });
    (ApiClient::new(&base, None), handle)
}

#[tokio::test]
async fn get_401_is_unauthorized() {
    let (client, _h) = one_shot("401 Unauthorized", "").await;
    let err = client.info().await.unwrap_err();
    assert!(is_unauthorized(err.as_ref()));
}

#[tokio::test]
async fn get_500_reports_status_and_body() {
    let (client, _h) = one_shot("500 Internal Server Error", "boom").await;
    let err = client.info().await.unwrap_err();
    assert_eq!(err.to_string(), "HTTP 500: boom");
    assert!(!is_unauthorized(err.as_ref()));
}

#[tokio::test]
async fn post_typed_403_is_http_error_not_unauthorized() {
    let (client, _h) = one_shot("403 Forbidden", "nope").await;
    let err = client.login("u".into(), "p".into()).await.unwrap_err();
    let http = err.downcast_ref::<HttpError>().unwrap();
    assert_eq!(http.status, 403);
    assert!(!is_unauthorized(err.as_ref()));
}

#[tokio::test]
async fn history_parses_events_and_sends_query() {
    let body = r#"[{"event":"systemd.unit_failed","timestamp":"2026-01-01T00:00:00Z","source":"Systemd","data":null}]"#;
    let (client, h) = one_shot("200 OK", body).await;
    let query = HistoryQuery {
        source: Some(EventSource::Systemd),
        limit: Some(5),
        ..Default::default()
    };
    let events = client.history(&query).await.unwrap();
    let request_line = h.await.unwrap();
    assert!(request_line.contains("limit=5") && request_line.contains("source=Systemd"));
    assert_eq!(events[0].event, "systemd.unit_failed");
}

#[tokio::test]
async fn top_processes_sends_sort_and_optional_limit() {
    use kw_types::process::ProcessesSortKey;

    let (client, request) = one_shot("200 OK", "[]").await;
    client
        .top_processes(ProcessesSortKey::Cpu, Some(5))
        .await
        .unwrap();
    let line = request.await.unwrap();
    assert!(
        line.contains("/top-processes?") && line.contains("sort=cpu") && line.contains("limit=5"),
        "{line}"
    );

    let (client, request) = one_shot("200 OK", "[]").await;
    client
        .top_processes(ProcessesSortKey::Memory, None)
        .await
        .unwrap();
    let line = request.await.unwrap();
    assert!(
        line.contains("sort=memory") && !line.contains("limit"),
        "{line}"
    );
}
