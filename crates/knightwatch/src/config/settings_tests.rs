#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::{path::Path, time::Duration};

use super::settings::{Commands, Settings, Trackers};

fn parse(text: &str) -> Settings {
    Settings::parse(text, Path::new("c.toml")).unwrap()
}

fn with_commands(commands: Commands, trackers: Trackers) -> Settings {
    Settings {
        trackers,
        commands,
        ..Settings::default()
    }
}

// ---------------------------------------------------------------------------
// Defaults and parsing
// ---------------------------------------------------------------------------

#[test]
fn empty_file_is_all_defaults() {
    assert_eq!(parse(""), Settings::default());
}

// The defaults are the old clap defaults: localhost only, auth off, commands off.
#[test]
fn defaults_match_old_flag_defaults() {
    let s = Settings::default();
    assert!(s.update_check);
    assert_eq!(s.server_address(), "127.0.0.1:8083");
    assert!(s.api.enabled && s.api.dashboard && !s.api.enable_auth && !s.api.enable_shutdown);
    assert_eq!(
        (s.api.session_idle_timeout_mins, s.api.session_ttl_hours),
        (30, 12)
    );
    assert_eq!(s.trackers.pids, Vec::<u32>::new());
    assert!(!s.trackers.system_resources && !s.trackers.top_processes);
    assert!(!s.trackers.systemd && !s.trackers.docker);
    assert_eq!(s.trackers.limit_processes, 5);
    assert!(s.trackers.screen_capture);
    assert_eq!(s.commands, Commands::default());
    assert!(!s.commands.process && !s.commands.screen && !s.commands.docker);
    assert!(!s.commands.system_resources && !s.commands.systemd);
    assert!(!s.sockets.tcp.enabled && !s.sockets.ws.enabled);
    assert_eq!(
        (s.sockets.tcp.host.as_str(), s.sockets.ws.host.as_str()),
        ("127.0.0.1", "127.0.0.1")
    );
    assert_eq!((s.sockets.tcp.port, s.sockets.ws.port), (8084, 8085));
    assert!(!s.bots.telegram && !s.bots.slack);
    assert!(!s.webhooks.enabled);
}

#[test]
fn values_in_every_section_are_read() {
    let s = parse(
        r#"
update_check = false
[api]
enabled = false
host = "0.0.0.0"
port = 9000
enable_auth = true
[trackers]
pids = [10, 2]
docker = true
limit_processes = 3
[commands]
docker = true
[bots]
slack = true
[webhooks]
enabled = true
"#,
    );
    assert!(!s.update_check);
    assert!(!s.api.enabled && s.api.enable_auth);
    assert_eq!(s.server_address(), "0.0.0.0:9000");
    assert_eq!(s.trackers.pids, vec![10, 2]);
    assert!(s.trackers.docker && s.commands.docker && s.docker_commands_active());
    assert_eq!(s.trackers.limit_processes, 3);
    assert!(s.bots.slack && s.webhooks.enabled);
}

#[test]
fn partial_tcp_table_keeps_its_defaults() {
    let s = parse("[sockets.tcp]\nenabled = true\n");
    assert!(s.sockets.tcp.enabled);
    assert_eq!(
        (s.sockets.tcp.host.as_str(), s.sockets.tcp.port),
        ("127.0.0.1", 8084)
    );
    assert_eq!(s.sockets.ws.port, 8085);
}

#[test]
fn inline_socket_tables_parse() {
    let s = parse("[sockets]\nws = { enabled = true, port = 9000 }\n");
    assert!(s.sockets.ws.enabled);
    assert_eq!(s.sockets.ws.port, 9000);
    assert_eq!(s.sockets.ws.host, "127.0.0.1");
}

#[test]
fn unknown_key_is_rejected() {
    let err = Settings::parse("[api]\nprot = 9000\n", Path::new("/x/config.toml")).unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("/x/config.toml") && msg.contains("prot"), "{msg}");
}

#[test]
fn unknown_section_is_rejected() {
    assert!(Settings::parse("[apii]\nport = 1\n", Path::new("c.toml")).is_err());
}

#[test]
fn invalid_toml_names_the_file() {
    let msg = Settings::parse("[api\n", Path::new("/x/config.toml"))
        .unwrap_err()
        .to_string();
    assert!(msg.contains("/x/config.toml"), "{msg}");
}

#[test]
fn wrong_type_is_rejected() {
    assert!(Settings::parse("[api]\nport = \"x\"\n", Path::new("c.toml")).is_err());
    assert!(Settings::parse("[api]\nport = 70000\n", Path::new("c.toml")).is_err());
}

// A headless or non-Linux build accepts the same file and treats the keys as off.
#[test]
fn feature_gated_keys_parse_on_every_build() {
    let s = parse(
        "[trackers]\nscreen_capture = false\nsystemd = true\n[commands]\nscreen = true\nsystemd = true\n",
    );
    assert_eq!(s.is_systemd_enabled(), cfg!(target_os = "linux"));
    assert_eq!(s.is_systemd_commands_allowed(), cfg!(target_os = "linux"));
    assert_eq!(s.is_screen_commands_allowed(), cfg!(feature = "screenshot"));
    assert!(s.is_blind());
}

// ---------------------------------------------------------------------------
// Session timeouts
// ---------------------------------------------------------------------------

