#![allow(
    clippy::assert_is_empty,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use std::str::FromStr;

use crate::{
    bots::{
        actions::{
            AlertCallbackAction, DockerCallbackAction, ProcessCallbackAction,
            SystemResourcesCallbackAction, SystemdCallbackAction,
        },
        mutes::MuteTarget,
    },
    process_tracker::ProcessSignal,
    system_resources::{RefreshMask, Thresholds},
    systemd::ServiceAction,
};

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
// ProcessCallbackAction
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn process_actions_encode_exactly() {
    assert_eq!(
        ProcessCallbackAction::Track { pid: 1234 }.encode(),
        "track:1234"
    );
    assert_eq!(
        ProcessCallbackAction::Untrack { pid: 1234 }.encode(),
        "untrack:1234"
    );
    assert_eq!(
        ProcessCallbackAction::KillTree { pid: 1234 }.encode(),
        "killtree:1234"
    );
    assert_eq!(
        ProcessCallbackAction::Signal {
            pid: 1234,
            signal: sig("kill")
        }
        .encode(),
        "signal:1234:kill"
    );
}

#[test]
fn process_actions_round_trip() {
    for pid in [0_u32, 1, 1234, u32::MAX] {
        let actions = [
            ProcessCallbackAction::Track { pid },
            ProcessCallbackAction::Untrack { pid },
            ProcessCallbackAction::KillTree { pid },
            ProcessCallbackAction::Signal {
                pid,
                signal: sig("kill"),
            },
        ];
        for action in actions {
            let encoded = action.encode();
            assert_eq!(ProcessCallbackAction::decode(&encoded), Some(action));
        }
    }
}

#[test]
fn every_supported_signal_round_trips() {
    let signals = ProcessSignal::get_supported_signals();
    assert!(!signals.is_empty());
    for signal in signals {
        let action = ProcessCallbackAction::Signal { pid: 42, signal };
        let encoded = action.encode();
        assert_eq!(ProcessCallbackAction::decode(&encoded), Some(action));
    }
}

#[test]
fn process_decode_rejects_bad_input() {
    for bad in [
        "",
        "track",
        "track:",
        "track:abc",
        "track:-1",
        "track:1.5",
        "track:4294967296",
        "track:1:2",
        "TRACK:1",
        " track:1",
        "track:1 ",
        "untrack",
        "killtree:",
        "signal",
        "signal:1",
        "signal:1:",
        "signal:1:KILL",
        "signal:1:nope",
        "signal:x:kill",
        "signal:1:kill:extra",
        "noop",
        "dc_stop:1",
    ] {
        assert_eq!(ProcessCallbackAction::decode(bad), None, "input {bad:?}");
    }
}

