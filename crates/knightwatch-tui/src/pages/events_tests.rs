#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use std::sync::atomic::Ordering;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui_image::picker::Picker;
use serde_json::json;

use super::*;
use crate::{
    app::App,
    data::Store,
    events::AppEvent,
    test_fixtures::{draw, info_all_on, key, store_with},
    utils::newest_first as server_page,
};

fn ts(n: usize) -> String {
    format!(
        "2026-11-04T{:02}:{:02}:{:02}+00:00",
        n / 3600,
        n / 60 % 60,
        n % 60
    )
}

/// Higher `n` is newer.
fn ev(n: usize) -> StoredEvent {
    StoredEvent {
        event: format!("event.{n}"),
        timestamp: ts(n),
        source: EventSource::Systemd,
        data: json!({ "n": n }),
    }
}

/// Events as the page holds them: newest first.
fn newest_first(range: std::ops::Range<usize>) -> Vec<StoredEvent> {
    range.rev().map(ev).collect()
}

fn query() -> Arc<Mutex<EventsQuery>> {
    Arc::new(Mutex::new(EventsQuery {
        source: None,
        range: EventsRange::Day,
        generation: 0,
    }))
}

fn generation(q: &Arc<Mutex<EventsQuery>>) -> u64 {
    q.lock().unwrap().generation
}

/// A page with 100 events, 1000..1100, in generation 0.
fn loaded() -> (EventsPage, Arc<Mutex<EventsQuery>>) {
    let q = query();
    let mut p = EventsPage::new(q.clone());
    p.on_page(0, newest_first(1000..1100));
    (p, q)
}

fn ctx(s: &Store) -> Ctx<'_> {
    Ctx {
        store: s,
        can_act: true,
    }
}

fn press(p: &mut EventsPage, code: KeyCode) -> Outcome {
    p.key(key(code), &ctx(&store_with(info_all_on())))
}

fn screen(p: &mut EventsPage, s: &Store, w: u16, h: u16) -> String {
    let cx = ctx(s);
    draw(w, h, |f| p.render(f, f.area(), &cx))
}

fn names(p: &EventsPage) -> Vec<&str> {
    p.list.events.iter().map(|e| e.event.as_str()).collect()
}

#[test]
fn older_page_from_the_server_is_sorted_and_appended() {
    let (mut p, _) = loaded();
    // 900..=1000 as the server sends it: oldest first, the cursor's event included.
    p.list
        .append_older(server_page((900..=1000).map(ev).collect()));
    assert_eq!(p.list.events.len(), 200);
    assert_eq!(p.list.events[100].event, "event.999");
    assert_eq!(p.list.events[199].event, "event.900");
    assert!(p.list.has_more);
    assert_eq!(p.list.cursor(), Some(ts(900).as_str()));
}

#[test]
fn ties_at_the_cursor_are_not_duplicated() {
    let (mut p, _) = loaded();
    p.list
        .append_older(server_page((900..=1000).map(ev).collect()));
    assert_eq!(names(&p).iter().filter(|n| **n == "event.1000").count(), 1);
}

#[test]
fn no_fresh_older_events_stops_loading() {
    let (mut p, _) = loaded();
    p.list.append_older(vec![ev(1000)]);
    assert!(!p.list.has_more);
    assert_eq!(p.list.events.len(), 100);
}

#[test]
fn stops_at_the_5000_cap() {
    let (mut p, _) = loaded();
    p.list.replace_first_page(newest_first(1000..5999));
    assert_eq!(p.list.events.len(), 4999);
    p.list
        .append_older(server_page((800..=1000).map(ev).collect()));
    assert_eq!(p.list.events.len(), EVENTS_CAP);
    assert!(!p.list.has_more);
    p.list.has_more = true;
    p.state.select(row_key(p.list.meta.last().unwrap().id));
    assert!(matches!(press(&mut p, KeyCode::Down), Outcome::Handled));
    assert!(!p.list.has_more);
}

#[test]
fn merge_newest_prepends_only_new_events() {
    let (mut p, _) = loaded();
    p.list
        .append_older(server_page((900..=1000).map(ev).collect()));
    p.list
        .merge_newest(vec![ev(1101), ev(1100), ev(1099), ev(1098)]);
    assert_eq!(p.list.events.len(), 202);
    assert_eq!(names(&p)[..3], ["event.1101", "event.1100", "event.1099"]);
    assert_eq!(p.list.events[201].event, "event.900");
}

