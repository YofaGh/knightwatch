#![allow(
    clippy::assert_is_empty,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use std::{
    collections::HashMap,
    str::FromStr,
    sync::{Arc, Mutex},
};
use teloxide::{types::ChatId, utils::command::BotCommands};

use super::models::{
    AuthState, Chat, ChatState, Command, DockerCallbackAction, ProcessCallbackAction, State,
    Subsystem, SystemResourcesCallbackAction, SystemdCallbackAction,
};

use crate::{
    bots::actions_tests::{docker_actions, thresholds},
    process_tracker::ProcessSignal,
    system_resources::RefreshMask,
    systemd::ServiceAction,
};

// ─────────────────────────────────────────────────────────────────────────────
// helpers
// ─────────────────────────────────────────────────────────────────────────────

/// A `State` that does not touch the global config or users.
fn state(auth_enabled: bool) -> State {
    State {
        chats: Arc::new(Mutex::new(HashMap::new())),
        auth_enabled,
    }
}

fn sorted(ids: Vec<ChatId>) -> Vec<i64> {
    let mut out: Vec<i64> = ids.into_iter().map(|c| c.0).collect();
    out.sort_unstable();
    out
}

fn sig(name: &str) -> ProcessSignal {
    ProcessSignal::from_str(name).expect("known process signal")
}

fn service_actions() -> [ServiceAction; 4] {
    [
        ServiceAction::Start,
        ServiceAction::Stop,
        ServiceAction::Restart,
        ServiceAction::Reload,
    ]
}

