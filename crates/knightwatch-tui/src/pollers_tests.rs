#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use std::sync::atomic::AtomicUsize;
use tokio::sync::mpsc;

use super::*;

const SETTLE: Duration = Duration::from_millis(450);

fn control(paused: bool) -> Arc<Mutex<PollControl>> {
    let c = PollControl::new_arc(10);
    c.lock().unwrap().paused = paused;
    c
}

/// Runs the loop in the background with a counting fetch. `fail` is `None`
/// for success, or `Some(unauthorized)` for a failing fetch.
fn start(
    control: Arc<Mutex<PollControl>>,
    wanted: Option<Arc<AtomicBool>>,
    fail: Option<bool>,
) -> (Arc<AtomicUsize>, mpsc::Receiver<AppEvent>) {
    let (tx, rx) = mpsc::channel(1024);
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    tokio::spawn(run_poller_loop(
        tx,
        FeedId::Systemd,
        control,
        wanted,
        move || {
            c.fetch_add(1, Ordering::SeqCst);
            async move {
                fail.map_or(Ok(AppEvent::LogoutResult), |unauthorized| {
                    Err(RequestError {
                        message: "boom".into(),
                        unauthorized,
                    })
                })
            }
        },
    ));
    (calls, rx)
}

#[tokio::test]
async fn not_wanted_never_fetches() {
    let (calls, _rx) = start(control(false), Some(Arc::new(AtomicBool::new(false))), None);
    tokio::time::sleep(SETTLE).await;
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn fetches_immediately_when_wanted_becomes_true() {
    let wanted = Arc::new(AtomicBool::new(false));
    let (calls, _rx) = start(control(false), Some(wanted.clone()), None);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    wanted.store(true, Ordering::SeqCst);
    tokio::time::sleep(SETTLE).await;
    assert!(
        calls.load(Ordering::SeqCst) >= 2,
        "keeps polling at the interval"
    );
}

#[tokio::test]
async fn paused_still_fetches_once_on_opening() {
    let ctl = control(true);
    let wanted = Arc::new(AtomicBool::new(true));
    let (calls, _rx) = start(ctl.clone(), Some(wanted), None);
    tokio::time::sleep(SETTLE).await;
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    ctl.lock().unwrap().paused = false;
    tokio::time::sleep(SETTLE).await;
    assert!(calls.load(Ordering::SeqCst) > 1, "resuming fetches again");
}

#[tokio::test]
async fn paused_without_wanted_gate_fetches_once_at_start() {
    let (calls, _rx) = start(control(true), None, None);
    tokio::time::sleep(SETTLE).await;
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn failure_sends_fetch_failed_with_unauthorized_flag() {
    let (_calls, mut rx) = start(control(true), None, Some(true));
    match rx.recv().await {
        Some(AppEvent::FetchFailed { feed, error }) => {
            assert_eq!(feed, FeedId::Systemd);
            assert!(error.unauthorized);
            assert_eq!(error.message, "boom");
        }
        _ => panic!("expected FetchFailed"),
    }
}

#[test]
fn events_range_cycles_with_labels() {
    let mut r = EventsRange::Hour;
    let mut seen = vec![];
    for _ in 0..4 {
        seen.push((r.label(), r.seconds()));
        r = r.next();
    }
    assert_eq!(
        seen,
        [
            ("1h", 3600),
            ("24h", 86_400),
            ("7d", 604_800),
            ("30d", 2_592_000)
        ]
    );
    assert_eq!(r, EventsRange::Hour);
}

#[tokio::test]
async fn paused_poller_tries_again_after_a_failed_fetch() {
    let (calls, _rx) = start(control(true), None, Some(true));
    tokio::time::sleep(SETTLE).await;
    assert!(calls.load(Ordering::SeqCst) > 1, "a failure is not a fetch");
}

#[tokio::test]
async fn history_comes_back_newest_first() {
    use std::io::{Read, Write};
    let event = |n: u32| {
        serde_json::json!({
            "event": format!("e{n}"),
            "timestamp": format!("2026-11-04T12:00:0{n}+00:00"),
            "source": "Systemd",
            "data": {},
        })
    };
    // The server's order: oldest first.
    let body = serde_json::to_string(&[event(1), event(2), event(3)]).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut conn, _) = listener.accept().unwrap();
        let mut buf = [0u8; 2048];
        let _ = conn.read(&mut buf);
        let reply = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        conn.write_all(reply.as_bytes()).unwrap();
    });
    let api = ApiClient::new(&url, None);
    let events = history_newest_first(&api, &HistoryQuery::default())
        .await
        .unwrap();
    let names: Vec<_> = events.iter().map(|e| e.event.as_str()).collect();
    assert_eq!(names, ["e3", "e2", "e1"]);
}
