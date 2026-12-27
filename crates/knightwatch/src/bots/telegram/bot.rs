use teloxide::{prelude::*, types::ParseMode};

use super::{
    broadcast::event_notifier,
    handlers::{
        handle_alert_callback, handle_auth_prompt, handle_docker_callback, handle_help,
        handle_plain_message, handle_process, handle_process_callback, handle_screenshot,
        handle_start, handle_stop, handle_system_resources, handle_system_resources_alarms,
        handle_system_resources_callback, handle_systemd_callback, handle_top_processes_menu,
        send_auth_first_message,
    },
    models::{
        Command, DockerCallbackAction, ProcessCallbackAction, State, SystemResourcesCallbackAction,
        SystemdCallbackAction, TelegramBot,
    },
};
use crate::{bots::actions::AlertCallbackAction, prelude::*};

pub fn init_bot(cancel_token: tokio_util::sync::CancellationToken) -> Option<TelegramBot> {
    if !get_settings().bots.telegram {
        return None;
    }
    let Some(token) = &get_secrets().telegram_token else {
        error!("No telegram token is provided");
        return None;
    };
    if !get_settings().api.enable_auth {
        warn!(
            "Telegram bot is running with auth off: anyone who finds the bot can read its menus, \
             and /start subscribes them to every event. Use --enable-auth to require a login."
        );
    }
    let bot = Bot::new(token);
    let (sender, receiver) = tokio::sync::mpsc::channel(64);
    let sender = std::sync::Arc::new(sender);
    let state = State::new();
    let mut dispatcher = Dispatcher::builder(bot.clone(), schema())
        .dependencies(dptree::deps![cancel_token.clone(), sender, state.clone()])
        .build();
    let shutdown_token = dispatcher.shutdown_token();
    let bot_clone = bot.clone();
    let cancel_clone = cancel_token.clone();
    tokio::spawn(async move {
        loop {
            match bot_clone.get_me().await {
                Ok(_) => {
                    info!("Telegram connection established, starting dispatcher");
                    break;
                }
                Err(err) => {
                    warn!("Telegram unreachable, retrying in 10s: {err}");
                    tokio::select! {
                        () = tokio::time::sleep(tokio::time::Duration::from_secs(10)) => {}
                        () = cancel_clone.cancelled() => {
                            info!("Cancelled while waiting for Telegram");
                            return;
                        }
                    }
                }
            }
        }
        dispatcher.dispatch().await;
    });
    let users_state = state.clone();
    let users_cancel = cancel_token.clone();
    tokio::spawn(async move {
        let mut users = crate::config::subscribe_users();
        loop {
            tokio::select! {
                Ok(()) = users.changed() => {
                    let snapshot = users.borrow_and_update().clone();
                    if let Some(users) = snapshot {
                        users_state.log_out_unlinked_chats(&users);
                    }
                }
                () = users_cancel.cancelled() => break,
            }
        }
    });
    tokio::spawn(async move { event_notifier(bot, receiver, state, cancel_token).await });
    info!("Telegram Bot started");
    Some(TelegramBot { shutdown_token })
}

fn schema() -> teloxide::dispatching::UpdateHandler<Error> {
    let command_handler = teloxide::filter_command::<Command, _>()
        .branch(dptree::case![Command::Start].endpoint(handle_start))
        .branch(dptree::case![Command::Menu].endpoint(handle_start))
        .branch(dptree::case![Command::Help].endpoint(handle_help))
        .branch(dptree::case![Command::Auth].endpoint(handle_auth_prompt))
        .branch(dptree::case![Command::Screenshot].endpoint(handle_screenshot))
        .branch(dptree::case![Command::SystemSnapshot].endpoint(handle_system_resources))
        .branch(dptree::case![Command::SystemAlarms].endpoint(handle_system_resources_alarms))
        .branch(dptree::case![Command::Process].endpoint(handle_process))
        .branch(dptree::case![Command::TopProcesses].endpoint(handle_top_processes_menu))
        .branch(dptree::case![Command::StopKnightWatch].endpoint(handle_stop));

    dptree::entry()
        .branch(
            Update::filter_message()
                .branch(command_handler)
                .branch(dptree::endpoint(handle_plain_message)),
        )
        .branch(Update::filter_callback_query().endpoint(handle_callback_query))
}

// ─────────────────────────────────────────────────────────────────────────────
// Inline button callback handler
// ─────────────────────────────────────────────────────────────────────────────

async fn handle_callback_query(bot: Bot, q: CallbackQuery, state: State) -> Result<()> {
    let _ = bot.answer_callback_query(q.id.clone()).await;
    let Some(chat_id) = q.message.as_ref().map(|m| m.chat().id) else {
        return Ok(());
    };
    if !state.is_authorized_to_commmand(chat_id) {
        return send_auth_first_message(bot, chat_id).await;
    }
    let Some(user) = State::get_user(chat_id) else {
        bot.send_message(
            chat_id,
            "❌ Could not find your user session\\. Please try /start again\\.".to_string(),
        )
        .parse_mode(ParseMode::MarkdownV2)
        .await?;
        return Ok(());
    };
    let Some(data) = &q.data else { return Ok(()) };
    // the "✅ Tracking" / "🚫 Untracked" buttons only show a state
    if data == "noop" {
        return Ok(());
    }
    if let Some(action) = ProcessCallbackAction::decode(data) {
        return handle_process_callback(bot, q, chat_id, action, user).await;
    }
    if let Some(action) = SystemResourcesCallbackAction::decode(data) {
        return handle_system_resources_callback(bot, chat_id, action, user).await;
    }
    if let Some(action) = SystemdCallbackAction::decode(data) {
        return handle_systemd_callback(bot, chat_id, action, user).await;
    }
    if let Some(action) = DockerCallbackAction::decode(data) {
        return handle_docker_callback(bot, chat_id, action, user).await;
    }
    if let Some(action) = AlertCallbackAction::decode(data) {
        return handle_alert_callback(bot, q, chat_id, action, user).await;
    }
    bot.send_message(chat_id, "❓ Unknown action.").await?;
    Ok(())
}
