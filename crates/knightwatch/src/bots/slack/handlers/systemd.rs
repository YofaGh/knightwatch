use slack_morphism::prelude::*;

use super::{failed_text, reply, reply_blocks, require_user};
use crate::{
    bots::actions::SystemdCallbackAction,
    bots::slack::{
        blocks::{section, text_with_list, unit_control_actions},
        display::SlackDisplay,
        utils::escape_mrkdwn,
    },
    systemd,
};

pub async fn handle_systemd_overview() -> SlackMessageContent {
    reply(&systemd::get_snapshot().await.map_or_else(
        || "⚠️ No systemd snapshot available.".to_string(),
        |snap| SlackDisplay(&snap).to_string(),
    ))
}

pub async fn handle_systemd_failed() -> SlackMessageContent {
    let units = systemd::get_failed_units().await;
    if units.is_empty() {
        return reply("✅ *No failed units*");
    }
    let header = format!("🔴 *Failed Units* ({})", units.len());
    let items: Vec<String> = units.iter().map(|u| SlackDisplay(u).to_string()).collect();
    reply_blocks(&header, text_with_list(&header, &items))
}

pub async fn handle_systemd_unit_lookup(unit_name: String) -> SlackMessageContent {
    systemd::get_unit(unit_name.clone()).await.map_or_else(
        || {
            reply(&format!(
                "❓ Unit `{}` not found.",
                escape_mrkdwn(&unit_name)
            ))
        },
        |u| {
            let mut blocks = vec![section(&SlackDisplay(&u).to_string())];
            blocks.extend(unit_control_actions(&unit_name));
            reply_blocks(&unit_name, blocks)
        },
    )
}

pub async fn handle_systemd_action(
    user_id: &SlackUserId,
    action: SystemdCallbackAction,
) -> SlackMessageContent {
    let user = match require_user(user_id) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let SystemdCallbackAction::Control { unit_name, action } = action;
    let action_str = escape_mrkdwn(action.as_str());
    let unit_str = escape_mrkdwn(&unit_name);
    reply(
        &match systemd::control_unit(user, unit_name, action).await {
            Ok(()) => format!("✅ `{unit_str}` — `{action_str}` sent."),
            Err(e) => failed_text(&e),
        },
    )
}
