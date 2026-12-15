#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::float_cmp,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    clippy::as_conversions,
    clippy::missing_const_for_fn
)]

use std::{future::Future, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc,
    task::JoinHandle,
};

use kw_clients::{SocketClient, SocketClientError, SocketEvent};
use kw_types::socket::{
    Frame, SocketAction, SocketCommand, SocketCommandResponse, SocketMessage, SocketQuery,
    SocketQueryResponse,
};

async fn within<F: Future>(fut: F) -> F::Output {
    tokio::time::timeout(Duration::from_secs(5), fut)
        .await
        .expect("timed out")
}

async fn write_frame<W: AsyncWriteExt + Unpin>(w: &mut W, frame: &Frame) -> std::io::Result<()> {
    let data = serde_json::to_vec(frame).unwrap();
    w.write_all(&u32::try_from(data.len()).unwrap().to_be_bytes())
        .await?;
    w.write_all(&data).await?;
    w.flush().await
}

async fn read_frame<R: AsyncReadExt + Unpin>(r: &mut R) -> std::io::Result<Frame> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len).await?;
    let mut buf = vec![0u8; u32::from_be_bytes(len) as usize];
    r.read_exact(&mut buf).await?;
    Ok(serde_json::from_slice(&buf).unwrap())
}

/// Scripted server side of one connection: `rx` gets client frames, `tx` sends
/// frames to the client. Dropping `tx` closes the connection's write side.
struct Conn {
    rx: mpsc::UnboundedReceiver<Frame>,
    tx: mpsc::UnboundedSender<Frame>,
}

async fn fake_server() -> (String, JoinHandle<Conn>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let handle = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (mut reader, mut writer) = stream.into_split();
        write_frame(&mut writer, &Frame::push(SocketMessage::Handshake))
            .await
            .unwrap();
        let reply = read_frame(&mut reader).await.unwrap();
        assert!(reply.id.is_none());
        assert!(matches!(reply.message, SocketMessage::HandshakeResponse));

        let (in_tx, in_rx) = mpsc::unbounded_channel();
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Frame>();
        tokio::spawn(async move {
            while let Ok(frame) = read_frame(&mut reader).await {
                if in_tx.send(frame).is_err() {
                    break;
                }
            }
        });
        tokio::spawn(async move {
            while let Some(frame) = out_rx.recv().await {
                if write_frame(&mut writer, &frame).await.is_err() {
                    break;
                }
            }
            // writer drops here, which shuts down the write side
        });
        Conn {
            rx: in_rx,
            tx: out_tx,
        }
    });
    (addr, handle)
}

async fn setup() -> (SocketClient, Conn) {
    let (addr, server) = fake_server().await;
    let client = within(SocketClient::connect(&addr)).await.unwrap();
    let conn = within(server).await.unwrap();
    (client, conn)
}

fn client_err<'a>(
    err: &'a (dyn std::error::Error + Send + Sync + 'static),
) -> &'a SocketClientError {
    err.downcast_ref::<SocketClientError>()
        .unwrap_or_else(|| panic!("not a SocketClientError: {err}"))
}

fn event(name: &str) -> SocketEvent {
    serde_json::from_value(serde_json::json!({
        "version": "1",
        "event": name,
        "timestamp": "t",
        "data": null,
    }))
    .unwrap()
}

#[tokio::test]
async fn login_succeeds() {
    let (client, mut conn) = setup().await;
    let req = tokio::spawn(async move { client.login("u".into(), "p".into()).await });
    let frame = within(conn.rx.recv()).await.unwrap();
    assert!(matches!(
        frame.message,
        SocketMessage::Action {
            action: SocketAction::Login { .. }
        }
    ));
    assert_eq!(frame.id, Some(1));
    conn.tx
        .send(Frame::reply(frame.id, SocketMessage::AuthenticationSucceed))
        .unwrap();
    within(req).await.unwrap().unwrap();
}

#[tokio::test]
async fn login_already_authenticated_is_ok() {
    let (client, mut conn) = setup().await;
    let req = tokio::spawn(async move { client.login("u".into(), "p".into()).await });
    let frame = within(conn.rx.recv()).await.unwrap();
    conn.tx
        .send(Frame::reply(frame.id, SocketMessage::AlreadyAuthenticated))
        .unwrap();
    within(req).await.unwrap().unwrap();
}

