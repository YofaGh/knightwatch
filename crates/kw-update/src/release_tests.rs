#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use super::*;

const JSON: &str = r#"[
  {"tag_name":"knightwatch/2.1.0","draft":false,"prerelease":false},
  {"tag_name":"knightwatch-cli/2.0.9","draft":false,"prerelease":false},
  {"tag_name":"knightwatch-cli/2.0.10","draft":false,"prerelease":false},
  {"tag_name":"knightwatch-cli/2.1.0-rc1","draft":false,"prerelease":false},
  {"tag_name":"knightwatch-cli/3.0.0","draft":true,"prerelease":false},
  {"tag_name":"knightwatch-cli/2.5.0","draft":false,"prerelease":true}
]"#;

#[test]
fn picks_highest_stable_tag_of_this_crate_only() {
    assert_eq!(
        newest_tag(JSON, "knightwatch-cli").unwrap(),
        Some(("knightwatch-cli/2.0.10".to_string(), (2, 0, 10)))
    );
    assert_eq!(
        newest_tag(JSON, "knightwatch").unwrap(),
        Some(("knightwatch/2.1.0".to_string(), (2, 1, 0)))
    );
    assert_eq!(newest_tag(JSON, "knightwatch-tui").unwrap(), None);
}

#[test]
fn parse_version_wants_three_numbers() {
    assert_eq!(parse_version("2.0.10"), Some((2, 0, 10)));
    assert_eq!(parse_version("2.1.0-rc1"), None);
    assert_eq!(parse_version("2.1"), None);
    assert_eq!(parse_version("2.1.0.4"), None);
}

#[test]
fn bad_json_is_an_error() {
    assert!(newest_tag("not json", "knightwatch").is_err());
}