fn mask_from_bits(bits: u8) -> RefreshMask {
    RefreshMask {
        cpu: bits & 1 != 0,
        memory: bits & 2 != 0,
        disks: bits & 4 != 0,
        networks: bits & 8 != 0,
        temperatures: bits & 16 != 0,
        gpus: bits & 32 != 0,
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Command (teloxide BotCommands)
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn every_command_parses_from_its_lowercase_name() {
    assert!(matches!(
        Command::parse("/start", "kw_bot"),
        Ok(Command::Start)
    ));
    assert!(matches!(
        Command::parse("/menu", "kw_bot"),
        Ok(Command::Menu)
    ));
    assert!(matches!(
        Command::parse("/help", "kw_bot"),
        Ok(Command::Help)
    ));
    assert!(matches!(
        Command::parse("/auth", "kw_bot"),
        Ok(Command::Auth)
    ));
    assert!(matches!(
        Command::parse("/screenshot", "kw_bot"),
        Ok(Command::Screenshot)
    ));
    assert!(matches!(
        Command::parse("/process", "kw_bot"),
        Ok(Command::Process)
    ));
    assert!(matches!(
        Command::parse("/topprocesses", "kw_bot"),
        Ok(Command::TopProcesses)
    ));
    assert!(matches!(
        Command::parse("/systemsnapshot", "kw_bot"),
        Ok(Command::SystemSnapshot)
    ));
    assert!(matches!(
        Command::parse("/systemalarms", "kw_bot"),
        Ok(Command::SystemAlarms)
    ));
    assert!(matches!(
        Command::parse("/stopknightwatch", "kw_bot"),
        Ok(Command::StopKnightWatch)
    ));
}

#[test]
fn command_with_own_bot_suffix_parses() {
    assert!(matches!(
        Command::parse("/start@kw_bot", "kw_bot"),
        Ok(Command::Start)
    ));
}

#[test]
fn command_addressed_to_another_bot_is_rejected() {
    assert!(Command::parse("/start@other_bot", "kw_bot").is_err());
}

#[test]
fn unknown_commands_and_plain_text_are_rejected() {
    assert!(Command::parse("/unknown", "kw_bot").is_err());
    assert!(Command::parse("start", "kw_bot").is_err());
    assert!(Command::parse("", "kw_bot").is_err());
}

#[test]
fn command_descriptions_list_the_commands() {
    let text = Command::descriptions().to_string();
    assert!(text.contains("Available commands:"));
    assert!(text.contains("/start"));
    assert!(text.contains("/stopknightwatch"));
}

// ─────────────────────────────────────────────────────────────────────────────
// Chat, ChatState, Subsystem
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn new_chat_is_idle_and_unauthenticated() {
    let c = Chat::new();
    assert_eq!(c.chat_state, ChatState::Idle);
    assert_eq!(c.auth_state, AuthState::Unauthenticated);
}

#[test]
fn new_authed_chat_is_idle_and_authenticated() {
    let c = Chat::new_authed();
    assert_eq!(c.chat_state, ChatState::Idle);
    assert_eq!(c.auth_state, AuthState::Authenticated);
}

#[test]
fn subsystem_labels_are_exact() {
    assert_eq!(Subsystem::ProcessTracker.label(), "Process Tracker");
    assert_eq!(Subsystem::ScreenCapture.label(), "Screen Capture");
    assert_eq!(Subsystem::SystemResources.label(), "System Resources");
    assert_eq!(Subsystem::Systemd.label(), "Systemd");
    assert_eq!(Subsystem::DockerTracker.label(), "Docker Tracker");
}

#[test]
fn awaiting_poll_interval_compares_by_subsystem() {
    assert_eq!(
        ChatState::AwaitingPollInterval {
            subsystem: Subsystem::Systemd
        },
        ChatState::AwaitingPollInterval {
            subsystem: Subsystem::Systemd
        }
    );
    assert_ne!(
        ChatState::AwaitingPollInterval {
            subsystem: Subsystem::Systemd
        },
        ChatState::AwaitingPollInterval {
            subsystem: Subsystem::DockerTracker
        }
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// State: defaults
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn empty_state_knows_no_chats() {
    let s = state(true);
    assert!(s.get_chat_ids().is_empty());
    assert!(s.get_authed_chat_ids().is_empty());
    assert!(s.get_relevant_chat_ids().is_empty());
}

#[test]
fn unknown_chat_is_idle_and_unauthenticated() {
    let s = state(true);
    assert_eq!(s.get_chat_state(ChatId(1)), ChatState::Idle);
    assert_eq!(s.get_chat_auth(ChatId(1)), AuthState::Unauthenticated);
}

#[test]
fn reading_an_unknown_chat_does_not_register_it() {
    let s = state(true);
    let _ = s.get_chat_state(ChatId(1));
    let _ = s.get_chat_auth(ChatId(1));
    let _ = s.is_authorized(ChatId(1));
    assert!(s.get_chat_ids().is_empty());
}

// ─────────────────────────────────────────────────────────────────────────────
// State: setters
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn set_chat_state_registers_an_unauthenticated_chat() {
    let s = state(true);
    s.set_chat_state(ChatId(7), ChatState::AwaitingUnitName);
    assert_eq!(s.get_chat_state(ChatId(7)), ChatState::AwaitingUnitName);
    assert_eq!(s.get_chat_auth(ChatId(7)), AuthState::Unauthenticated);
    assert_eq!(sorted(s.get_chat_ids()), vec![7]);
}

#[test]
fn set_chat_auth_registers_an_idle_chat() {
    let s = state(true);
    s.set_chat_auth(ChatId(7), AuthState::Authenticated);
    assert_eq!(s.get_chat_auth(ChatId(7)), AuthState::Authenticated);
    assert_eq!(s.get_chat_state(ChatId(7)), ChatState::Idle);
}

#[test]
fn state_and_auth_are_independent() {
    let s = state(true);
    s.set_chat_auth(ChatId(7), AuthState::Authenticated);
    s.set_chat_state(
        ChatId(7),
        ChatState::AwaitingPollInterval {
            subsystem: Subsystem::Systemd,
        },
    );
    assert_eq!(s.get_chat_auth(ChatId(7)), AuthState::Authenticated);
    s.set_chat_state_idle(ChatId(7));
    assert_eq!(s.get_chat_state(ChatId(7)), ChatState::Idle);
    assert_eq!(s.get_chat_auth(ChatId(7)), AuthState::Authenticated);
}

#[test]
fn set_chat_state_idle_resets_a_waiting_state() {
    let s = state(true);
    s.set_chat_state(ChatId(1), ChatState::AwaitingAuthToken);
    s.set_chat_state_idle(ChatId(1));
    assert_eq!(s.get_chat_state(ChatId(1)), ChatState::Idle);
}

#[test]
fn deauthenticating_works() {
    let s = state(true);
    s.set_chat_auth(ChatId(1), AuthState::Authenticated);
    s.set_chat_auth(ChatId(1), AuthState::Unauthenticated);
    assert_eq!(s.get_chat_auth(ChatId(1)), AuthState::Unauthenticated);
}

#[test]
fn chats_do_not_affect_each_other() {
    let s = state(true);
    s.set_chat_auth(ChatId(1), AuthState::Authenticated);
    s.set_chat_state(ChatId(2), ChatState::AwaitingAuthToken);
    assert_eq!(s.get_chat_auth(ChatId(2)), AuthState::Unauthenticated);
    assert_eq!(s.get_chat_state(ChatId(1)), ChatState::Idle);
    assert_eq!(sorted(s.get_chat_ids()), vec![1, 2]);
}

#[test]
fn negative_chat_ids_work() {
    // Group chats have negative ids.
    let s = state(true);
    s.set_chat_auth(ChatId(-100_123), AuthState::Authenticated);
    assert_eq!(sorted(s.get_authed_chat_ids()), vec![-100_123]);
}

#[test]
fn remove_chat_forgets_everything_about_it() {
    let s = state(true);
    s.set_chat_auth(ChatId(1), AuthState::Authenticated);
    s.set_chat_state(ChatId(1), ChatState::AwaitingUnitName);
    s.remove_chat(ChatId(1));
    assert!(s.get_chat_ids().is_empty());
    assert_eq!(s.get_chat_auth(ChatId(1)), AuthState::Unauthenticated);
    assert_eq!(s.get_chat_state(ChatId(1)), ChatState::Idle);
}

#[test]
fn removing_an_unknown_chat_is_a_no_op() {
    let s = state(true);
    s.set_chat_auth(ChatId(1), AuthState::Authenticated);
    s.remove_chat(ChatId(99));
    assert_eq!(sorted(s.get_chat_ids()), vec![1]);
}

#[test]
fn clones_share_the_same_chats() {
    let a = state(true);
    let b = a.clone();
    a.set_chat_auth(ChatId(1), AuthState::Authenticated);
    assert_eq!(b.get_chat_auth(ChatId(1)), AuthState::Authenticated);
    b.remove_chat(ChatId(1));
    assert!(a.get_chat_ids().is_empty());
}

// ─────────────────────────────────────────────────────────────────────────────
// State: who gets events, who is authorised
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn authed_chat_ids_only_lists_authenticated_chats() {
    let s = state(true);
    s.set_chat_auth(ChatId(1), AuthState::Authenticated);
    s.set_chat_auth(ChatId(2), AuthState::Unauthenticated);
    s.set_chat_state(ChatId(3), ChatState::Idle);
    assert_eq!(sorted(s.get_authed_chat_ids()), vec![1]);
}

#[test]
fn relevant_chats_with_auth_on_are_only_the_authenticated_ones() {
    let s = state(true);
    s.set_chat_auth(ChatId(1), AuthState::Authenticated);
    s.set_chat_auth(ChatId(2), AuthState::Unauthenticated);
    assert_eq!(sorted(s.get_relevant_chat_ids()), vec![1]);
}

#[test]
fn relevant_chats_with_auth_off_are_every_known_chat() {
    // Kept on purpose (the bot warns at startup): with auth off, any chat
    // that registered (for example by sending /start) receives every event.
    let s = state(false);
    s.set_chat_auth(ChatId(1), AuthState::Authenticated);
    s.set_chat_auth(ChatId(2), AuthState::Unauthenticated);
    assert_eq!(sorted(s.get_relevant_chat_ids()), vec![1, 2]);
}

#[test]
fn is_authorized_with_auth_on_needs_authentication() {
    let s = state(true);
    assert!(!s.is_authorized(ChatId(1)));
    s.set_chat_auth(ChatId(1), AuthState::Authenticated);
    assert!(s.is_authorized(ChatId(1)));
    assert!(!s.is_authorized(ChatId(2)));
}

#[test]
fn is_authorized_with_auth_off_is_true_for_everyone() {
    // Kept on purpose (the bot warns at startup): the bot is public
    // on Telegram, so with `--enable-auth` off any user who finds it can use the
    // read-only menus.
    let s = state(false);
    assert!(s.is_authorized(ChatId(1)));
    assert!(s.is_authorized(ChatId(-5)));
}

#[test]
fn is_authorized_to_command_ignores_the_auth_flag() {
    // Commands (inline buttons, pause/resume, intervals) always need a login,
    // even when `--enable-auth` is off.
    let off = state(false);
    assert!(!off.is_authorized_to_commmand(ChatId(1)));
    off.set_chat_auth(ChatId(1), AuthState::Authenticated);
    assert!(off.is_authorized_to_commmand(ChatId(1)));

    let on = state(true);
    assert!(!on.is_authorized_to_commmand(ChatId(1)));
    on.set_chat_auth(ChatId(1), AuthState::Authenticated);
    assert!(on.is_authorized_to_commmand(ChatId(1)));
}

#[test]
fn get_user_is_none_when_no_users_are_loaded() {
    // Nothing in the test process calls `load_users()`.
    assert!(crate::prelude::get_users().is_none());
    assert!(State::get_user(ChatId(1)).is_none());
}

// ─────────────────────────────────────────────────────────────────────────────
// State: poisoned lock
// ─────────────────────────────────────────────────────────────────────────────

fn poisoned(auth_enabled: bool) -> State {
    let s = state(auth_enabled);
    s.set_chat_auth(ChatId(1), AuthState::Authenticated);
    let chats = Arc::clone(&s.chats);
    let _ = std::thread::spawn(move || {
        let _guard = chats.lock().unwrap();
        panic!("poison the lock");
    })
    .join();
    assert!(s.chats.lock().is_err(), "the lock should be poisoned");
    s
}

#[test]
fn poisoned_lock_hides_every_chat() {
    // Pinned: a panic while the lock is held makes every read return the
    // default, so all chats look unauthenticated and idle.
    let s = poisoned(true);
    assert!(s.get_chat_ids().is_empty());
    assert!(s.get_authed_chat_ids().is_empty());
    assert!(s.get_relevant_chat_ids().is_empty());
    assert_eq!(s.get_chat_auth(ChatId(1)), AuthState::Unauthenticated);
    assert_eq!(s.get_chat_state(ChatId(1)), ChatState::Idle);
    assert!(!s.is_authorized(ChatId(1)));
    assert!(!s.is_authorized_to_commmand(ChatId(1)));
}

#[test]
fn poisoned_lock_makes_writes_silent_no_ops() {
    let s = poisoned(true);
    s.set_chat_auth(ChatId(2), AuthState::Authenticated);
    s.set_chat_state(ChatId(2), ChatState::AwaitingAuthToken);
    s.remove_chat(ChatId(1));
    assert!(s.get_chat_ids().is_empty());
}

#[test]
fn poisoned_lock_with_auth_off_still_authorises_everyone() {
    let s = poisoned(false);
    assert!(s.is_authorized(ChatId(1)));
}

// ─────────────────────────────────────────────────────────────────────────────
// Dispatch order in `handle_callback_query`
// ─────────────────────────────────────────────────────────────────────────────

/// Which of the four decoders (process, system resources, systemd, docker)
/// accept the text.
fn accepting_decoders(text: &str) -> [bool; 4] {
    [
        ProcessCallbackAction::decode(text).is_some(),
        SystemResourcesCallbackAction::decode(text).is_some(),
        SystemdCallbackAction::decode(text).is_some(),
        DockerCallbackAction::decode(text).is_some(),
    ]
}

#[test]
fn each_encoded_action_is_accepted_by_exactly_its_own_decoder() {
    // `handle_callback_query` tries the decoders in order, so a prefix clash
    // would send a button to the wrong handler.
    let mut cases: Vec<(String, usize)> = vec![
        (ProcessCallbackAction::Track { pid: 1 }.encode(), 0),
        (ProcessCallbackAction::Untrack { pid: 1 }.encode(), 0),
        (ProcessCallbackAction::KillTree { pid: 1 }.encode(), 0),
        (
            ProcessCallbackAction::Signal {
                pid: 1,
                signal: sig("kill"),
            }
            .encode(),
            0,
        ),
        (
            SystemResourcesCallbackAction::SetThresholds(thresholds(1.0, 2.0, 3.0, 4.0)).encode(),
            1,
        ),
        (
            SystemResourcesCallbackAction::SetRefreshMask(mask_from_bits(5)).encode(),
            1,
        ),
    ];
    for action in service_actions() {
        cases.push((
            SystemdCallbackAction::Control {
                unit_name: "x.service".to_string(),
                action,
            }
            .encode(),
            2,
        ));
    }
    for action in docker_actions("abc") {
        cases.push((action.encode(), 3));
    }
    for (text, owner) in cases {
        let got = accepting_decoders(&text);
        for (i, accepted) in got.iter().enumerate() {
            assert_eq!(*accepted, i == owner, "text {text:?}, decoder {i}");
        }
    }
}

#[test]
fn the_noop_button_data_matches_no_decoder() {
    // the "✅ Tracking" / "🚫 Untracked" buttons carry "noop";
    // `handle_callback_query` ignores it before trying the decoders
    assert_eq!(accepting_decoders("noop"), [false; 4]);
}

// a chat whose link is gone from users.json is logged out
#[test]
fn chats_no_longer_linked_in_the_users_file_are_logged_out() {
    let s = state(true);
    for id in [1, 2] {
        s.set_chat_auth(ChatId(id), AuthState::Authenticated);
    }
    s.set_chat_state(ChatId(3), ChatState::Idle);
    let users = crate::config::Users {
        users: vec![crate::config::User {
            username: "bob".into(),
            password_hash: String::new(),
            telegram_token: String::new(),
            telegram_chat_id: Some(2),
            slack_user_id: None,
        }],
    };

    s.log_out_unlinked_chats(&users);

    assert_eq!(s.get_chat_auth(ChatId(1)), AuthState::Unauthenticated);
    assert_eq!(s.get_chat_auth(ChatId(2)), AuthState::Authenticated);
    assert_eq!(s.get_chat_auth(ChatId(3)), AuthState::Unauthenticated);
}
