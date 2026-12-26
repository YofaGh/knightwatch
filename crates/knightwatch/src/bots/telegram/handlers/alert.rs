use teloxide::{prelude::*, types::ParseMode};

use super::super::{keyboards::kill_confirm_keyboard, utils::escape_mdv2};
use crate::{
    bots::{actions::AlertCallbackAction, alerts::alert_kill_signal, mutes},
    prelude::*,
    process_tracker,
};

pub async fn handle_alert_callback(
    bot: Bot,
    q: CallbackQuery,
    chat_id: ChatId,
    action: AlertCallbackAction,
    user: DisplayUser,
) -> Result<()> {
    // a kill or cancel comes from the question, which turns into the answer
    let answer = match action {
        AlertCallbackAction::Kill {
            pid,
            start_time,
            name,
        } => {
            bot.send_message(chat_id, format!("Kill {name} ({pid})?"))
                .reply_markup(kill_confirm_keyboard(pid, start_time))
                .await?;
            return Ok(());
        }
        AlertCallbackAction::Mute(target) => {
            // the announcement to everyone is the answer
            mutes::mute(&user, target);
            return Ok(());
        }
        AlertCallbackAction::Unmute(target) => {
            if !mutes::unmute(&user, &target) {
                bot.send_message(chat_id, format!("{target} alerts are not muted."))
                    .await?;
            }
            return Ok(());
        }
        AlertCallbackAction::Cancel => "Cancelled\\.".to_string(),
        AlertCallbackAction::KillConfirmed { pid, start_time } => {
            match process_tracker::kill_same_process(user, pid, start_time, alert_kill_signal())
                .await
            {
                Ok(Some(true)) => format!("✅ Signal sent to PID `{pid}`\\."),
                Ok(Some(false)) => format!("⚠️ OS rejected signal for PID `{pid}`\\."),
                Ok(None) => "That process is already gone\\.".to_string(),
                Err(e) => format!("❌ Failed: `{}`", escape_mdv2(&e.to_string())),
            }
        }
    };
    if let Some(msg) = &q.message {
        bot.edit_message_text(chat_id, msg.id(), answer)
            .parse_mode(ParseMode::MarkdownV2)
            .await?;
    }
    Ok(())
}
