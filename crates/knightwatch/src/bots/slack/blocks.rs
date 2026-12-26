use slack_morphism::prelude::*;

use super::{
    models::{KwCommand, subsystem_slug},
    utils::escape_mrkdwn,
};
use crate::{
    bots::{
        actions::{
            AlertCallbackAction, DockerCallbackAction, ProcessCallbackAction, Subsystem,
            SystemResourcesCallbackAction, SystemdCallbackAction,
        },
        alerts::AlertButton,
        mutes::MuteTarget,
    },
    docker_tracker::DockerSortKey,
    process_tracker::ProcessesSortKey,
    system_resources::{RefreshMask, Thresholds},
    systemd::ServiceAction,
    utils::cut,
};

const MAX_BLOCKS: usize = 50;
const MAX_ACTIONS: usize = 25;
const MAX_SECTION_CHARS: usize = 3000;

#[derive(Debug, Clone, PartialEq)]
pub enum SlackAction {
    Kw(KwCommand),
    Process(ProcessCallbackAction),
    SystemResources(SystemResourcesCallbackAction),
    Systemd(SystemdCallbackAction),
    Docker(DockerCallbackAction),
}

pub fn decode_action(action_id: &str) -> Option<SlackAction> {
    if let Some(text) = action_id.strip_prefix("kw:") {
        return KwCommand::parse(text).ok().map(SlackAction::Kw);
    }
    ProcessCallbackAction::decode(action_id)
        .map(SlackAction::Process)
        .or_else(|| {
            SystemResourcesCallbackAction::decode(action_id).map(SlackAction::SystemResources)
        })
        .or_else(|| SystemdCallbackAction::decode(action_id).map(SlackAction::Systemd))
        .or_else(|| DockerCallbackAction::decode(action_id).map(SlackAction::Docker))
}

pub fn section(text: &str) -> SlackBlock {
    let text = cut(text, MAX_SECTION_CHARS);
    SlackSectionBlock::new()
        .with_text(SlackBlockText::MarkDown(SlackBlockMarkDownText::new(text)))
        .into()
}

pub fn context(text: &str) -> SlackBlock {
    SlackContextBlock::new(vec![SlackContextBlockElement::MarkDown(
        SlackBlockMarkDownText::new(text.to_string()),
    )])
    .into()
}

pub fn button(label: &str, action_id: &str) -> SlackActionBlockElement {
    SlackActionBlockElement::Button(
        SlackBlockButtonElement::new(label.into())
            .with_action_id(SlackActionId::new(action_id.into())),
    )
}

fn kw_button(label: &str, cmd: &KwCommand) -> SlackActionBlockElement {
    button(label, &format!("kw:{}", cmd.to_text()))
}

/// A red button that asks "Are you sure?" before Slack sends the click.
fn danger(label: &str, action_id: &str, what: &str) -> SlackActionBlockElement {
    let confirm = SlackBlockConfirmItem::new(
        "Are you sure?".into(),
        SlackBlockText::MarkDown(SlackBlockMarkDownText::new(what.to_string())),
        "Yes".into(),
        "Cancel".into(),
    )
    .with_style("danger".into());
    SlackActionBlockElement::Button(
        SlackBlockButtonElement::new(label.into())
            .with_action_id(SlackActionId::new(action_id.into()))
            .with_style(SlackBlockButtonStyle::Danger)
            .with_confirm(confirm),
    )
}

/// Buttons split into actions blocks of at most 25 elements.
pub fn actions(elements: &[SlackActionBlockElement]) -> Vec<SlackBlock> {
    elements
        .chunks(MAX_ACTIONS)
        .map(|c| SlackActionsBlock::new(c.to_vec()).into())
        .collect()
}

/// Header plus whole item groups, capped at 50 blocks with a trailing "…and N more".
pub fn list_message(header: &str, items: Vec<Vec<SlackBlock>>) -> Vec<SlackBlock> {
    let mut blocks = vec![section(header)];
    let total = items.len();
    let mut shown: usize = 0;
    for group in items {
        // keep one slot free for the "…and N more" line
        if blocks.len().saturating_add(group.len()) > MAX_BLOCKS - 1 {
            break;
        }
        blocks.extend(group);
        shown = shown.saturating_add(1);
    }
    if shown < total {
        blocks.push(context(&format!(
            "…and {} more",
            total.saturating_sub(shown)
        )));
    }
    blocks
}

pub fn text_with_list(header: &str, items: &[String]) -> Vec<SlackBlock> {
    list_message(header, items.iter().map(|i| vec![section(i)]).collect())
}

