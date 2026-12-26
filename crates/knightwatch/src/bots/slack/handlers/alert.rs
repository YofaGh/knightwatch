use slack_morphism::prelude::*;

use super::{failed_text, reply, require_user};
use crate::{
    bots::{
        actions::AlertCallbackAction, alerts::alert_kill_signal, mutes, slack::utils::escape_mrkdwn,
    },
    process_tracker,
};

pub async fn handle_alert_action(
    user_id: &SlackUserId,
    action: AlertCallbackAction,
) -> SlackMessageContent {
    let user = match require_user(user_id) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let text = match action {
        AlertCallbackAction::KillConfirmed { pid, start_time } => {
            match process_tracker::kill_same_process(user, pid, start_time, alert_kill_signal())
                .await
            {
                Ok(Some(true)) => format!("✅ Signal sent to PID `{pid}`."),
                Ok(Some(false)) => format!("⚠️ OS rejected signal for PID `{pid}`."),
                Ok(None) => "That process is already gone.".to_string(),
                Err(e) => failed_text(&e),
            }
        }
        AlertCallbackAction::Mute(target) => {
            mutes::mute(&user, target);
            "Done.".to_string()
        }
        AlertCallbackAction::Unmute(target) => {
            if mutes::unmute(&user, &target) {
                "Done.".to_string()
            } else {
                format!(
                    "{} alerts are not muted.",
                    escape_mrkdwn(&target.to_string())
                )
            }
        }
        // Telegram only: Slack asks before a kill by itself
        AlertCallbackAction::Kill { .. } | AlertCallbackAction::Cancel => {
            "❓ Unknown action.".to_string()
        }
    };
    reply(&text)
}
