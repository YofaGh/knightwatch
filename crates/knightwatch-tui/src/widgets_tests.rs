#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use super::*;

fn text(line: &Line) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

#[test]
fn one_line_flattens_and_cuts_on_char_boundary() {
    assert_eq!(one_line("añb\nc", 3), "añ…");
    assert_eq!(one_line("a\nb", 10), "a b");
    assert_eq!(one_line("abc", 3), "abc");
    assert_eq!(one_line("abc", 1), "…");
    assert_eq!(one_line("abc", 0), "");
}

#[test]
fn feed_notice_is_silent_on_healthy_data() {
    let mut feed = Feed::default();
    assert!(feed_notice(&feed, false).is_none());
    feed.set(1);
    assert!(feed_notice(&feed, false).is_none());
}

#[test]
fn feed_notice_says_what_failed_and_when_it_last_worked() {
    let mut feed = Feed::<u8>::default();
    feed.fail("no\nroute".to_string());
    let never = text(&feed_notice(&feed, false).unwrap());
    assert!(never.contains("no route"), "{never}");
    assert!(never.contains("never worked"), "{never}");
    assert!(!never.contains("Paused"), "{never}");

    feed.set(1);
    feed.fail("boom".to_string());
    let later = text(&feed_notice(&feed, true).unwrap());
    assert!(later.contains("boom"), "{later}");
    assert!(later.contains("0s ago"), "{later}");
    assert!(later.contains("Paused"), "{later}");
    assert!(later.contains("out of date"), "{later}");
}

#[test]
fn feed_notice_marks_paused_data_as_possibly_out_of_date() {
    let mut feed = Feed::default();
    feed.set(1);
    let notice = text(&feed_notice(&feed, true).unwrap());
    assert!(notice.contains("out of date"), "{notice}");
}

#[test]
fn bar_fills_by_percent() {
    assert_eq!(bar(50.0, 4), "██░░");
    assert_eq!(bar(150.0, 2), "██");
}

#[test]
fn utc_time_reads_well_and_leaves_odd_values_alone() {
    assert_eq!(
        utc_time("2026-11-04T17:44:18.792224800+00:00"),
        "2026-11-04 17:44:18 UTC"
    );
    assert_eq!(
        utc_time("2026-11-04T17:44:18+00:00"),
        "2026-11-04 17:44:18 UTC"
    );
    assert_eq!(utc_time("2026-11-04T17:44:18Z"), "2026-11-04 17:44:18 UTC");
    for odd in [
        "",
        "yesterday",
        "2026-11-04T17:44:18+02:00",
        "2026-11-04T1x:44:18Z",
    ] {
        assert_eq!(utc_time(odd), odd);
    }
}

#[test]
fn event_time_gets_a_date_when_not_from_today() {
    let event = |timestamp: &str| StoredEvent {
        event: "boot".to_string(),
        timestamp: timestamp.to_string(),
        source: EventSource::Systemd,
        data: serde_json::json!({}),
    };
    let e = event("2026-11-03T23:59:58.5+00:00");
    assert_eq!(event_row(&e, "2026-11-03")[0], "23:59:58");
    assert_eq!(event_row(&e, "2026-11-04")[0], "11-03 23:59:58");
    assert_eq!(event_row(&event("odd"), "2026-11-04")[0], "--");
    assert_eq!(today_utc().len(), 10);
}

#[test]
fn section_heading_fills_the_width_with_a_rule() {
    assert_eq!(text(&section_heading("Host", 10)), "Host ─────");
    assert_eq!(text(&section_heading("Host", 5)), "Host ");
}

fn table_rows() -> Vec<TableRow> {
    ["a", "b", "c"]
        .map(|k| TableRow {
            key: k.to_string(),
            cells: vec![k.to_string()],
            problem: false,
            indent: false,
        })
        .into()
}

#[test]
fn table_rule_sits_under_the_header_and_clicks_still_land_on_rows() {
    let columns = [Column {
        title: "Name",
        width: Constraint::Min(0),
        right: false,
    }];
    let mut state = ListState::default();
    let out = crate::test_fixtures::draw(8, 5, |f| {
        render_table(f, f.area(), &columns, &table_rows(), &mut state);
    });
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[1], "────────");
    assert!(lines[2].contains('a') && lines[4].contains('c'), "{out}");
    assert_eq!(state.view, 3);
    assert_eq!(state.hits[0].0.y, 2);
    assert_eq!(state.hits[2].0.y, 4);
}

#[test]
fn a_short_table_drops_the_rule_to_keep_a_row() {
    let columns = [Column {
        title: "Name",
        width: Constraint::Min(0),
        right: false,
    }];
    let mut state = ListState::default();
    let out = crate::test_fixtures::draw(8, 3, |f| {
        render_table(f, f.area(), &columns, &table_rows(), &mut state);
    });
    assert!(!out.contains('─'), "{out}");
    assert_eq!(state.view, 2);
    assert_eq!(state.hits[0].0.y, 1);
}

// drift D3: usage colours follow the server's warn level, critical at max(95, warn)
#[test]
fn threshold_color_matches_server_health() {
    assert_eq!(threshold_color(75.0, 90.0), theme::SUCCESS);
    assert_eq!(threshold_color(90.0, 90.0), theme::WARNING);
    assert_eq!(threshold_color(94.9, 90.0), theme::WARNING);
    assert_eq!(threshold_color(95.0, 90.0), theme::DANGER);
    assert_eq!(threshold_color(60.0, 50.0), theme::WARNING);
    assert_eq!(threshold_color(96.0, 97.0), theme::SUCCESS);
    assert_eq!(threshold_color(97.0, 97.0), theme::DANGER);
}
