use super::models::{Gate, KwCommand, ParseError, gate};
use crate::{
    bots::actions::Subsystem, docker_tracker::DockerSortKey, process_tracker::ProcessesSortKey,
};

fn all_commands() -> Vec<KwCommand> {
    use KwCommand::*;
    let subsystems = [
        Subsystem::ProcessTracker,
        Subsystem::ScreenCapture,
        Subsystem::SystemResources,
        Subsystem::Systemd,
        Subsystem::DockerTracker,
    ];
    let mut v = vec![
        Menu,
        Help,
        Auth {
            token: "123456".into(),
        },
        Screenshot,
        Process,
        TopProcesses,
        TopProcessesBy(ProcessesSortKey::Cpu),
        TopProcessesBy(ProcessesSortKey::Memory),
        TopProcessesBy(ProcessesSortKey::Disk),
        SystemSnapshot,
        SystemAlarms,
        Systemd,
        SystemdOverview,
        SystemdFailed,
        Unit {
            name: "getty@tty1.service".into(),
        },
        Docker,
        DockerList,
        DockerTop(DockerSortKey::Cpu),
        DockerTop(DockerSortKey::Memory),
        Settings,
        Polling,
        Stop,
    ];
    for s in subsystems {
        v.push(SubsystemPolling(s.clone()));
        v.push(PausePolling(s.clone()));
        v.push(ResumePolling(s.clone()));
        v.push(PollInterval {
            subsystem: s,
            secs: 5,
        });
    }
    v
}

#[test]
fn empty_text_is_menu() {
    assert_eq!(KwCommand::parse(""), Ok(KwCommand::Menu));
    assert_eq!(KwCommand::parse("   "), Ok(KwCommand::Menu));
}

#[test]
fn every_command_roundtrips_through_to_text() {
    for c in all_commands() {
        assert_eq!(
            KwCommand::parse(&c.to_text()),
            Ok(c.clone()),
            "{}",
            c.to_text()
        );
    }
}

#[test]
fn auth_requires_6_to_8_digits() {
    for bad in ["auth", "auth 12345", "auth 123456789", "auth abcdef"] {
        assert!(
            matches!(KwCommand::parse(bad), Err(ParseError::Usage(_))),
            "{bad}"
        );
    }
    assert_eq!(
        KwCommand::parse("auth 123456"),
        Ok(KwCommand::Auth {
            token: "123456".into()
        })
    );
}

#[test]
fn unit_requires_name() {
    assert!(matches!(
        KwCommand::parse("unit"),
        Err(ParseError::Usage(_))
    ));
}

#[test]
fn poll_interval_rejects_non_number() {
    assert!(matches!(
        KwCommand::parse("poll-interval systemd x"),
        Err(ParseError::Usage(_))
    ));
    assert!(matches!(
        KwCommand::parse("poll-interval nope 5"),
        Err(ParseError::Usage(_))
    ));
}

#[test]
fn unknown_subcommand_is_unknown() {
    assert_eq!(
        KwCommand::parse("nope"),
        Err(ParseError::Unknown("nope".into()))
    );
}

#[test]
fn subcommand_is_case_insensitive() {
    assert_eq!(KwCommand::parse("MENU"), Ok(KwCommand::Menu));
}

#[test]
fn gate_drops_foreign_team() {
    assert_eq!(gate(false, true, true, true), Gate::Drop);
    assert_eq!(gate(false, false, false, false), Gate::Drop);
}

#[test]
fn gate_allows_auth_when_unlinked() {
    assert_eq!(gate(true, true, false, true), Gate::Allow);
}

#[test]
fn gate_blocks_unlinked_when_auth_on() {
    assert_eq!(gate(true, true, false, false), Gate::AuthFirst);
}

#[test]
fn gate_allows_linked_when_auth_on() {
    assert_eq!(gate(true, true, true, false), Gate::Allow);
}

#[test]
fn gate_allows_anyone_when_auth_off() {
    assert_eq!(gate(true, false, false, false), Gate::Allow);
}