#[test]
fn highlight_stays_on_its_event_when_new_ones_arrive() {
    let (mut p, _) = loaded();
    for _ in 0..3 {
        press(&mut p, KeyCode::Down);
    }
    let before = p.state.resolve(&p.rows()).unwrap();
    assert_eq!(before, 3);
    p.on_page(0, newest_first(1098..1102));
    let rows = p.rows();
    let at = p.state.resolve(&rows).unwrap();
    assert_eq!(p.list.events[at].event, "event.1096");
    assert_eq!(at, 5);
}

#[test]
fn left_right_change_source_and_bump_generation() {
    let (mut p, q) = loaded();
    assert!(matches!(press(&mut p, KeyCode::Left), Outcome::Ignored));
    assert_eq!(generation(&q), 0);
    let Outcome::Run(Action::LoadEventsPage {
        generation: 1,
        source: Some(EventSource::ScreenCapture),
        since,
    }) = press(&mut p, KeyCode::Right)
    else {
        panic!("expected a first-page load");
    };
    assert!(since.starts_with("20"));
    assert_eq!(q.lock().unwrap().source, Some(EventSource::ScreenCapture));
    assert!(p.list.events.is_empty());
    assert!(p.loading);
    press(&mut p, KeyCode::Right);
    assert_eq!(generation(&q), 2);
    let Outcome::Run(Action::LoadEventsPage {
        generation: 3,
        source: Some(EventSource::ScreenCapture),
        ..
    }) = press(&mut p, KeyCode::Left)
    else {
        panic!("expected a first-page load");
    };
    // The last source has nothing further right.
    for _ in 0..10 {
        press(&mut p, KeyCode::Right);
    }
    assert!(matches!(press(&mut p, KeyCode::Right), Outcome::Ignored));
    assert_eq!(q.lock().unwrap().source, Some(EventSource::DockerTracker));
}

#[test]
fn r_cycles_1h_24h_7d_30d_and_bumps_generation() {
    let (mut p, q) = loaded();
    let mut seen = vec![];
    for n in 1..=4 {
        let Outcome::Run(Action::LoadEventsPage { generation, .. }) =
            press(&mut p, KeyCode::Char('r'))
        else {
            panic!("expected a first-page load");
        };
        assert_eq!(generation, n);
        seen.push(q.lock().unwrap().range.label());
    }
    assert_eq!(seen, ["7d", "30d", "1h", "24h"]);
}

#[test]
fn stale_generation_response_is_dropped() {
    let (mut p, _) = loaded();
    press(&mut p, KeyCode::Right);
    p.on_page(0, newest_first(500..600));
    p.on_older(0, Ok(vec![ev(10)]));
    p.on_older(0, Err("late".into()));
    assert!(p.list.events.is_empty());
    assert!(p.loading);
    assert!(p.older_error.is_none());
}

#[test]
fn change_load_replaces_then_ticks_merge_and_keep_older_pages() {
    let (mut p, _) = loaded();
    press(&mut p, KeyCode::Right);
    p.on_page(1, newest_first(2000..2100));
    assert!(!p.loading);
    assert_eq!(p.list.events.len(), 100);
    assert!(p.list.has_more);
    p.on_older(1, Ok(server_page((1900..=2000).map(ev).collect())));
    assert_eq!(p.list.events.len(), 200);
    // The poller's answer for the same generation only adds what is new.
    p.on_page(1, newest_first(2001..2103));
    assert_eq!(p.list.events.len(), 203);
    assert_eq!(p.list.events[0].event, "event.2102");
    assert_eq!(p.list.events[202].event, "event.1900");
}

#[test]
fn scrolling_to_the_bottom_asks_for_older_once() {
    let (mut p, _) = loaded();
    let mut asked = vec![];
    for _ in 0..150 {
        if let Outcome::Run(a) = press(&mut p, KeyCode::Down) {
            asked.push(a);
        }
    }
    let [
        Action::LoadOlderEvents {
            generation: 0,
            source: None,
            since,
            until,
        },
    ] = asked.as_slice()
    else {
        panic!("expected one request, got {asked:?}");
    };
    assert_eq!(until, &ts(1000));
    assert!(since.starts_with("20"));
    // The answer frees the next ask.
    p.on_older(0, Ok(server_page((900..=1000).map(ev).collect())));
    let mut again = 0;
    for _ in 0..150 {
        if matches!(press(&mut p, KeyCode::Down), Outcome::Run(_)) {
            again += 1;
        }
    }
    assert_eq!(again, 1);
}

