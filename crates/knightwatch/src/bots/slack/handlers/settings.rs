use slack_morphism::prelude::*;

use super::{failed_text, reply, reply_blocks, require_user};
use crate::{
    bots::actions::Subsystem,
    bots::slack::blocks::{polling_menu, section, subsystem_polling_menu},
    docker_tracker, process_tracker, screen_capture, system_resources, systemd,
};

const SUBSYSTEMS: [Subsystem; 5] = [
    Subsystem::ProcessTracker,
    Subsystem::ScreenCapture,
    Subsystem::SystemResources,
    Subsystem::Systemd,
    Subsystem::DockerTracker,
];

async fn get_poll_status(subsystem: &Subsystem) -> String {
    match subsystem {
        Subsystem::ProcessTracker => process_tracker::get_poll_status().await,
        Subsystem::ScreenCapture => screen_capture::get_poll_status().await,
        Subsystem::SystemResources => system_resources::get_poll_status().await,
        Subsystem::Systemd => systemd::get_poll_status().await,
        Subsystem::DockerTracker => docker_tracker::get_poll_status().await,
    }
    .map_or_else(|| "unavailable".to_string(), |s| s.to_string())
}

pub async fn handle_polling_menu() -> SlackMessageContent {
    let mut lines = Vec::with_capacity(SUBSYSTEMS.len());
    for s in &SUBSYSTEMS {
        lines.push(format!("├ *{}*: `{}`", s.label(), get_poll_status(s).await));
    }
    if let Some(last) = lines.last_mut() {
        *last = last.replacen('├', "└", 1);
    }
    let mut blocks = vec![section(&format!(
        "⏱️ *Polling* — choose a subsystem:\n\n{}",
        lines.join("\n")
    ))];
    blocks.extend(polling_menu());
    reply_blocks("⏱️ Polling", blocks)
}

pub async fn handle_subsystem_polling_menu(subsystem: Subsystem) -> SlackMessageContent {
    let label = subsystem.label();
    let mut blocks = vec![section(&format!(
        "⏱️ *{label} Polling*\n└ `{}`",
        get_poll_status(&subsystem).await
    ))];
    blocks.extend(subsystem_polling_menu(&subsystem));
    reply_blocks(&format!("⏱️ {label} Polling"), blocks)
}

pub async fn handle_pause_polling(
    user_id: &SlackUserId,
    subsystem: Subsystem,
) -> SlackMessageContent {
    let user = match require_user(user_id) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let result = match subsystem {
        Subsystem::ProcessTracker => process_tracker::pause_poll(user).await,
        Subsystem::ScreenCapture => screen_capture::pause_poll(user).await,
        Subsystem::SystemResources => system_resources::pause_poll(user).await,
        Subsystem::Systemd => systemd::pause_poll(user).await,
        Subsystem::DockerTracker => docker_tracker::pause_poll(user).await,
    };
    reply(&match result {
        Ok(()) => format!("⏸️ *{}* polling paused.", subsystem.label()),
        Err(e) => failed_text(&e),
    })
}

pub async fn handle_resume_polling(
    user_id: &SlackUserId,
    subsystem: Subsystem,
) -> SlackMessageContent {
    let user = match require_user(user_id) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let result = match subsystem {
        Subsystem::ProcessTracker => process_tracker::resume_poll(user).await,
        Subsystem::ScreenCapture => screen_capture::resume_poll(user).await,
        Subsystem::SystemResources => system_resources::resume_poll(user).await,
        Subsystem::Systemd => systemd::resume_poll(user).await,
        Subsystem::DockerTracker => docker_tracker::resume_poll(user).await,
    };
    reply(&match result {
        Ok(()) => format!("▶️ *{}* polling resumed.", subsystem.label()),
        Err(e) => failed_text(&e),
    })
}

pub async fn handle_poll_interval(
    user_id: &SlackUserId,
    subsystem: Subsystem,
    secs: u64,
) -> SlackMessageContent {
    if secs == 0 {
        return reply("⚠️ Invalid input. Please enter a positive integer number of seconds.");
    }
    let user = match require_user(user_id) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let interval = std::time::Duration::from_secs(secs);
    let result = match subsystem {
        Subsystem::ProcessTracker => process_tracker::set_poll_interval(user, interval).await,
        Subsystem::ScreenCapture => screen_capture::set_poll_interval(user, interval).await,
        Subsystem::SystemResources => system_resources::set_poll_interval(user, interval).await,
        Subsystem::Systemd => systemd::set_poll_interval(user, interval).await,
        Subsystem::DockerTracker => docker_tracker::set_poll_interval(user, interval).await,
    };
    reply(&match result {
        Ok(()) => format!("✅ *{}* poll interval set to `{secs}s`.", subsystem.label()),
        Err(e) => failed_text(&e),
    })
}