// ── Menus (Telegram reply keyboards) ─────────────────────────────────────────

pub fn main_menu() -> Vec<SlackBlock> {
    let mut b = actions(&[
        kw_button("📊 Process", &KwCommand::Process),
        kw_button("📊 Top Processes", &KwCommand::TopProcesses),
        kw_button("🚨 System Alarms", &KwCommand::SystemAlarms),
        kw_button("🖥️ System Resources", &KwCommand::SystemSnapshot),
        kw_button("🔧 Systemd", &KwCommand::Systemd),
        kw_button("🐳 Docker", &KwCommand::Docker),
        kw_button("🖼️ Screenshot", &KwCommand::Screenshot),
        kw_button("⚙️ Settings", &KwCommand::Settings),
        kw_button("📋 Help", &KwCommand::Help),
        danger(
            "🔴 Stop",
            &format!("kw:{}", KwCommand::Stop.to_text()),
            "This stops Knight Watch on the host.",
        ),
    ]);
    b.push(context("🔑 Authenticate: `/kw auth <token>`"));
    b
}

pub fn top_processes_menu() -> Vec<SlackBlock> {
    actions(&[
        kw_button(
            "🔥 By CPU",
            &KwCommand::TopProcessesBy(ProcessesSortKey::Cpu),
        ),
        kw_button(
            "🧠 By Memory",
            &KwCommand::TopProcessesBy(ProcessesSortKey::Memory),
        ),
        kw_button(
            "💾 By Disk",
            &KwCommand::TopProcessesBy(ProcessesSortKey::Disk),
        ),
    ])
}

pub fn systemd_menu() -> Vec<SlackBlock> {
    let mut b = actions(&[
        kw_button("📋 Systemd Overview", &KwCommand::SystemdOverview),
        kw_button("🔴 Failed Units", &KwCommand::SystemdFailed),
    ]);
    b.push(context("🔍 Unit Status: `/kw unit <name>`"));
    b
}

pub fn docker_menu() -> Vec<SlackBlock> {
    actions(&[
        kw_button("📋 Docker Containers", &KwCommand::DockerList),
        kw_button("🔥 By CPU", &KwCommand::DockerTop(DockerSortKey::Cpu)),
        kw_button("🧠 By Memory", &KwCommand::DockerTop(DockerSortKey::Memory)),
    ])
}

pub fn settings_menu() -> Vec<SlackBlock> {
    actions(&[kw_button("⏱️ Polling", &KwCommand::Polling)])
}

const SUBSYSTEMS: [Subsystem; 5] = [
    Subsystem::ProcessTracker,
    Subsystem::ScreenCapture,
    Subsystem::SystemResources,
    Subsystem::Systemd,
    Subsystem::DockerTracker,
];

pub fn polling_menu() -> Vec<SlackBlock> {
    actions(
        &SUBSYSTEMS
            .iter()
            .map(|s| {
                kw_button(
                    &format!("⏱️ {} Polling", s.label()),
                    &KwCommand::SubsystemPolling(s.clone()),
                )
            })
            .collect::<Vec<_>>(),
    )
}

pub fn subsystem_polling_menu(subsystem: &Subsystem) -> Vec<SlackBlock> {
    let label = subsystem.label();
    let mut b = actions(&[
        kw_button(
            &format!("⏸️ Pause {label}"),
            &KwCommand::PausePolling(subsystem.clone()),
        ),
        kw_button(
            &format!("▶️ Resume {label}"),
            &KwCommand::ResumePolling(subsystem.clone()),
        ),
    ]);
    b.push(context(&format!(
        "🕐 Set {label} interval: `/kw poll-interval {} <secs>`",
        subsystem_slug(subsystem)
    )));
    b
}

// ── Inline actions (Telegram inline keyboards) ───────────────────────────────

pub fn tracked_process_actions(root_pid: u32) -> Vec<SlackBlock> {
    let mut elements = vec![
        button(
            "➖ Untrack",
            &ProcessCallbackAction::Untrack { pid: root_pid }.encode(),
        ),
        danger(
            "🌲 Kill Tree",
            &ProcessCallbackAction::KillTree { pid: root_pid }.encode(),
            &format!("Kill PID `{root_pid}` and all its children."),
        ),
    ];
    elements.extend(
        crate::process_tracker::ProcessSignal::get_supported_signals()
            .into_iter()
            .map(|signal| {
                let label = signal.to_string().to_uppercase();
                let what = format!("Send {label} to PID `{root_pid}`.");
                danger(
                    &label,
                    &ProcessCallbackAction::Signal {
                        pid: root_pid,
                        signal,
                    }
                    .encode(),
                    &what,
                )
            }),
    );
    actions(&elements)
}