#[test]
fn failed_older_load_says_so_and_stops() {
    let (mut p, _) = loaded();
    for _ in 0..99 {
        press(&mut p, KeyCode::Down);
    }
    assert!(p.older_pending);
    p.on_older(0, Err("server said no".into()));
    assert!(!p.older_pending);
    assert!(!p.list.has_more);
    assert!(matches!(press(&mut p, KeyCode::Down), Outcome::Handled));
    let s = store_with(info_all_on());
    let out = screen(&mut p, &s, 100, 20);
    assert!(
        out.contains("Couldn't load older events: server said no"),
        "{out}"
    );
}

#[test]
fn failed_first_page_shows_the_error_instead_of_waiting() {
    let q = query();
    let mut p = EventsPage::new(q);
    let mut s = store_with(info_all_on());
    assert!(screen(&mut p, &s, 100, 10).contains("Waiting for data"));
    s.events_status.fail("connection refused".into());
    let out = screen(&mut p, &s, 100, 10);
    assert!(out.contains("Update failed"), "{out}");
    assert!(out.contains("connection refused"), "{out}");
    assert!(!out.contains("Waiting for data"), "{out}");
}

#[test]
fn search_only_filters_loaded_events() {
    let q = query();
    let mut p = EventsPage::new(q);
    let mut named = ev(5);
    named.data = json!({ "unit": "Nginx.service" });
    p.on_page(0, vec![named, ev(4), ev(3)]);
    let s = store_with(info_all_on());
    press(&mut p, KeyCode::Char('/'));
    assert!(p.typing());
    for c in "nginx".chars() {
        press(&mut p, KeyCode::Char(c));
    }
    assert_eq!(p.rows().len(), 1);
    press(&mut p, KeyCode::Enter);
    assert!(!p.typing());
    assert_eq!(p.rows().len(), 1);
    press(&mut p, KeyCode::Char('/'));
    press(&mut p, KeyCode::Char('z'));
    assert!(screen(&mut p, &s, 100, 10).contains("No loaded events match \"nginxz\""));
    // `Esc` clears the search and leaves the typing mode.
    press(&mut p, KeyCode::Esc);
    assert!(!p.typing());
    assert_eq!(p.rows().len(), 3);
}

#[test]
fn search_types_altgr_characters_but_not_ctrl_ones() {
    let (mut p, _) = loaded();
    press(&mut p, KeyCode::Char('/'));
    let altgr = KeyEvent::new(
        KeyCode::Char('@'),
        KeyModifiers::CONTROL | KeyModifiers::ALT,
    );
    let ctrl = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL);
    let s = store_with(info_all_on());
    p.key(altgr, &ctx(&s));
    p.key(ctrl, &ctx(&s));
    assert_eq!(p.search, "@");
}

#[test]
fn enter_shows_full_event_data_and_esc_returns() {
    let q = query();
    let mut p = EventsPage::new(q);
    let mut e = ev(5);
    e.data = json!({ "unit": "nginx.service", "reason": "killed" });
    p.on_page(0, vec![e, ev(4)]);
    let s = store_with(info_all_on());
    assert!(matches!(press(&mut p, KeyCode::Enter), Outcome::Handled));
    assert!(p.open.is_some());
    let out = screen(&mut p, &s, 80, 20);
    assert!(out.contains("nginx.service"), "{out}");
    assert!(out.contains("killed"), "{out}");
    assert!(out.contains("2026-11-04T00:00:05+00:00"), "{out}");
    assert_eq!(
        p.hints(&ctx(&s)),
        vec![Hint("PgUp PgDn", "scroll"), Hint("Esc", "back")]
    );
    press(&mut p, KeyCode::Esc);
    assert!(p.open.is_none());
    assert!(screen(&mut p, &s, 80, 20).contains("event.5"));
}

#[test]
fn panel_at_100_full_screen_below() {
    let q = query();
    let mut p = EventsPage::new(q);
    let mut e = ev(5);
    e.data = json!({ "reason": "killed" });
    p.on_page(0, vec![e]);
    let s = store_with(info_all_on());
    // The highlighted event shows beside the list from 100 columns.
    let wide = screen(&mut p, &s, 100, 20);
    assert!(
        wide.contains("killed") && wide.contains("r range"),
        "{wide}"
    );
    let narrow = screen(&mut p, &s, 99, 20);
    assert!(!narrow.contains("killed"), "{narrow}");
    // Opened, below 100 it takes the whole page.
    press(&mut p, KeyCode::Enter);
    let full = screen(&mut p, &s, 99, 20);
    assert!(
        full.contains("killed") && !full.contains("r range"),
        "{full}"
    );
    let side = screen(&mut p, &s, 100, 20);
    assert!(
        side.contains("killed") && side.contains("r range"),
        "{side}"
    );
}