#[test]
fn process_decode_accepts_a_leading_plus_in_the_pid() {
    // Pinned: `u32::from_str` accepts "+5". Harmless, buttons never send it.
    assert_eq!(
        ProcessCallbackAction::decode("track:+5"),
        Some(ProcessCallbackAction::Track { pid: 5 })
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// SystemResourcesCallbackAction
// ─────────────────────────────────────────────────────────────────────────────

pub fn thresholds(cpu: f32, mem: f32, disk: f32, batt: f32) -> Thresholds {
    Thresholds {
        cpu_warn: cpu,
        memory_warn: mem,
        disk_warn: disk,
        battery_low: batt,
    }
}

#[test]
fn thresholds_encode_exactly() {
    let a = SystemResourcesCallbackAction::SetThresholds(thresholds(75.0, 75.0, 75.0, 25.0));
    assert_eq!(a.encode(), "sr_set_thresholds:75:75:75:25");
    let b = SystemResourcesCallbackAction::SetThresholds(thresholds(12.5, 50.0, 75.0, 10.0));
    assert_eq!(b.encode(), "sr_set_thresholds:12.5:50:75:10");
}

#[test]
fn thresholds_round_trip() {
    for t in [
        thresholds(75.0, 75.0, 75.0, 25.0),
        thresholds(12.5, 50.0, 75.25, 10.0),
        thresholds(0.0, 0.0, 0.0, 0.0),
        thresholds(100.0, 100.0, 100.0, 100.0),
    ] {
        let action = SystemResourcesCallbackAction::SetThresholds(t);
        let encoded = action.encode();
        assert_eq!(
            SystemResourcesCallbackAction::decode(&encoded),
            Some(action)
        );
    }
}

#[test]
fn default_thresholds_round_trip() {
    let action = SystemResourcesCallbackAction::SetThresholds(Thresholds::default());
    let encoded = action.encode();
    assert_eq!(
        SystemResourcesCallbackAction::decode(&encoded),
        Some(action)
    );
}

#[test]
fn thresholds_decode_accepts_out_of_range_values() {
    // no range check on the decoded numbers.
    for text in [
        "sr_set_thresholds:-5:50:50:50",
        "sr_set_thresholds:1000:50:50:50",
        "sr_set_thresholds:inf:50:50:50",
    ] {
        assert!(
            matches!(
                SystemResourcesCallbackAction::decode(text),
                Some(SystemResourcesCallbackAction::SetThresholds(_))
            ),
            "input {text:?}"
        );
    }
    match SystemResourcesCallbackAction::decode("sr_set_thresholds:nan:50:50:50") {
        Some(SystemResourcesCallbackAction::SetThresholds(t)) => assert!(t.cpu_warn.is_nan()),
        other => panic!("unexpected: {other:?}"),
    }
}

#[test]
fn refresh_mask_cpu_and_memory_only_encodes_exactly() {
    let m = RefreshMask {
        cpu: true,
        memory: true,
        disks: false,
        networks: false,
        temperatures: false,
        gpus: false,
    };
    assert_eq!(
        SystemResourcesCallbackAction::SetRefreshMask(m).encode(),
        "sr_set_refresh_mask:1:1:0:0:0:0"
    );
}

#[test]
fn every_refresh_mask_combination_round_trips() {
    for bits in 0_u8..64 {
        let encoded = SystemResourcesCallbackAction::SetRefreshMask(mask_from_bits(bits)).encode();
        assert_eq!(
            SystemResourcesCallbackAction::decode(&encoded),
            Some(SystemResourcesCallbackAction::SetRefreshMask(
                mask_from_bits(bits)
            )),
            "bits {bits:#08b}"
        );
    }
}

#[test]
fn default_refresh_mask_round_trips() {
    let action = SystemResourcesCallbackAction::SetRefreshMask(RefreshMask::default());
    let encoded = action.encode();
    assert_eq!(
        SystemResourcesCallbackAction::decode(&encoded),
        Some(action)
    );
}

#[test]
fn refresh_mask_decode_treats_anything_but_zero_as_on() {
    // Pinned: `*flag != "0"`, so "", "2", "false" and "x" all mean on.
    for on in ["1", "2", "", "false", "x"] {
        let text = format!("sr_set_refresh_mask:{on}:0:0:0:0:0");
        match SystemResourcesCallbackAction::decode(&text) {
            Some(SystemResourcesCallbackAction::SetRefreshMask(m)) => {
                assert!(m.cpu, "flag {on:?} should read as on");
                assert!(!m.memory);
            }
            other => panic!("unexpected for {on:?}: {other:?}"),
        }
    }
}

#[test]
fn refresh_mask_decode_with_a_seventh_flag_folds_it_into_the_last() {
    // Pinned: `splitn(7)` leaves "1:0" in the last slot, which is not "0".
    match SystemResourcesCallbackAction::decode("sr_set_refresh_mask:0:0:0:0:0:0:1") {
        Some(SystemResourcesCallbackAction::SetRefreshMask(m)) => assert!(m.gpus),
        other => panic!("unexpected: {other:?}"),
    }
}

#[test]
fn system_resources_decode_rejects_bad_input() {
    for bad in [
        "",
        "sr_set_thresholds",
        "sr_set_thresholds:1:2:3",
        "sr_set_thresholds:1:2:3:4:5",
        "sr_set_thresholds:a:2:3:4",
        "sr_set_thresholds::2:3:4",
        "SR_SET_THRESHOLDS:1:2:3:4",
        "sr_set_refresh_mask",
        "sr_set_refresh_mask:1:1:1:1:1",
        "sr_other:1:2:3:4",
        "noop",
    ] {
        assert!(
            SystemResourcesCallbackAction::decode(bad).is_none(),
            "input {bad:?}"
        );
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// SystemdCallbackAction
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn systemd_action_encodes_exactly() {
    let a = SystemdCallbackAction::Control {
        unit_name: "nginx.service".to_string(),
        action: ServiceAction::Restart,
    };
    assert_eq!(a.encode(), "sd_control:nginx.service:restart");
}

#[test]
fn systemd_actions_round_trip_for_every_service_action() {
    for action in service_actions() {
        let a = SystemdCallbackAction::Control {
            unit_name: "nginx.service".to_string(),
            action,
        };
        let encoded = a.encode();
        assert_eq!(SystemdCallbackAction::decode(&encoded), Some(a));
    }
}

#[test]
fn systemd_round_trips_templated_and_escaped_unit_names() {
    for name in [
        "getty@tty1.service",
        r"dev-disk-by\x2duuid-abcd.device",
        "user@1000.service",
        "a-b_c.timer",
    ] {
        let a = SystemdCallbackAction::Control {
            unit_name: name.to_string(),
            action: ServiceAction::Start,
        };
        let encoded = a.encode();
        assert_eq!(SystemdCallbackAction::decode(&encoded), Some(a), "{name}");
    }
}

#[test]
fn systemd_decode_rejects_bad_input() {
    for bad in [
        "",
        "sd_control",
        "sd_control:nginx.service",
        "sd_control:nginx.service:explode",
        "SD_CONTROL:nginx.service:restart",
        "sd_other:nginx.service:restart",
        "noop",
    ] {
        assert_eq!(SystemdCallbackAction::decode(bad), None, "input {bad:?}");
    }
}

#[test]
fn systemd_decode_accepts_an_empty_unit_name() {
    // Pinned: no check on the unit name.
    assert_eq!(
        SystemdCallbackAction::decode("sd_control::restart"),
        Some(SystemdCallbackAction::Control {
            unit_name: String::new(),
            action: ServiceAction::Restart,
        })
    );
}

#[test]
fn systemd_unit_name_with_a_colon_round_trips() {
    let a = SystemdCallbackAction::Control {
        unit_name: "a:b.service".to_string(),
        action: ServiceAction::Restart,
    };
    assert_eq!(SystemdCallbackAction::decode(&a.encode()), Some(a));
}

#[test]
fn systemd_long_unit_name_round_trips_by_reference() {
    let a = SystemdCallbackAction::Control {
        unit_name: format!("{}.device", "x".repeat(80)),
        action: ServiceAction::Restart,
    };
    let encoded = a.encode();
    assert!(encoded.len() <= 64, "{encoded}");
    assert_eq!(SystemdCallbackAction::decode(&encoded), Some(a));
}

#[test]
fn systemd_decode_rejects_an_unknown_reference() {
    assert_eq!(
        SystemdCallbackAction::decode("sd_control:#999999:restart"),
        None
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// DockerCallbackAction
// ─────────────────────────────────────────────────────────────────────────────

pub fn docker_actions(id: &str) -> [DockerCallbackAction; 6] {
    let id = id.to_string();
    [
        DockerCallbackAction::Stop { id: id.clone() },
        DockerCallbackAction::Start { id: id.clone() },
        DockerCallbackAction::Kill { id: id.clone() },
        DockerCallbackAction::Restart { id: id.clone() },
        DockerCallbackAction::Pause { id: id.clone() },
        DockerCallbackAction::Unpause { id },
    ]
}

#[test]
fn docker_actions_encode_exactly() {
    let encoded: Vec<String> = docker_actions("abc123")
        .iter()
        .map(DockerCallbackAction::encode)
        .collect();
    assert_eq!(
        encoded,
        vec![
            "dc_stop:abc123",
            "dc_start:abc123",
            "dc_kill:abc123",
            "dc_restart:abc123",
            "dc_pause:abc123",
            "dc_unpause:abc123",
        ]
    );
}

#[test]
fn docker_actions_round_trip() {
    for id in ["abc123def456", "x", "with:colon", "UPPER", ""] {
        for action in docker_actions(id) {
            let encoded = action.encode();
            assert_eq!(
                DockerCallbackAction::decode(&encoded),
                Some(action),
                "{id:?}"
            );
        }
    }
}

#[test]
fn docker_decode_rejects_bad_input() {
    for bad in [
        "",
        "dc_stop",
        "dc_explode:abc",
        "DC_STOP:abc",
        "stop:abc",
        "noop",
        "track:1",
    ] {
        assert_eq!(DockerCallbackAction::decode(bad), None, "input {bad:?}");
    }
}

#[test]
fn docker_decode_accepts_an_empty_id() {
    // Pinned: "dc_stop:" decodes to `Stop { id: "" }` (the handler then asks
    // Docker to stop the container named "").
    assert_eq!(
        DockerCallbackAction::decode("dc_stop:"),
        Some(DockerCallbackAction::Stop { id: String::new() })
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// Slack-relevant unit names
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn systemd_control_roundtrips_unit_name_with_at_sign() {
    let a = SystemdCallbackAction::Control {
        unit_name: "getty@tty1.service".into(),
        action: ServiceAction::Restart,
    };
    assert_eq!(SystemdCallbackAction::decode(&a.encode()), Some(a));
}

// ─────────────────────────────────────────────────────────────────────────────
// AlertCallbackAction
// ─────────────────────────────────────────────────────────────────────────────

fn mute_targets(name: &str) -> [MuteTarget; 3] {
    [
        MuteTarget::Disk(name.into()),
        MuteTarget::Unit(name.into()),
        MuteTarget::Container(name.into()),
    ]
}

#[test]
fn alert_actions_encode_exactly() {
    let cases = [
        (
            AlertCallbackAction::Kill {
                pid: 4121,
                start_time: 1_766_570_000,
                name: "ffmpeg".into(),
            },
            "al_kill:4121:1766570000:ffmpeg",
        ),
        (
            AlertCallbackAction::KillConfirmed {
                pid: 4121,
                start_time: 1_766_570_000,
            },
            "al_killok:4121:1766570000",
        ),
        (AlertCallbackAction::Cancel, "al_cancel"),
        (AlertCallbackAction::Mute(MuteTarget::Cpu), "al_mute:cpu"),
        (
            AlertCallbackAction::Mute(MuteTarget::Disk("/data".into())),
            "al_mute:disk:/data",
        ),
        (
            AlertCallbackAction::Unmute(MuteTarget::Unit("nginx.service".into())),
            "al_unmute:unit:nginx.service",
        ),
    ];
    for (action, text) in cases {
        assert_eq!(action.encode(), text);
        assert_eq!(AlertCallbackAction::decode(text), Some(action));
    }
}

#[test]
fn every_mute_target_round_trips() {
    let mut targets = vec![MuteTarget::Cpu, MuteTarget::Memory, MuteTarget::Battery];
    targets.extend(mute_targets("C:\\"));
    targets.extend(mute_targets("web"));
    for target in targets {
        for action in [
            AlertCallbackAction::Mute(target.clone()),
            AlertCallbackAction::Unmute(target),
        ] {
            assert_eq!(AlertCallbackAction::decode(&action.encode()), Some(action));
        }
    }
}

#[test]
fn long_alert_targets_fit_and_round_trip() {
    for target in mute_targets(&"long-alert-target".repeat(12)) {
        for action in [
            AlertCallbackAction::Mute(target.clone()),
            AlertCallbackAction::Unmute(target),
        ] {
            let encoded = action.encode();
            assert!(encoded.len() <= 64, "{encoded}");
            assert_eq!(AlertCallbackAction::decode(&encoded), Some(action));
        }
    }
}

#[test]
fn a_long_kill_name_is_cut_to_fit() {
    let encoded = AlertCallbackAction::Kill {
        pid: u32::MAX,
        start_time: u64::MAX,
        name: "é".repeat(200),
    }
    .encode();

    assert!(encoded.len() <= 64, "{encoded}");
    match AlertCallbackAction::decode(&encoded) {
        Some(AlertCallbackAction::Kill {
            pid,
            start_time,
            name,
        }) => {
            assert_eq!((pid, start_time), (u32::MAX, u64::MAX));
            assert!(name.starts_with('é'), "{name}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_process_name_may_contain_colons() {
    let action = AlertCallbackAction::Kill {
        pid: 1,
        start_time: 2,
        name: "kworker/0:1".into(),
    };
    assert_eq!(AlertCallbackAction::decode(&action.encode()), Some(action));
}

#[test]
fn bad_alert_actions_are_refused() {
    for bad in [
        "al_kill:x:1:a",
        "al_kill:1",
        "al_kill:1:2",
        "al_killok:1",
        "al_killok:1:2:3",
        "al_mute:",
        "al_mute:nope",
        "al_mute:disk",
        "al_mute:disk:",
        "al_mute:cpu:x",
        "al_mute:unit:#99999999",
        "al_nope",
        "",
    ] {
        assert_eq!(AlertCallbackAction::decode(bad), None, "input {bad:?}");
    }
}

#[test]
fn a_long_name_reference_from_before_a_restart_is_refused() {
    // A counter would start again at 0 and hand an old button someone else's name.
    let long = "stale-reference".repeat(10);
    let _ = AlertCallbackAction::Mute(MuteTarget::Unit(long)).encode();

    for n in 0..5 {
        let old = format!("sd_control:#{n}:restart");
        assert_eq!(SystemdCallbackAction::decode(&old), None, "{old}");
        assert_eq!(
            AlertCallbackAction::decode(&format!("al_mute:unit:#{n}")),
            None
        );
    }
}