pub fn top_process_actions(pid: u32) -> Vec<SlackBlock> {
    actions(&[button(
        "➕ Track",
        &ProcessCallbackAction::Track { pid }.encode(),
    )])
}

pub fn system_resources_actions() -> Vec<SlackBlock> {
    actions(&[
        button(
            "⚠️ Thresholds: Default",
            &SystemResourcesCallbackAction::SetThresholds(Thresholds::default()).encode(),
        ),
        button(
            "⚠️ Thresholds: Strict",
            &SystemResourcesCallbackAction::SetThresholds(Thresholds {
                cpu_warn: 75.0,
                memory_warn: 75.0,
                disk_warn: 75.0,
                battery_low: 25.0,
            })
            .encode(),
        ),
        button(
            "🔄 Mask: All On",
            &SystemResourcesCallbackAction::SetRefreshMask(RefreshMask::default()).encode(),
        ),
        button(
            "🔄 Mask: CPU+Mem Only",
            &SystemResourcesCallbackAction::SetRefreshMask(RefreshMask {
                cpu: true,
                memory: true,
                disks: false,
                networks: false,
                temperatures: false,
                gpus: false,
            })
            .encode(),
        ),
    ])
}

pub fn unit_control_actions(unit_name: &str) -> Vec<SlackBlock> {
    let id = |action| {
        SystemdCallbackAction::Control {
            unit_name: unit_name.to_string(),
            action,
        }
        .encode()
    };
    actions(&[
        button("▶️ Start", &id(ServiceAction::Start)),
        danger(
            "⏹️ Stop",
            &id(ServiceAction::Stop),
            &format!("Stop `{unit_name}`."),
        ),
        danger(
            "🔄 Restart",
            &id(ServiceAction::Restart),
            &format!("Restart `{unit_name}`."),
        ),
        button("🔃 Reload", &id(ServiceAction::Reload)),
    ])
}

pub fn docker_container_actions(id: &str) -> Vec<SlackBlock> {
    let id = id.to_string();
    actions(&[
        button(
            "▶️ Start",
            &DockerCallbackAction::Start { id: id.clone() }.encode(),
        ),
        danger(
            "⏹ Stop",
            &DockerCallbackAction::Stop { id: id.clone() }.encode(),
            &format!("Stop container `{id}`."),
        ),
        danger(
            "💀 Kill",
            &DockerCallbackAction::Kill { id: id.clone() }.encode(),
            &format!("Kill container `{id}`."),
        ),
        button(
            "🔄 Restart",
            &DockerCallbackAction::Restart { id: id.clone() }.encode(),
        ),
        button(
            "⏸️ Pause",
            &DockerCallbackAction::Pause { id: id.clone() }.encode(),
        ),
        button("▶️ Unpause", &DockerCallbackAction::Unpause { id }.encode()),
    ])
}

/// Slack asks before a kill by itself, so Kill sends the confirmed action.
#[cfg_attr(not(test), expect(dead_code, reason = "the notifiers will use it"))]
pub fn alert_actions(buttons: &[AlertButton]) -> Vec<SlackBlock> {
    let elements: Vec<_> = buttons
        .iter()
        .map(|b| match b {
            AlertButton::Kill {
                pid,
                start_time,
                name,
            } => danger(
                &AlertButton::kill_label(name, *pid),
                &AlertCallbackAction::KillConfirmed {
                    pid: *pid,
                    start_time: *start_time,
                }
                .encode(),
                &format!("Kill `{}` ({pid}).", escape_mrkdwn(&cut(name, 40))),
            ),
            AlertButton::RestartUnit(unit_name) => button(
                "🔄 Restart",
                &SystemdCallbackAction::Control {
                    unit_name: unit_name.clone(),
                    action: ServiceAction::Restart,
                }
                .encode(),
            ),
            AlertButton::RestartContainer(id) => button(
                "🔄 Restart",
                &DockerCallbackAction::Restart { id: id.clone() }.encode(),
            ),
            AlertButton::Mute(target) => button(
                "🔕 Mute 1h",
                &AlertCallbackAction::Mute(target.clone()).encode(),
            ),
        })
        .collect();
    actions(&elements)
}

#[cfg_attr(not(test), expect(dead_code, reason = "the notifiers will use it"))]
pub fn unmute_actions(target: &MuteTarget) -> Vec<SlackBlock> {
    actions(&[button(
        "🔔 Unmute",
        &AlertCallbackAction::Unmute(target.clone()).encode(),
    )])
}
