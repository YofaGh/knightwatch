use teloxide::{
    prelude::*,
    types::{ParseMode, ReplyMarkup},
};

use super::{
    super::{
        keyboards::{self, subsystem_polling_keyboard},
        models::{ChatState, State, Subsystem},
        utils::escape_mdv2,
    },
    auth::send_auth_first_message,
};
use crate::{
    docker_tracker, prelude::*, process_tracker, screen_capture, system_resources, systemd,
};

pub async fn handle_settings_menu(bot: Bot, msg: Message, state: State) -> Result<()> {
    state.set_chat_state_idle(msg.chat.id);
    bot.send_message(msg.chat.id, "⚙️ *Settings*")
        .parse_mode(ParseMode::MarkdownV2)
        .reply_markup(ReplyMarkup::Keyboard(keyboards::settings_keyboard()))
        .await?;
    Ok(())
}

pub async fn handle_polling_menu(bot: Bot, msg: Message, state: State) -> Result<()> {
    if !state.is_authorized(msg.chat.id) {
        return send_auth_first_message(bot, msg.chat.id).await;
    }
    state.set_chat_state_idle(msg.chat.id);

    let subsystems = [
        Subsystem::ProcessTracker,
        Subsystem::ScreenCapture,
        Subsystem::SystemResources,
        Subsystem::Systemd,
        Subsystem::DockerTracker,
    ];
    let mut lines = Vec::with_capacity(subsystems.len());
    for s in &subsystems {
        lines.push(format!(
            "├ *{}*: `{}`",
            escape_mdv2(s.label()),
            get_poll_status(s).await,
        ));
    }
    if let Some(last) = lines.last_mut() {
        *last = last.replacen('├', "└", 1);
    }

    bot.send_message(
        msg.chat.id,
        format!("⏱️ *Polling* — choose a subsystem:\n\n{}", lines.join("\n")),
    )
    .parse_mode(ParseMode::MarkdownV2)
    .reply_markup(ReplyMarkup::Keyboard(
        keyboards::polling_subsystem_keyboard(),
    ))
    .await?;
    Ok(())
}

pub async fn handle_subsystem_polling_menu(
    bot: Bot,
    msg: Message,
    state: State,
    subsystem: Subsystem,
) -> Result<()> {
    if !state.is_authorized(msg.chat.id) {
        return send_auth_first_message(bot, msg.chat.id).await;
    }
    state.set_chat_state_idle(msg.chat.id);
    let label = subsystem.label();
    bot.send_message(
        msg.chat.id,
        format!(
            "⏱️ *{label} Polling*\n└ `{}`",
            get_poll_status(&subsystem).await,
            label = escape_mdv2(label),
        ),
    )
    .parse_mode(ParseMode::MarkdownV2)
    .reply_markup(ReplyMarkup::Keyboard(subsystem_polling_keyboard(
        &subsystem,
    )))
    .await?;
    Ok(())
}

pub async fn handle_pause_polling(
    bot: Bot,
    msg: Message,
    state: State,
    subsystem: Subsystem,
    user: DisplayUser,
) -> Result<()> {
    if !state.is_authorized_to_commmand(msg.chat.id) {
        return send_auth_first_message(bot, msg.chat.id).await;
    }
    let reply = dispatch_poll_op(&subsystem, "⏸️", "paused", |s| match s {
        Subsystem::ProcessTracker => Box::pin(process_tracker::pause_poll(user)),
        Subsystem::ScreenCapture => Box::pin(screen_capture::pause_poll(user)),
        Subsystem::SystemResources => Box::pin(system_resources::pause_poll(user)),
        Subsystem::Systemd => Box::pin(systemd::pause_poll(user)),
        Subsystem::DockerTracker => Box::pin(docker_tracker::pause_poll(user)),
    })
    .await;
    bot.send_message(msg.chat.id, reply)
        .parse_mode(ParseMode::MarkdownV2)
        .reply_markup(ReplyMarkup::Keyboard(subsystem_polling_keyboard(
            &subsystem,
        )))
        .await?;
    Ok(())
}

