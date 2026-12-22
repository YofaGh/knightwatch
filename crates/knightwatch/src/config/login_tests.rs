#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use axum::http::HeaderMap;
use std::net::{IpAddr, Ipv4Addr};

use super::{
    login::{
        FailedLogins, LOCKOUT_WINDOW, LoginOutcome, MAX_FAILED_LOGINS, check_login, client_ip,
    },
    users::{User, Users},
};

// ───────────────────────── Helpers ─────────────────────────

/// One user, "alice" / "right", hashed at the lowest cost so tests stay fast.
fn users() -> Users {
    Users {
        users: vec![User {
            username: "alice".into(),
            password_hash: bcrypt::hash("right", 4).unwrap(),
            telegram_token: "123456".into(),
            telegram_chat_id: None,
            slack_user_id: None,
        }],
    }
}

#[allow(clippy::unnecessary_wraps)] // shaped like the `ip` argument it fills
fn ip(last: u8) -> Option<IpAddr> {
    Some(IpAddr::V4(Ipv4Addr::new(10, 0, 0, last)))
}

async fn attempt(
    users: &Users,
    limits: &FailedLogins,
    username: &str,
    password: &str,
    from: Option<IpAddr>,
) -> LoginOutcome {
    check_login(users, limits, username, password.into(), from).await
}

fn is_success(outcome: &LoginOutcome) -> bool {
    matches!(outcome, LoginOutcome::Success(u) if u.username == "alice")
}

async fn fail_until_locked(users: &Users, limits: &FailedLogins, from: Option<IpAddr>) {
    for _ in 0..MAX_FAILED_LOGINS {
        let outcome = attempt(users, limits, "alice", "wrong", from).await;
        assert!(matches!(outcome, LoginOutcome::WrongCredentials));
    }
}

// ───────────────────────── Credentials ─────────────────────────

#[tokio::test]
async fn the_right_password_logs_in() {
    let outcome = attempt(&users(), &FailedLogins::default(), "alice", "right", ip(1)).await;
    assert!(is_success(&outcome));
}

#[tokio::test]
async fn a_wrong_password_is_rejected() {
    let outcome = attempt(&users(), &FailedLogins::default(), "alice", "wrong", ip(1)).await;
    assert!(matches!(outcome, LoginOutcome::WrongCredentials));
}

#[tokio::test]
async fn an_unknown_user_is_rejected_like_a_wrong_password() {
    let outcome = attempt(
        &users(),
        &FailedLogins::default(),
        "mallory",
        "right",
        ip(1),
    )
    .await;
    assert!(matches!(outcome, LoginOutcome::WrongCredentials));
}

#[tokio::test]
async fn an_unknown_user_still_pays_for_a_bcrypt_check() {
    // The dummy hash is DEFAULT_COST, so even the fastest machine takes well
    // over a millisecond; an early return would take microseconds.
    let started = std::time::Instant::now();
    let _ = attempt(&users(), &FailedLogins::default(), "mallory", "x", ip(1)).await;
    assert!(started.elapsed() >= std::time::Duration::from_millis(5));
}

#[tokio::test]
async fn a_broken_stored_hash_is_a_wrong_password_not_a_crash() {
    let mut list = users();
    list.users[0].password_hash = "not a bcrypt hash".into();
    let outcome = attempt(&list, &FailedLogins::default(), "alice", "right", ip(1)).await;
    assert!(matches!(outcome, LoginOutcome::WrongCredentials));
}

// ───────────────────────── Failed-login limit ─────────────────────────

#[tokio::test]
async fn too_many_failures_lock_out_that_ip_even_with_the_right_password() {
    let (users, limits) = (users(), FailedLogins::default());
    fail_until_locked(&users, &limits, ip(1)).await;

    let outcome = attempt(&users, &limits, "alice", "right", ip(1)).await;
    assert!(matches!(outcome, LoginOutcome::TooManyAttempts));
}

#[tokio::test]
async fn a_locked_ip_does_not_lock_out_another_ip() {
    let (users, limits) = (users(), FailedLogins::default());
    fail_until_locked(&users, &limits, ip(1)).await;

    assert!(is_success(
        &attempt(&users, &limits, "alice", "right", ip(2)).await
    ));
}

#[tokio::test]
async fn failures_for_an_unknown_user_count_too() {
    let (users, limits) = (users(), FailedLogins::default());
    for _ in 0..MAX_FAILED_LOGINS {
        let _ = attempt(&users, &limits, "mallory", "x", ip(1)).await;
    }
    let outcome = attempt(&users, &limits, "alice", "right", ip(1)).await;
    assert!(matches!(outcome, LoginOutcome::TooManyAttempts));
}