#[test]
fn session_timeouts_default_values() {
    let (idle, ttl) = Settings::default().session_timeouts();
    assert_eq!(idle, Duration::from_mins(30));
    assert_eq!(ttl, Duration::from_hours(12));
}

#[test]
fn session_timeouts_use_the_given_values() {
    let (idle, ttl) =
        parse("[api]\nsession_idle_timeout_mins = 5\nsession_ttl_hours = 2\n").session_timeouts();
    assert_eq!(idle, Duration::from_secs(300));
    assert_eq!(ttl, Duration::from_secs(7200));
}

// 0 disables expiry by returning `Duration::MAX`. The session code only
// compares it with elapsed time, never adds it to an `Instant`, so it is safe.
#[test]
fn session_timeouts_zero_means_unlimited() {
    let (idle, ttl) =
        parse("[api]\nsession_idle_timeout_mins = 0\nsession_ttl_hours = 0\n").session_timeouts();
    assert_eq!(idle, Duration::MAX);
    assert_eq!(ttl, Duration::MAX);
}

#[test]
fn session_timeouts_zero_applies_to_each_value_separately() {
    let (idle, ttl) = parse("[api]\nsession_idle_timeout_mins = 0\n").session_timeouts();
    assert_eq!(idle, Duration::MAX);
    assert_eq!(ttl, Duration::from_hours(12));
}

// huge values saturate instead of overflowing.
#[test]
fn session_timeouts_huge_values_should_not_overflow() {
    let mut s = Settings::default();
    s.api.session_idle_timeout_mins = u64::MAX;
    s.api.session_ttl_hours = u64::MAX;
    let (idle, ttl) = s.session_timeouts();
    let hundred_years = Duration::from_hours(876_000);
    assert!(idle > hundred_years, "{idle:?}");
    assert!(ttl > hundred_years, "{ttl:?}");
}

// ---------------------------------------------------------------------------
// cfg-gated helpers
// ---------------------------------------------------------------------------

#[test]
fn blind_helper_follows_the_screenshot_feature() {
    let mut s = Settings::default();
    assert_eq!(s.is_blind(), !cfg!(feature = "screenshot"));
    s.trackers.screen_capture = false;
    assert!(s.is_blind());
}

#[test]
fn screen_commands_helper_follows_the_screenshot_feature() {
    let mut s = Settings::default();
    assert!(!s.is_screen_commands_allowed());
    s.commands.screen = true;
    assert_eq!(s.is_screen_commands_allowed(), cfg!(feature = "screenshot"));
    assert_eq!(s.screen_commands_active(), cfg!(feature = "screenshot"));
}

#[test]
fn systemd_helpers_follow_the_platform() {
    let s = Settings::default();
    assert!(!s.is_systemd_enabled());
    assert!(!s.is_systemd_commands_allowed());
    let on = with_commands(
        Commands {
            systemd: true,
            ..Commands::default()
        },
        Trackers {
            systemd: true,
            ..Trackers::default()
        },
    );
    assert_eq!(on.is_systemd_enabled(), cfg!(target_os = "linux"));
    assert_eq!(on.systemd_commands_active(), cfg!(target_os = "linux"));
}

// ---------------------------------------------------------------------------
// Command settings without their tracker
// ---------------------------------------------------------------------------

#[test]
fn a_command_without_its_tracker_is_reported() {
    let docker = with_commands(
        Commands {
            docker: true,
            ..Commands::default()
        },
        Trackers::default(),
    );
    assert_eq!(
        docker.idle_command_flags(),
        ["--allow-docker-commands has no effect without --docker"]
    );
    let resources = with_commands(
        Commands {
            system_resources: true,
            ..Commands::default()
        },
        Trackers::default(),
    );
    assert_eq!(
        resources.idle_command_flags(),
        ["--allow-system-resources-commands has no effect without --system-resources"]
    );
}

#[test]
fn a_command_with_its_tracker_is_not_reported() {
    let s = with_commands(
        Commands {
            docker: true,
            system_resources: true,
            ..Commands::default()
        },
        Trackers {
            docker: true,
            system_resources: true,
            ..Trackers::default()
        },
    );
    assert_eq!(s.idle_command_flags(), Vec::<&str>::new());
}

#[test]
fn process_commands_start_their_own_tracker_so_are_never_reported() {
    let s = with_commands(
        Commands {
            process: true,
            ..Commands::default()
        },
        Trackers::default(),
    );
    assert_eq!(s.idle_command_flags(), Vec::<&str>::new());
}

#[cfg(feature = "screenshot")]
#[test]
fn screen_commands_while_blind_are_reported() {
    let s = with_commands(
        Commands {
            screen: true,
            ..Commands::default()
        },
        Trackers {
            screen_capture: false,
            ..Trackers::default()
        },
    );
    assert_eq!(
        s.idle_command_flags(),
        ["--allow-screen-commands has no effect with --blind"]
    );
}

#[cfg(target_os = "linux")]
#[test]
fn systemd_commands_without_systemd_are_reported() {
    let without = with_commands(
        Commands {
            systemd: true,
            ..Commands::default()
        },
        Trackers::default(),
    );
    assert_eq!(
        without.idle_command_flags(),
        ["--allow-systemd-commands has no effect without --systemd"]
    );
    let with = with_commands(
        Commands {
            systemd: true,
            ..Commands::default()
        },
        Trackers {
            systemd: true,
            ..Trackers::default()
        },
    );
    assert_eq!(with.idle_command_flags(), Vec::<&str>::new());
}