pub async fn handle_resume_polling(
    bot: Bot,
    msg: Message,
    state: State,
    subsystem: Subsystem,
    user: DisplayUser,
) -> Result<()> {
    if !state.is_authorized_to_commmand(msg.chat.id) {
        return send_auth_first_message(bot, msg.chat.id).await;
    }
    let reply = dispatch_poll_op(&subsystem, "▶️", "resumed", |s| match s {
        Subsystem::ProcessTracker => Box::pin(process_tracker::resume_poll(user)),
        Subsystem::ScreenCapture => Box::pin(screen_capture::resume_poll(user)),
        Subsystem::SystemResources => Box::pin(system_resources::resume_poll(user)),
        Subsystem::Systemd => Box::pin(systemd::resume_poll(user)),
        Subsystem::DockerTracker => Box::pin(docker_tracker::resume_poll(user)),
    })
    .await;
    bot.send_message(msg.chat.id, reply)
        .parse_mode(ParseMode::MarkdownV2)
        .reply_markup(ReplyMarkup::Keyboard(subsystem_polling_keyboard(
            &subsystem,
        )))
        .await?;
    Ok(())
}

/// Shared logic for pause/resume: calls the right subsystem fn, formats the reply.
async fn dispatch_poll_op<F>(subsystem: &Subsystem, icon: &str, verb: &str, op: F) -> String
where
    F: FnOnce(
        &Subsystem,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send>>,
{
    let label = escape_mdv2(subsystem.label());
    match op(subsystem).await {
        Ok(()) => format!("{icon} *{label}* polling {verb}\\."),
        Err(e) => format!("❌ Failed: `{}`", escape_mdv2(&e.to_string())),
    }
}

pub async fn handle_poll_interval_prompt(
    bot: Bot,
    msg: Message,
    state: State,
    subsystem: Subsystem,
) -> Result<()> {
    if !state.is_authorized_to_commmand(msg.chat.id) {
        return send_auth_first_message(bot, msg.chat.id).await;
    }
    let label = subsystem.label();
    state.set_chat_state(msg.chat.id, ChatState::AwaitingPollInterval { subsystem });
    bot.send_message(
        msg.chat.id,
        format!(
            "🕐 Enter the new poll interval for *{}* in seconds \\(e\\.g\\. `5`\\):",
            escape_mdv2(label)
        ),
    )
    .parse_mode(ParseMode::MarkdownV2)
    .reply_markup(ReplyMarkup::Keyboard(keyboards::cancel_keyboard()))
    .await?;
    Ok(())
}

pub async fn handle_poll_interval_input(
    bot: Bot,
    msg: Message,
    state: State,
    subsystem: Subsystem,
    input: String,
) -> Result<()> {
    state.set_chat_state_idle(msg.chat.id);
    let reply = match input.trim().parse::<u64>() {
        Ok(secs) if secs > 0 => {
            let interval = std::time::Duration::from_secs(secs);
            let label = escape_mdv2(subsystem.label());
            match State::get_user(msg.chat.id) {
                Some(user) => {
                    let result = match &subsystem {
                        Subsystem::ProcessTracker => {
                            process_tracker::set_poll_interval(user, interval).await
                        }
                        Subsystem::ScreenCapture => {
                            screen_capture::set_poll_interval(user, interval).await
                        }
                        Subsystem::SystemResources => {
                            system_resources::set_poll_interval(user, interval).await
                        }
                        Subsystem::Systemd => systemd::set_poll_interval(user, interval).await,
                        Subsystem::DockerTracker => {
                            docker_tracker::set_poll_interval(user, interval).await
                        }
                    };
                    match result {
                        Ok(()) => format!("✅ *{label}* poll interval set to `{secs}s`\\."),
                        Err(e) => format!("❌ Failed: `{}`", escape_mdv2(&e.to_string())),
                    }
                }
                None => {
                    "❌ Could not find your user session\\. Please try /start again\\.".to_string()
                }
            }
        }
        _ => "⚠️ Invalid input\\. Please enter a positive integer number of seconds\\.".to_string(),
    };
    bot.send_message(msg.chat.id, reply)
        .parse_mode(ParseMode::MarkdownV2)
        .reply_markup(ReplyMarkup::Keyboard(subsystem_polling_keyboard(
            &subsystem,
        )))
        .await?;
    Ok(())
}

/// Fetches the current poll status for a given subsystem.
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