#[tokio::test]
async fn a_success_clears_the_count() {
    let (users, limits) = (users(), FailedLogins::default());
    for _ in 0..MAX_FAILED_LOGINS - 1 {
        let _ = attempt(&users, &limits, "alice", "wrong", ip(1)).await;
    }
    assert!(is_success(
        &attempt(&users, &limits, "alice", "right", ip(1)).await
    ));
    // a fresh run of failures is needed again before the lock
    for _ in 0..MAX_FAILED_LOGINS - 1 {
        let _ = attempt(&users, &limits, "alice", "wrong", ip(1)).await;
    }
    assert!(is_success(
        &attempt(&users, &limits, "alice", "right", ip(1)).await
    ));
}

#[tokio::test(start_paused = true)]
async fn the_lock_lifts_after_the_window() {
    let (users, limits) = (users(), FailedLogins::default());
    fail_until_locked(&users, &limits, ip(1)).await;

    tokio::time::advance(LOCKOUT_WINDOW).await;

    assert!(is_success(
        &attempt(&users, &limits, "alice", "right", ip(1)).await
    ));
}

#[tokio::test]
async fn a_login_with_no_known_ip_is_never_locked() {
    let (users, limits) = (users(), FailedLogins::default());
    fail_until_locked(&users, &limits, None).await;

    assert!(is_success(
        &attempt(&users, &limits, "alice", "right", None).await
    ));
}

// ───────────────────────── Telegram link attempts ─────────────────────────

#[tokio::test]
async fn the_limiter_also_locks_a_chat_after_too_many_wrong_tokens() {
    let limits = FailedLogins::<i64>::default();
    for _ in 0..MAX_FAILED_LOGINS {
        assert!(!limits.is_locked(&7));
        limits.record_failure(7);
    }
    assert!(limits.is_locked(&7));
    assert!(!limits.is_locked(&8));
    limits.clear(&7);
    assert!(!limits.is_locked(&7));
}

// ───────────────────────── Client address behind a proxy ─────────────────────────

/// The client address for these `X-Forwarded-For` lines, trusting `127.0.0.1` and `10.0.0.9`.
fn seen_from(peer: &str, forwarded: &[&str]) -> String {
    let mut headers = HeaderMap::new();
    for value in forwarded {
        headers.append("x-forwarded-for", value.parse().unwrap());
    }
    let trusted = ["127.0.0.1", "10.0.0.9"].map(|ip| ip.parse().unwrap());
    client_ip(peer.parse().unwrap(), &headers, &trusted).to_string()
}

#[test]
fn a_trusted_proxy_passes_on_the_client_address() {
    assert_eq!(seen_from("127.0.0.1", &["203.0.113.7"]), "203.0.113.7");
    assert_eq!(seen_from("127.0.0.1", &["2001:db8::7"]), "2001:db8::7");
    // an IPv4 peer as a dual-stack listener reports it
    assert_eq!(
        seen_from("::ffff:127.0.0.1", &["203.0.113.7"]),
        "203.0.113.7"
    );
}

#[test]
fn an_untrusted_peer_cannot_choose_its_address() {
    assert_eq!(seen_from("198.51.100.1", &["203.0.113.7"]), "198.51.100.1");
    let mut headers = HeaderMap::new();
    headers.append("x-forwarded-for", "203.0.113.7".parse().unwrap());
    let peer = "127.0.0.1".parse().unwrap();
    assert_eq!(
        client_ip(peer, &headers, &[]),
        peer,
        "nothing trusted by default"
    );
}

#[test]
fn addresses_the_client_put_in_front_are_ignored() {
    assert_eq!(
        seen_from("127.0.0.1", &["1.1.1.1, 203.0.113.7"]),
        "203.0.113.7"
    );
    assert_eq!(
        seen_from("127.0.0.1", &["1.1.1.1", "203.0.113.7"]),
        "203.0.113.7"
    );
}

#[test]
fn a_chain_of_trusted_proxies_is_followed() {
    assert_eq!(
        seen_from("127.0.0.1", &["1.1.1.1, 203.0.113.7, 10.0.0.9"]),
        "203.0.113.7"
    );
}

#[test]
fn a_missing_or_unreadable_header_falls_back_to_the_proxy() {
    assert_eq!(seen_from("127.0.0.1", &[]), "127.0.0.1");
    assert_eq!(seen_from("127.0.0.1", &["203.0.113.7, junk"]), "127.0.0.1");
}
