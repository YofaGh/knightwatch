#![allow(
    clippy::assert_is_empty,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use crossterm::event::{KeyCode, KeyModifiers, MouseEvent};
use std::sync::atomic::Ordering;

use super::*;
use crate::{
    app::App,
    data::Store,
    events::{AppEvent, RequestError},
    test_fixtures::{draw, info_all_on, key, store_with},
};

const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

fn shot(id: u32, name: &str) -> ScreenshotImage {
    ScreenshotImage {
        data: PNG.to_string(),
        mime: "image/png".to_string(),
        monitor_name: name.to_string(),
        monitor_id: id,
        width: 1280,
        height: 720,
        timestamp: "2026-11-04T12:00:00+00:00".to_string(),
    }
}

fn bad(id: u32, name: &str) -> ScreenshotImage {
    ScreenshotImage {
        data: "not an image".to_string(),
        ..shot(id, name)
    }
}

fn page(images: &[ScreenshotImage]) -> ScreensPage {
    let mut p = ScreensPage::new(Picker::halfblocks());
    p.set_images(images);
    p
}

fn three() -> ScreensPage {
    page(&[shot(1, "HDMI-1"), shot(2, "DP-2"), shot(3, "eDP-3")])
}

fn store() -> Store {
    store_with(info_all_on())
}

fn screen(p: &mut ScreensPage, s: &Store, w: u16, h: u16) -> String {
    let ctx = Ctx {
        store: s,
        can_act: true,
    };
    draw(w, h, |f| p.render(f, f.area(), &ctx))
}

fn press(p: &mut ScreensPage, s: &Store, code: KeyCode) -> Outcome {
    let ctx = Ctx {
        store: s,
        can_act: true,
    };
    p.key(key(code), &ctx)
}

fn large(p: &ScreensPage) -> u32 {
    p.shots.get(p.large()).unwrap().monitor_id
}

#[test]
fn right_and_left_change_the_large_monitor_and_wrap() {
    let s = store();
    let mut p = three();
    assert_eq!(large(&p), 1);
    press(&mut p, &s, KeyCode::Right);
    assert_eq!(large(&p), 2);
    press(&mut p, &s, KeyCode::Right);
    press(&mut p, &s, KeyCode::Right);
    assert_eq!(large(&p), 1);
    press(&mut p, &s, KeyCode::Left);
    assert_eq!(large(&p), 3);
    assert!(matches!(press(&mut p, &s, KeyCode::Up), Outcome::Ignored));
}

#[test]
fn choice_survives_new_screenshots() {
    let mut p = three();
    p.chosen = Some(2);
    p.set_images(&[shot(3, "eDP-3"), shot(2, "DP-2"), shot(1, "HDMI-1")]);
    assert_eq!(large(&p), 2);
}

#[test]
fn gone_monitor_falls_back_to_the_first() {
    let mut p = three();
    p.chosen = Some(2);
    p.set_images(&[shot(3, "eDP-3"), shot(1, "HDMI-1")]);
    assert_eq!(large(&p), 3);
    assert_eq!(p.chosen, None);
}

#[test]
fn name_size_and_capture_time_appear_above_the_image() {
    let s = store();
    let out = screen(&mut page(&[shot(1, "HDMI-1")]), &s, 80, 24);
    let first = out.lines().next().unwrap();
    assert!(first.contains("HDMI-1"), "{first}");
    assert!(first.contains("1280x720"));
    assert!(first.contains("2026-11-04 12:00:00 UTC"), "{first}");
    assert!(!first.contains(" of "));
}

#[test]
fn side_images_only_at_100_columns_and_more() {
    let s = store();
    let mut p = three();
    let wide = screen(&mut p, &s, 100, 30);
    assert!(wide.contains("DP-2") && wide.contains("eDP-3"));
    assert_eq!(p.hits.len(), 2);
    let narrow = screen(&mut p, &s, 99, 30);
    assert!(!narrow.contains("eDP-3"));
    assert!(p.hits.is_empty());
    assert!(narrow.contains("(1 of 3)"));
}

#[test]
fn clicking_a_side_image_makes_it_large() {
    let s = store();
    let ctx = Ctx {
        store: &s,
        can_act: true,
    };
    let mut p = three();
    screen(&mut p, &s, 120, 40);
    let (rect, id) = p.hits.get(1).copied().unwrap();
    let click = |column, row| MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column,
        row,
        modifiers: KeyModifiers::NONE,
    };
    assert!(matches!(p.mouse(click(0, 0), &ctx), Outcome::Ignored));
    assert!(matches!(
        p.mouse(click(rect.x + 1, rect.y + 1), &ctx),
        Outcome::Handled
    ));
    assert_eq!(large(&p), id);
}