#[tokio::test]
async fn concurrent_requests_get_their_own_replies() {
    let (client, mut conn) = setup().await;
    let client = std::sync::Arc::new(client);
    let c1 = client.clone();
    let q1 = tokio::spawn(async move { c1.query(SocketQuery::RootPids).await });
    let first = within(conn.rx.recv()).await.unwrap();
    let c2 = client.clone();
    let q2 = tokio::spawn(async move { c2.query(SocketQuery::FailedUnits).await });
    let second = within(conn.rx.recv()).await.unwrap();
    assert_ne!(first.id, second.id);

    conn.tx
        .send(Frame::reply(
            second.id,
            SocketMessage::QueryResponse {
                response: SocketQueryResponse::FailedUnits { snapshots: vec![] },
            },
        ))
        .unwrap();
    conn.tx
        .send(Frame::reply(
            first.id,
            SocketMessage::QueryResponse {
                response: SocketQueryResponse::RootPids { pids: vec![7] },
            },
        ))
        .unwrap();

    let r2 = within(q2).await.unwrap().unwrap();
    assert!(matches!(r2, SocketQueryResponse::FailedUnits { .. }));
    let r1 = within(q1).await.unwrap().unwrap();
    assert!(matches!(r1, SocketQueryResponse::RootPids { pids } if pids == vec![7]));
}

#[tokio::test]
async fn late_reply_after_timeout_is_dropped() {
    let (client, mut conn) = setup().await;
    let client = client.with_timeout(Duration::from_millis(100));

    let err = within(client.query(SocketQuery::RootPids))
        .await
        .unwrap_err();
    assert!(matches!(
        client_err(err.as_ref()),
        SocketClientError::Timeout
    ));
    let first = within(conn.rx.recv()).await.unwrap();

    let client = std::sync::Arc::new(client);
    let c = client.clone();
    let q2 = tokio::spawn(async move { c.query(SocketQuery::FailedUnits).await });
    let second = within(conn.rx.recv()).await.unwrap();

    conn.tx
        .send(Frame::reply(
            first.id,
            SocketMessage::QueryResponse {
                response: SocketQueryResponse::RootPids { pids: vec![] },
            },
        ))
        .unwrap();
    conn.tx
        .send(Frame::reply(
            second.id,
            SocketMessage::QueryResponse {
                response: SocketQueryResponse::FailedUnits { snapshots: vec![] },
            },
        ))
        .unwrap();
    let r2 = within(q2).await.unwrap().unwrap();
    assert!(matches!(r2, SocketQueryResponse::FailedUnits { .. }));
}

#[tokio::test]
async fn unknown_id_is_ignored() {
    let (client, mut conn) = setup().await;
    let req = tokio::spawn(async move { client.query(SocketQuery::RootPids).await });
    let frame = within(conn.rx.recv()).await.unwrap();
    conn.tx
        .send(Frame::reply(
            Some(999),
            SocketMessage::QueryResponse {
                response: SocketQueryResponse::FailedUnits { snapshots: vec![] },
            },
        ))
        .unwrap();
    conn.tx
        .send(Frame::reply(
            frame.id,
            SocketMessage::QueryResponse {
                response: SocketQueryResponse::RootPids { pids: vec![1] },
            },
        ))
        .unwrap();
    let r = within(req).await.unwrap().unwrap();
    assert!(matches!(r, SocketQueryResponse::RootPids { .. }));
}

#[tokio::test]
async fn unread_events_do_not_block_replies() {
    let (client, mut conn) = setup().await;
    let req = tokio::spawn(async move { client.query(SocketQuery::RootPids).await });
    let frame = within(conn.rx.recv()).await.unwrap();
    for _ in 0..1000 {
        conn.tx
            .send(Frame::push(SocketMessage::Event {
                event: event("tick"),
            }))
            .unwrap();
    }
    conn.tx
        .send(Frame::reply(
            frame.id,
            SocketMessage::QueryResponse {
                response: SocketQueryResponse::RootPids { pids: vec![] },
            },
        ))
        .unwrap();
    within(req).await.unwrap().unwrap();
}

