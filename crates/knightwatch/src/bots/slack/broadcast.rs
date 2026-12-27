use slack_morphism::{errors::SlackClientError, prelude::*};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

use super::{
    blocks::{alert_actions, section, unmute_actions},
    handlers::{dm_channel, reply_blocks},
    models::SlackState,
    utils::{
        format_docker_tracker_event, format_mute_note, format_process_tracker_event,
        format_screen_capture_event, format_system_resources_event, format_systemd_event,
    },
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
    client: Arc<SlackHyperClient>,
    token: SlackApiToken,
    state: SlackState,
    cancel: CancellationToken,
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
        let message = tokio::select! {
            () = cancel.cancelled() => {
                info!("Slack notifier cancelled");
                return;
            }
            event = recv_or_pending(&mut screen_capture_rx, "slack: screen capture") => {
                Some((format_screen_capture_event(&event), Vec::new()))
            }
            event = recv_or_pending(&mut process_tracker_rx, "slack: process tracker") => {
                Some((format_process_tracker_event(&event), Vec::new()))
            }
            event = recv_or_pending(&mut system_resources_rx, "slack: system resources") => {
                format_system_resources_event(&event)
                    .zip(to_send(&event, allowed).map(|b| alert_actions(&b)))
            }
            event = recv_or_pending(&mut systemd_rx, "slack: systemd") => {
                format_systemd_event(&event)
                    .zip(to_send(&event, allowed).map(|b| alert_actions(&b)))
            }
            event = recv_or_pending(&mut docker_tracker_rx, "slack: docker tracker") => {
                to_send(&event, allowed)
                    .map(|b| (format_docker_tracker_event(&event), alert_actions(&b)))
            }
            note = recv_or_pending(&mut mute_notes, "slack: mutes") => {
                let buttons = if note.muted {
                    unmute_actions(&note.target)
                } else {
                    Vec::new()
                };
                Some((format_mute_note(&note), buttons))
            }
        };
        if let Some((message, buttons)) = message {
            broadcast(&client, &token, &state, &message, buttons).await;
        }
    }
}

/// Codes meaning the user or DM is gone for good; anything else is treated as transient.
pub fn is_dead_recipient(err: &SlackClientError) -> bool {
    matches!(err, SlackClientError::ApiError(e)
        if matches!(e.code.as_str(), "user_not_found" | "account_inactive" | "channel_not_found"))
}

async fn broadcast(
    client: &SlackHyperClient,
    token: &SlackApiToken,
    state: &SlackState,
    message: &str,
    buttons: Vec<SlackBlock>,
) {
    let mut blocks = vec![section(message)];
    blocks.extend(buttons);
    let content = reply_blocks(message, blocks);
    for user in state.recipients() {
        let result = async {
            let channel = dm_channel(client, token, state, &user).await?;
            client
                .open_session(token)
                .chat_post_message(&SlackApiChatPostMessageRequest::new(
                    channel,
                    content.clone(),
                ))
                .await
        }
        .await;
        match result {
            Ok(_) => {}
            Err(err) if is_dead_recipient(&err) => {
                warn!("Dropping Slack recipient {user}: {err}");
                state.remove_recipient(&user);
            }
            Err(err) => warn!("Failed to send event to Slack user {user}: {err}"),
        }
    }
}
