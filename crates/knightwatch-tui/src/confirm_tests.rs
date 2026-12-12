#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use super::*;
use crate::test_fixtures::draw;

const SHUTDOWN: &str = "Shut down the server? Monitoring stops until it is started again by hand.";

fn shown(message: &str, w: u16, h: u16) -> String {
    let state = ConfirmState::new("Shut down", message);
    draw(w, h, |f| state.render(f, f.area()))
}

#[test]
fn long_messages_are_read_in_full_with_the_hint_at_80x24_and_50x14() {
    let long = format!("Kill container {}?", "very-long-container-name-".repeat(5));
    for (w, h) in [(80, 24), (50, 14)] {
        let out = shown(SHUTDOWN, w, h);
        let flat = letters(&out);
        assert!(flat.contains("startedagainbyhand."), "{w}x{h}\n{out}");
        assert!(out.contains("y confirm"), "{w}x{h}\n{out}");
        let out = shown(&long, w, h);
        assert!(out.contains("y confirm"), "{w}x{h}\n{out}");
        let flat = letters(&out);
        assert!(
            flat.contains(&"very-long-container-name-".repeat(5)),
            "{out}"
        );
    }
}

#[test]
fn a_message_taller_than_the_window_keeps_the_hint() {
    let huge = "word ".repeat(400);
    assert!(shown(&huge, 50, 14).contains("y confirm"));
}

#[test]
fn tiny_windows_do_not_panic() {
    for w in 0..30 {
        for h in 0..8 {
            shown(SHUTDOWN, w, h);
        }
    }
}

/// The text without the box's borders and spaces, so wrapping cannot hide a match.
fn letters(out: &str) -> String {
    out.chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '.'))
        .collect()
}
