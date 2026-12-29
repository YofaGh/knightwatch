#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::io;

use super::*;

#[test]
fn a_found_version_is_logged_once() {
    let mut state = State::default();
    assert_eq!(
        record(&mut state, "2.0.0", Some("2.1.0".to_string())).as_deref(),
        Some(
            "knightwatch 2.1.0 is available (you have 2.0.0). Run \"knightwatch update\" to install it. \
             To turn off this check: \"knightwatch config set update-check false\", or the dashboard's Settings page."
        )
    );
    assert_eq!(state.latest.as_deref(), Some("2.1.0"));
    assert_eq!(record(&mut state, "2.0.0", Some("2.1.0".to_string())), None);
    assert!(record(&mut state, "2.0.0", Some("2.2.0".to_string())).is_some());
    assert_eq!(record(&mut state, "2.0.0", None), None);
    assert_eq!(state.latest, None);
}

#[test]
fn a_permission_error_says_to_update_on_the_machine() {
    let e = kw_update::UpdateError::Io {
        path: "/usr/local/bin/knightwatch".into(),
        source: io::Error::from(io::ErrorKind::PermissionDenied),
    };
    assert_eq!(
        install_error_text(&e),
        "cannot write /usr/local/bin/knightwatch: run \"sudo knightwatch update\" on the machine"
    );
    assert_eq!(
        install_error_text(&kw_update::UpdateError::DevBuild),
        kw_update::UpdateError::DevBuild.to_string()
    );
}

// the container build keeps the check off whatever init is given
#[cfg(not(feature = "container"))]
#[test]
fn status_reports_the_running_version_and_the_flag() {
    init(false);
    let s = status();
    assert_eq!(s.current, env!("CARGO_PKG_VERSION"));
    assert!(!s.check_enabled);
    init(true);
    assert!(status().check_enabled);
}

#[cfg(feature = "container")]
#[test]
fn the_check_stays_off_in_a_container() {
    init(true);
    assert!(!status().check_enabled);
}

#[cfg(feature = "container")]
#[test]
fn the_toggle_refuses_in_a_container() {
    init(true);
    let e = set_enabled(true).unwrap_err();
    assert!(e.to_string().contains(IN_CONTAINER), "{e}");
    assert!(!status().check_enabled);
}

#[cfg(feature = "container")]
#[tokio::test]
async fn install_refuses_in_a_container() {
    match install().await {
        Err(InstallError::Failed(text)) => assert_eq!(text, IN_CONTAINER),
        _ => panic!("install should refuse in a container"),
    }
}
