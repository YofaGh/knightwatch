use teloxide::{prelude::*, types::InlineKeyboardMarkup};
use tokio::sync::mpsc;

use super::{
    keyboards::{alert_keyboard, unmute_keyboard},
    models::{AuthState, State},
};
use crate::{
    bots::{
        alerts::{Allowed, to_send},
        mutes,
    },
    prelude::*,
    utils::recv_or_pending,
};

pub async fn event_notifier(
    bot: Bot,
    mut chat_state_rx: mpsc::Receiver<(ChatId, AuthState)>,
    state: State,
    cancel_token: tokio_util::sync::CancellationToken,
) {
    let mut screen_capture_rx = crate::screen_capture::subscribe_events();
    let mut process_tracker_rx = crate::process_tracker::subscribe_events();
    let mut system_resources_rx = crate::system_resources::subscribe_events();
    let mut systemd_rx = crate::systemd::subscribe_events();
    let mut docker_tracker_rx = crate::docker_tracker::subscribe_events();
    if crate::all_none!(
        screen_capture_rx,
        process_tracker_rx,
        system_resources_rx,
        systemd_rx,
        docker_tracker_rx
    ) {
        return;
    }
    let mut mute_notes = Some(mutes::subscribe_notes());
    let allowed = Allowed::from_settings();
    loop {
        tokio::select! {
            () = cancel_token.cancelled() => {
                info!("Cancelled while waiting for events");
                return;
            }
            Some((chat_id, auth_state)) = chat_state_rx.recv() => {
                state.set_chat_auth(chat_id, auth_state);
                info!("Chat id registered or authenticated: {chat_id}");
            }
            event = recv_or_pending(&mut screen_capture_rx, "telegram: screen capture") => {
                let message = super::utils::format_screen_capture_event(&event);
                broadcast_message(&bot, &state, &message, None).await;
            }
            event = recv_or_pending(&mut process_tracker_rx, "telegram: process tracker") => {
                let message = super::utils::format_process_tracker_event(&event);
                broadcast_message(&bot, &state, &message, None).await;
            }
            event = recv_or_pending(&mut system_resources_rx, "telegram: system resources") => {
                let message = super::utils::format_system_resources_event(&event);
                if let Some(msg) = message
                    && let Some(buttons) = to_send(&event, allowed)
                {
                    broadcast_message(&bot, &state, &msg, alert_keyboard(&buttons)).await;
                }
            }
            event = recv_or_pending(&mut systemd_rx, "telegram: systemd") => {
                let message = super::utils::format_systemd_event(&event);
                if let Some(msg) = message
                    && let Some(buttons) = to_send(&event, allowed)
                {
                    broadcast_message(&bot, &state, &msg, alert_keyboard(&buttons)).await;
                }
            }
            event = recv_or_pending(&mut docker_tracker_rx, "telegram: docker tracker") => {
                if let Some(buttons) = to_send(&event, allowed) {
                    let message = super::utils::format_docker_tracker_event(&event);
                    broadcast_message(&bot, &state, &message, alert_keyboard(&buttons)).await;
                }
            }
            note = recv_or_pending(&mut mute_notes, "telegram: mutes") => {
                let message = super::utils::format_mute_note(&note);
                let button = note.muted.then(|| unmute_keyboard(&note.target));
                broadcast_message(&bot, &state, &message, button).await;
            }
        }
    }
}

async fn broadcast_message(
    bot: &Bot,
    state: &State,
    message: &str,
    buttons: Option<InlineKeyboardMarkup>,
) {
    use teloxide::{ApiError, RequestError};
    let message = super::utils::fit_telegram(message);
    let mut dead = vec![];
    let chat_ids = state.get_relevant_chat_ids();
    for (i, &chat_id) in chat_ids.iter().enumerate() {
        let mut request = bot
            .send_message(chat_id, &message)
            .parse_mode(teloxide::types::ParseMode::MarkdownV2);
        if let Some(buttons) = &buttons {
            request = request.reply_markup(buttons.clone());
        }
        if let Err(err) = request.await {
            warn!("Failed to send event to chat {chat_id}: {err}");
            // drop the chat only when Telegram says it is gone, not on a network or format error
            if matches!(
                err,
                RequestError::Api(
                    ApiError::BotBlocked
                        | ApiError::ChatNotFound
                        | ApiError::GroupDeactivated
                        | ApiError::BotKicked
                        | ApiError::BotKickedFromSupergroup
                        | ApiError::BotKickedFromChannel
                        | ApiError::UserDeactivated
                )
            ) {
                dead.push(i);
            }
        }
    }
    for i in dead.into_iter().rev() {
        if let Some(chat_id) = chat_ids.get(i) {
            state.remove_chat(*chat_id);
        }
    }
}

pub async fn send_chat_state(tx: &mpsc::Sender<(ChatId, AuthState)>, value: (ChatId, AuthState)) {
    if tx.is_closed() {
        return;
    }
    if let Err(err) = tx.send(value).await {
        warn!("Chat state channel closed unexpectedly: {err}");
    }
}
