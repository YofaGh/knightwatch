use slack_morphism::prelude::*;
use std::fmt::Write;

use super::{failed_text, reply, reply_blocks, require_user};
use crate::{
    bots::actions::SystemResourcesCallbackAction,
    bots::slack::{
        blocks::{section, system_resources_actions},
        display::SlackDisplay,
    },
    system_resources,
};

pub async fn handle_system_resources() -> SlackMessageContent {
    let mut message = system_resources::get_snapshot().await.map_or_else(
        || "*No System Snapshot found*".to_string(),
        |snap| SlackDisplay(&snap).to_string(),
    );
    let thresholds = system_resources::get_thresholds().await.map_or_else(
        || "└ `unavailable`".to_string(),
        |t| {
            format!(
                "├ CPU: `{:.1}%`\n├ Mem: `{:.1}%`\n├ Disk: `{:.1}%`\n└ Battery: `{:.1}%`",
                t.cpu_warn, t.memory_warn, t.disk_warn, t.battery_low
            )
        },
    );
    let mask = system_resources::get_refresh_mask()
        .await
        .map_or_else(|| "unavailable".to_string(), |m| m.to_string());
    let _ = write!(
        message,
        "\n\n⚠️ *Thresholds*\n{thresholds}\n🔄 *Refresh Mask*: `{mask}`"
    );
    let mut blocks = vec![section(&message)];
    blocks.extend(system_resources_actions());
    reply_blocks("🖥️ System Resources", blocks)
}

pub async fn handle_system_resources_alarms() -> SlackMessageContent {
    reply(&system_resources::get_alarms().await.map_or_else(
        || "*No Alarms Snapshot found*".to_string(),
        |snap| SlackDisplay(&snap).to_string(),
    ))
}

pub async fn handle_system_resources_action(
    user_id: &SlackUserId,
    action: SystemResourcesCallbackAction,
) -> SlackMessageContent {
    let user = match require_user(user_id) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let text = match action {
        SystemResourcesCallbackAction::SetThresholds(t) => {
            match system_resources::set_thresholds(user, t).await {
                Ok(()) => "✅ Alert thresholds updated.".to_string(),
                Err(e) => failed_text(&e),
            }
        }
        SystemResourcesCallbackAction::SetRefreshMask(m) => {
            match system_resources::set_refresh_mask(user, m).await {
                Ok(()) => "✅ Refresh mask updated.".to_string(),
                Err(e) => failed_text(&e),
            }
        }
    };
    reply(&text)
}