#[tokio::test]
async fn events_reach_every_subscriber() {
    let (client, conn) = setup().await;
    let mut a = client.subscribe();
    let mut b = client.subscribe();
    conn.tx
        .send(Frame::push(SocketMessage::Event {
            event: event("hello"),
        }))
        .unwrap();
    assert_eq!(within(a.recv()).await.unwrap().event, "hello");
    assert_eq!(within(b.recv()).await.unwrap().event, "hello");
}

#[tokio::test]
async fn disconnect_fails_pending_requests() {
    let (client, mut conn) = setup().await;
    let req = tokio::spawn(async move { client.query(SocketQuery::RootPids).await });
    within(conn.rx.recv()).await.unwrap();
    drop(conn);
    let err = within(req).await.unwrap().unwrap_err();
    assert!(matches!(
        client_err(err.as_ref()),
        SocketClientError::ConnectionClosed
    ));
}

#[tokio::test]
async fn failed_command_is_command_failed() {
    let (client, mut conn) = setup().await;
    let req = tokio::spawn(async move { client.command(SocketCommand::TrackPid { pid: 1 }).await });
    let frame = within(conn.rx.recv()).await.unwrap();
    conn.tx
        .send(Frame::reply(
            frame.id,
            SocketMessage::CommandResponse {
                success: false,
                err: Some("boom".into()),
                response: SocketCommandResponse::TrackPid,
            },
        ))
        .unwrap();
    let err = within(req).await.unwrap().unwrap_err();
    assert!(matches!(
        client_err(err.as_ref()),
        SocketClientError::CommandFailed(msg) if msg == "boom"
    ));
}

#[tokio::test]
async fn invalid_message_reply_is_an_error() {
    let (client, mut conn) = setup().await;
    let req = tokio::spawn(async move { client.query(SocketQuery::RootPids).await });
    let frame = within(conn.rx.recv()).await.unwrap();
    conn.tx
        .send(Frame::reply(frame.id, SocketMessage::InvalidMessage))
        .unwrap();
    let err = within(req).await.unwrap().unwrap_err();
    assert!(matches!(
        client_err(err.as_ref()),
        SocketClientError::InvalidMessage
    ));
}

fn query_reply(id: Option<u64>, response: SocketQueryResponse) -> Frame {
    Frame::reply(id, SocketMessage::QueryResponse { response })
}

#[tokio::test]
async fn info_returns_the_info_payload() {
    let (client, mut conn) = setup().await;
    let req = tokio::spawn(async move { client.info().await });
    let frame = within(conn.rx.recv()).await.unwrap();
    assert!(matches!(
        frame.message,
        SocketMessage::Query {
            query: SocketQuery::Info
        }
    ));
    let info: kw_types::Info = serde_json::from_value(serde_json::json!({
        "auth_enabled": true, "shutdown_enabled": false, "blind": false, "pid": [1],
        "top_processes": false, "limit_processes": 5, "telegram_bot": false, "slack_bot": false,
        "system_resources": true, "systemd": false, "docker": false,
        "allow_process_commands": false, "allow_screen_commands": false,
        "allow_system_resources_commands": false, "allow_systemd_commands": false,
        "allow_docker_commands": false,
    }))
    .unwrap();
    conn.tx
        .send(query_reply(frame.id, SocketQueryResponse::Info { info }))
        .unwrap();
    let got = within(req).await.unwrap().unwrap();
    assert!(got.auth_enabled);
    assert_eq!(got.pid, vec![1]);
    assert_eq!(got.limit_processes, 5);
}

#[tokio::test]
async fn kill_tree_returns_killed_pids() {
    let (client, mut conn) = setup().await;
    let req = tokio::spawn(async move { client.kill_tree(3).await });
    let frame = within(conn.rx.recv()).await.unwrap();
    assert!(matches!(
        frame.message,
        SocketMessage::Command {
            command: SocketCommand::KillTree { root_pid: 3 }
        }
    ));
    conn.tx
        .send(Frame::reply(
            frame.id,
            SocketMessage::CommandResponse {
                success: true,
                err: None,
                response: SocketCommandResponse::KillTree {
                    killed_pids: vec![4, 5],
                },
            },
        ))
        .unwrap();
    assert_eq!(within(req).await.unwrap().unwrap(), vec![4, 5]);
}

