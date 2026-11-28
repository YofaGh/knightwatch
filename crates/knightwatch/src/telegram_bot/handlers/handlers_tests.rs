#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use super::{PollButton, pause_resume_button};
use crate::telegram_bot::{keyboards::subsystem_polling_keyboard, models::Subsystem};

const ALL: [Subsystem; 5] = [
    Subsystem::ProcessTracker,
    Subsystem::ScreenCapture,
    Subsystem::SystemResources,
    Subsystem::Systemd,
    Subsystem::DockerTracker,
];

#[test]
fn every_pause_and_resume_button_on_the_keyboard_is_recognised() {
    for s in ALL {
        let row = &subsystem_polling_keyboard(&s).keyboard[0];
        assert_eq!(
            pause_resume_button(&row[0].text),
            Some((s.clone(), PollButton::Pause)),
            "{}",
            row[0].text
        );
        assert_eq!(
            pause_resume_button(&row[1].text),
            Some((s, PollButton::Resume)),
            "{}",
            row[1].text
        );
    }
}

// finding 41: other text must not reach the user lookup, which sent
// "Could not find your user session" to unlinked chats before the real reply
#[test]
fn other_text_is_not_a_pause_or_resume_button() {
    for text in [
        "🔑 Authenticate",
        "❌ Cancel",
        "🔴 Stop",
        "hello",
        "⏸️ Pause",
        "⏸️ Pause Nothing",
        "▶️ Resume ",
        "🕐 Set Systemd Interval",
    ] {
        assert_eq!(pause_resume_button(text), None, "{text}");
    }
}
