#![allow(clippy::unwrap_used, clippy::arithmetic_side_effects)]

use std::time::{Duration, Instant};

use super::*;

const MINUTE: Duration = Duration::from_secs(60);

fn user() -> DisplayUser {
    DisplayUser {
        username: "yousef".into(),
        telegram_chat_id: None,
        slack_user_id: None,
    }
}

#[test]
fn muting_one_target_leaves_others() {
    let now = Instant::now();
    let mut mutes = Mutes::default();

    mutes.mute(MuteTarget::Disk("/data".into()), now);

    assert!(mutes.is_muted(&MuteTarget::Disk("/data".into()), now));
    assert!(!mutes.is_muted(&MuteTarget::Disk("/".into()), now));
    assert!(!mutes.is_muted(&MuteTarget::Cpu, now));
}

#[test]
fn a_mute_ends_after_an_hour() {
    let now = Instant::now();
    let mut mutes = Mutes::default();
    mutes.mute(MuteTarget::Cpu, now);

    assert!(mutes.is_muted(&MuteTarget::Cpu, now + Duration::from_secs(3599)));
    assert!(!mutes.is_muted(&MuteTarget::Cpu, now + MINUTE * 60));
}

#[test]
fn muting_again_restarts_the_hour() {
    let now = Instant::now();
    let mut mutes = Mutes::default();
    mutes.mute(MuteTarget::Cpu, now);
    mutes.mute(MuteTarget::Cpu, now + MINUTE * 30);

    assert!(mutes.is_muted(&MuteTarget::Cpu, now + MINUTE * 80));
    assert!(!mutes.is_muted(&MuteTarget::Cpu, now + MINUTE * 90));
}

#[test]
fn an_ended_mute_counts_as_not_muted_and_is_dropped_by_the_next_mute() {
    let now = Instant::now();
    let mut mutes = Mutes::default();
    mutes.mute(MuteTarget::Cpu, now);
    assert!(!mutes.unmute(&MuteTarget::Cpu, now + MINUTE * 60));

    mutes.mute(MuteTarget::Cpu, now);
    mutes.mute(MuteTarget::Memory, now + MINUTE * 60);
    assert_eq!(mutes.0.len(), 1);
}

#[test]
fn unmuting_twice_announces_once() {
    // Other tests share the instance, so this one looks only at its own unit.
    let target = MuteTarget::Unit("unmuting-twice.service".into());
    let mut notes = subscribe_notes();

    mute(&user(), target.clone());
    assert!(is_muted(&target));
    assert!(unmute(&user(), &target));
    assert!(!is_muted(&target));
    assert!(!unmute(&user(), &target));

    let mut seen = Vec::new();
    while let Ok(note) = notes.try_recv() {
        if note.target == target {
            assert_eq!(note.user, "yousef");
            seen.push(note.muted);
        }
    }
    assert_eq!(seen, [true, false]);
}

#[test]
fn targets_read_as_text() {
    let cases = [
        (MuteTarget::Cpu, "CPU"),
        (MuteTarget::Memory, "memory"),
        (MuteTarget::Battery, "battery"),
        (MuteTarget::Disk("/data".into()), "disk /data"),
        (MuteTarget::Unit("nginx.service".into()), "nginx.service"),
        (MuteTarget::Container("web".into()), "container web"),
    ];
    for (target, text) in cases {
        assert_eq!(target.to_string(), text);
    }
}