#[test]
fn empty_range_says_so() {
    let q = query();
    let mut p = EventsPage::new(q);
    p.on_page(0, vec![]);
    let s = store_with(info_all_on());
    assert!(screen(&mut p, &s, 100, 10).contains("No events in the last 24h"));
    assert!(matches!(press(&mut p, KeyCode::Enter), Outcome::Ignored));
}

#[test]
fn huge_event_data_does_not_panic() {
    let q = query();
    let mut p = EventsPage::new(q);
    let mut e = ev(5);
    e.data = json!({
        "big": "x".repeat(3_000_000),
        "ctl": "a\u{7}b\u{1b}[31mc\r\nd",
        "list": (0..5000).collect::<Vec<_>>(),
    });
    e.event = "bad\u{1b}[2Jname\nline".into();
    p.on_page(0, vec![e]);
    let s = store_with(info_all_on());
    press(&mut p, KeyCode::Enter);
    for (w, h) in [(100, 20), (60, 14), (50, 14)] {
        let out = screen(&mut p, &s, w, h);
        assert!(!out.contains('\u{1b}') && !out.contains('\u{7}'), "{out}");
        for _ in 0..30 {
            press(&mut p, KeyCode::PageDown);
        }
        screen(&mut p, &s, w, h);
    }
    assert!(p.scroll > 0);
    for _ in 0..200 {
        press(&mut p, KeyCode::PageUp);
    }
    assert_eq!(p.scroll, 0);
}

#[test]
fn wanted_events_only_while_page_is_open() {
    let mut a = App::new(info_all_on(), Picker::halfblocks());
    assert!(!a.wanted.events.load(Ordering::Relaxed));
    a.handle_app_event(AppEvent::Input(crossterm::event::Event::Key(key(
        KeyCode::Char('5'),
    ))));
    assert!(a.wanted.events.load(Ordering::Relaxed));
    // The app routes the poller's page and an older page to the Events page.
    a.handle_app_event(AppEvent::EventsPage {
        generation: 0,
        events: newest_first(1000..1100),
    });
    a.handle_app_event(AppEvent::OlderEvents {
        generation: 0,
        result: Ok(server_page((900..=1000).map(ev).collect())),
    });
    let out = draw(100, 20, |f| a.render(f));
    assert!(out.contains("event.1099"), "{out}");
    a.handle_app_event(AppEvent::Input(crossterm::event::Event::Key(key(
        KeyCode::Char('1'),
    ))));
    assert!(!a.wanted.events.load(Ordering::Relaxed));
}

#[test]
fn page_sharing_nothing_with_the_list_replaces_it() {
    let (mut p, _) = loaded();
    p.list
        .append_older(server_page((900..=1000).map(ev).collect()));
    p.since = Some("old".into());
    // Back after a long absence: the newest 100 start well above what is held.
    p.on_page(0, newest_first(3000..3100));
    assert_eq!(p.list.events.len(), 100);
    assert_eq!(p.list.events[0].event, "event.3099");
    assert!(p.list.has_more);
    assert_ne!(p.since.as_deref(), Some("old"));
    assert_eq!(p.state.resolve(&p.rows()), Some(0));
}

#[test]
fn burst_bigger_than_a_page_replaces_too_and_drops_the_pending_older_answer() {
    let (mut p, _) = loaded();
    for _ in 0..99 {
        press(&mut p, KeyCode::Down);
    }
    assert!(p.older_pending);
    p.on_page(0, newest_first(1500..1600));
    assert_eq!(p.list.events.len(), 100);
    // The answer was for the old list's end.
    p.on_older(0, Ok(server_page((900..=1000).map(ev).collect())));
    assert_eq!(p.list.events.len(), 100);
    assert!(!p.older_pending);
}

#[test]
fn page_with_overlap_still_merges() {
    let (mut p, _) = loaded();
    p.on_page(0, newest_first(1050..1110));
    assert_eq!(p.list.events.len(), 110);
    assert_eq!(p.list.events[0].event, "event.1109");
    assert_eq!(p.list.events[109].event, "event.1000");
}