#[test]
fn bad_image_data_says_so_and_keeps_the_rest() {
    let s = store();
    let mut p = page(&[shot(1, "HDMI-1"), bad(2, "DP-2\nx")]);
    let out = screen(&mut p, &s, 80, 24);
    assert!(out.contains("Could not read the image of DP-2 x"), "{out}");
    assert!(out.contains("HDMI-1"));
    assert!(!out.contains("Waiting"));
    // Only bad images: the note stays, and nothing panics.
    let out = screen(&mut page(&[bad(1, "HDMI-1")]), &s, 80, 24);
    assert!(out.contains("Could not read"));
}

#[test]
fn paused_says_so_and_points_to_settings() {
    let s = store();
    s.controls.get(Monitor::Screen).lock().unwrap().paused = true;
    let out = screen(&mut three(), &s, 80, 24);
    assert!(out.contains("paused") && out.contains("Settings"), "{out}");
}

#[test]
fn waiting_before_first_images() {
    let s = store();
    let out = screen(&mut ScreensPage::new(Picker::halfblocks()), &s, 80, 24);
    assert!(out.contains("Waiting for screenshots"));
}

#[test]
fn failed_fetch_keeps_the_last_images() {
    let mut s = store();
    s.apply(&AppEvent::FetchFailed {
        feed: crate::data::FeedId::Screens,
        error: RequestError {
            message: "boom".to_string(),
            unauthorized: false,
        },
    });
    let out = screen(&mut three(), &s, 100, 30);
    assert!(
        out.contains("Update failed") && out.contains("HDMI-1"),
        "{out}"
    );
}

#[test]
fn hints_and_keys_only_with_two_monitors() {
    let s = store();
    let ctx = Ctx {
        store: &s,
        can_act: true,
    };
    let mut one = page(&[shot(1, "HDMI-1")]);
    assert!(one.hints(&ctx).is_empty());
    assert!(matches!(
        press(&mut one, &s, KeyCode::Right),
        Outcome::Ignored
    ));
    assert_eq!(three().hints(&ctx).len(), 1);
}

#[test]
fn survives_tiny_and_odd_shapes() {
    let s = store();
    let mut p = three();
    for (w, h) in [
        (0, 0),
        (1, 1),
        (50, 14),
        (3, 200),
        (300, 2),
        (200, 14),
        (100, 1),
    ] {
        screen(&mut p, &s, w, h);
    }
}

fn app_on_screens() -> App {
    let mut a = App::new(info_all_on(), Picker::halfblocks());
    a.handle_app_event(AppEvent::Input(crossterm::event::Event::Key(key(
        KeyCode::Char('4'),
    ))));
    a
}

#[test]
fn wanted_screens_only_while_page_is_open() {
    let mut a = App::new(info_all_on(), Picker::halfblocks());
    assert!(!a.wanted.screens.load(Ordering::Relaxed));
    a.handle_app_event(AppEvent::Input(crossterm::event::Event::Key(key(
        KeyCode::Char('4'),
    ))));
    assert!(a.wanted.screens.load(Ordering::Relaxed));
    a.handle_app_event(AppEvent::Input(crossterm::event::Event::Key(key(
        KeyCode::Char('1'),
    ))));
    assert!(!a.wanted.screens.load(Ordering::Relaxed));
}

#[test]
fn images_are_decoded_only_while_screens_is_open() {
    let mut a = App::new(info_all_on(), Picker::halfblocks());
    a.handle_app_event(AppEvent::ScreenImages(vec![shot(1, "HDMI-1")]));
    let mut a2 = app_on_screens();
    a2.handle_app_event(AppEvent::ScreenImages(vec![shot(1, "HDMI-1")]));
    assert!(draw(80, 24, |f| a2.render(f)).contains("HDMI-1"));
    // The late batch was dropped, so coming back shows waiting, not a stale panic.
    a.handle_app_event(AppEvent::Input(crossterm::event::Event::Key(key(
        KeyCode::Char('4'),
    ))));
    assert!(draw(80, 24, |f| a.render(f)).contains("Waiting for screenshots"));
}