#[tokio::test]
async fn unit_sends_its_argument() {
    let (client, mut conn) = setup().await;
    let req = tokio::spawn(async move { client.unit("ssh.service".into()).await });
    let frame = within(conn.rx.recv()).await.unwrap();
    match frame.message {
        SocketMessage::Query {
            query: SocketQuery::Unit { unit_name },
        } => assert_eq!(unit_name, "ssh.service"),
        other => panic!("unexpected frame: {other:?}"),
    }
    conn.tx
        .send(query_reply(
            frame.id,
            SocketQueryResponse::Unit { snapshot: None },
        ))
        .unwrap();
    assert!(within(req).await.unwrap().unwrap().is_none());
}

#[tokio::test]
async fn mismatched_response_is_unexpected() {
    let (client, mut conn) = setup().await;
    let req = tokio::spawn(async move { client.cpu().await });
    let frame = within(conn.rx.recv()).await.unwrap();
    conn.tx
        .send(query_reply(
            frame.id,
            SocketQueryResponse::Memory { snapshot: None },
        ))
        .unwrap();
    let err = within(req).await.unwrap().unwrap_err();
    assert!(matches!(
        client_err(&*err),
        SocketClientError::UnexpectedResponse(SocketMessage::QueryResponse {
            response: SocketQueryResponse::Memory { .. }
        })
    ));
}

#[tokio::test]
async fn unparsable_frame_is_skipped() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (mut reader, mut writer) = stream.into_split();
        write_frame(&mut writer, &Frame::push(SocketMessage::Handshake))
            .await
            .unwrap();
        read_frame(&mut reader).await.unwrap();
        let req = read_frame(&mut reader).await.unwrap();
        let bad = b"{not json";
        writer
            .write_all(&u32::try_from(bad.len()).unwrap().to_be_bytes())
            .await
            .unwrap();
        writer.write_all(bad).await.unwrap();
        let reply = Frame::reply(
            req.id,
            SocketMessage::QueryResponse {
                response: SocketQueryResponse::RootPids { pids: vec![3] },
            },
        );
        write_frame(&mut writer, &reply).await.unwrap();
        writer
    });
    let client = within(SocketClient::connect(&addr)).await.unwrap();
    let r = within(client.query(SocketQuery::RootPids)).await.unwrap();
    assert!(matches!(r, SocketQueryResponse::RootPids { pids } if pids == vec![3]));
    let _writer = within(server).await.unwrap();
}

#[tokio::test]
async fn cancelled_request_does_not_corrupt_the_stream() {
    let (client, mut conn) = setup().await;
    // a 1 ms deadline may drop the call before, during, or after its write
    let _ = tokio::time::timeout(
        Duration::from_millis(1),
        client.query(SocketQuery::RootPids),
    )
    .await;
    let first = within(conn.rx.recv()).await.unwrap();

    let client = std::sync::Arc::new(client);
    let c = client.clone();
    let q2 = tokio::spawn(async move { c.query(SocketQuery::FailedUnits).await });
    let second = within(conn.rx.recv()).await.unwrap();
    assert_ne!(first.id, second.id);

    conn.tx
        .send(Frame::reply(
            second.id,
            SocketMessage::QueryResponse {
                response: SocketQueryResponse::FailedUnits { snapshots: vec![] },
            },
        ))
        .unwrap();
    let r = within(q2).await.unwrap().unwrap();
    assert!(matches!(r, SocketQueryResponse::FailedUnits { .. }));
}

// drift D8: the server drops frames over 16 MiB, so the client refuses to send them
#[tokio::test]
async fn a_request_over_the_server_limit_is_not_sent() {
    let (client, mut conn) = setup().await;
    let huge = "a".repeat(16 * 1024 * 1024 + 1);
    let err = within(client.unit(huge)).await.unwrap_err();
    assert!(err.to_string().contains("too large"), "{err}");
    let nothing = tokio::time::timeout(Duration::from_millis(200), conn.rx.recv()).await;
    assert!(nothing.is_err(), "nothing should reach the server");
}