#[test]
fn week_rows_fit_the_date_source_and_event() {
    // Whether a day view shows the date depends on today: short_ranges_date_only_events_from_other_days.
    let (mut p, _) = loaded();
    let s = store_with(info_all_on());
    let day = screen(&mut p, &s, 80, 12);
    assert!(day.contains("Time (UTC)"), "{day}");
    press(&mut p, KeyCode::Char('r'));
    p.on_page(1, newest_first(1000..1100));
    let week = screen(&mut p, &s, 80, 12);
    assert!(week.contains("Time (UTC)"), "{week}");
    assert!(week.contains("11-04 00:18:19"), "{week}");
    assert!(
        week.contains("Service") && week.contains("event.1099"),
        "{week}"
    );
}

#[test]
fn view_does_not_move_when_new_events_arrive_above() {
    let (mut p, _) = loaded();
    let s = store_with(info_all_on());
    screen(&mut p, &s, 80, 12);
    for _ in 0..30 {
        press(&mut p, KeyCode::Down);
    }
    screen(&mut p, &s, 80, 12);
    let offset = p.state.offset;
    assert!(offset > 0);
    p.on_page(0, newest_first(1098..1103));
    assert_eq!(p.state.offset, offset + 3);
}

#[test]
fn same_data_in_another_key_order_is_one_event() {
    let (mut p, _) = loaded();
    let mut a = ev(2000);
    a.data = json!({ "a": 1, "b": { "c": 2, "d": 3 } });
    let mut b = ev(2000);
    b.data = json!({ "b": { "d": 3, "c": 2 }, "a": 1 });
    p.on_page(0, vec![a, ev(1099)]);
    p.on_page(0, vec![b, ev(1099)]);
    assert_eq!(p.list.events.len(), 101);
}

#[test]
fn tick_landing_while_loading_after_a_change_is_not_doubled() {
    let (mut p, _) = loaded();
    press(&mut p, KeyCode::Right);
    // The poller's answer comes first, then the action's, a bit older.
    p.on_page(1, newest_first(2001..2101));
    p.on_page(1, newest_first(2000..2100));
    assert_eq!(p.list.events.len(), 101);
    assert!(!p.loading);
}

#[test]
fn first_page_failure_after_a_change_shows_the_error() {
    let (mut p, _) = loaded();
    press(&mut p, KeyCode::Right);
    let mut s = store_with(info_all_on());
    s.events_status.fail("connection refused".into());
    let out = screen(&mut p, &s, 100, 10);
    assert!(out.contains("connection refused"), "{out}");
    assert!(
        !out.contains("Waiting for data") && !out.contains("event.10"),
        "{out}"
    );
}

fn tied(name: &str, n: usize) -> StoredEvent {
    StoredEvent {
        event: name.into(),
        ..ev(n)
    }
}

#[test]
fn paging_across_two_oldest_first_pages_with_a_tie_at_the_cursor() {
    let q = query();
    let mut p = EventsPage::new(q);
    // The server's newest page, oldest first: two events share the oldest time.
    let mut first = vec![tied("tie.a", 1000), tied("tie.b", 1000)];
    first.extend((1001..1100).map(ev));
    p.on_page(0, server_page(first));
    assert_eq!(p.list.events[0].event, "event.1099");
    assert_eq!(p.list.cursor(), Some(ts(1000).as_str()));
    // Older page for `until = cursor`, oldest first, ties included.
    let mut older: Vec<_> = (900..1000).map(ev).collect();
    older.extend([tied("tie.a", 1000), tied("tie.b", 1000)]);
    p.on_older(0, Ok(server_page(older)));
    assert_eq!(p.list.events.len(), 201);
    assert_eq!(
        names(&p).iter().filter(|n| n.starts_with("tie.")).count(),
        2
    );
    assert_eq!(p.list.events[200].event, "event.900");
    assert_eq!(p.list.cursor(), Some(ts(900).as_str()));
    p.list.merge_newest(vec![ev(1100)]);
    assert_eq!(p.list.events[0].event, "event.1100");
    assert_eq!(p.list.events.len(), 202);
}

#[test]
fn short_ranges_date_only_events_from_other_days() {
    let at = |date: &str| StoredEvent {
        timestamp: format!("{date}T10:00:00+00:00"),
        ..ev(1)
    };
    let (mut p, _q) = loaded();
    p.list
        .replace_first_page(vec![at(&crate::widgets::today_utc()), at("2000-01-01")]);
    let times = |p: &EventsPage| -> Vec<String> {
        p.rows().into_iter().map(|r| r.cells[0].clone()).collect()
    };
    assert_eq!(times(&p), ["10:00:00", "01-01 10:00:00"]);
    // Long ranges always show the date.
    p.range = EventsRange::Week;
    assert_eq!(times(&p)[0].len(), 14);
}
