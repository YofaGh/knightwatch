use slack_morphism::{errors::SlackClientError, prelude::*};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

use super::{
    blocks::decode_action,
    broadcast::event_notifier,
    handlers::{Ctx, auth_first, dm_channel, handle_action, handle_command, reply},
    models::{Gate, KwCommand, ParseError, SlackState, USAGE, gate, linked_user},
};
use crate::prelude::*;

/// Shared by every Socket Mode callback through slack-morphism's user state.
struct Deps {
    bot_token: SlackApiToken,
    state: SlackState,
    cancel: CancellationToken,
}

pub struct SlackBot {
    listener: Arc<SlackClientSocketModeListener<SlackClientHyperHttpsConnector>>,
}

impl SlackBot {
    pub async fn shutdown(&self) {
        self.listener.shutdown().await;
    }
}

pub fn init_slack_bot(cancel: CancellationToken) -> Option<SlackBot> {
    let config = get_config();
    if !config.args.slack {
        return None;
    }
    let (Some(bot_token), Some(app_token)) = (
        config.persistent.slack_bot_token.clone(),
        config.persistent.slack_app_token.clone(),
    ) else {
        error!("No slack bot/app token is provided");
        return None;
    };
    // slack-morphism enables rustls' ring backend and reqwest enables aws-lc-rs,
    // so rustls cannot pick a default on its own; Err only means one is already set
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let connector = match SlackClientHyperConnector::new() {
        Ok(c) => c,
        Err(err) => {
            error!("Failed to create Slack HTTP client: {err}");
            return None;
        }
    };
    let client = Arc::new(SlackClient::new(connector));
    let bot_token = SlackApiToken::new(bot_token.into());
    let app_token = SlackApiToken::new(app_token.into());
    let state = SlackState::new();

    let callbacks = SlackSocketModeListenerCallbacks::new()
        .with_command_events(on_command)
        .with_interaction_events(on_interaction);
    let env = Arc::new(
        SlackClientEventsListenerEnvironment::new(client.clone())
            .with_error_handler(|err, c, s| on_error(&*err, c, s))
            .with_user_state(Deps {
                bot_token: bot_token.clone(),
                state: state.clone(),
                cancel: cancel.clone(),
            }),
    );
    let listener = Arc::new(SlackClientSocketModeListener::new(
        &SlackClientSocketModeConfig::new(),
        env,
        callbacks,
    ));

    let listener_clone = listener.clone();
    let client_clone = client;
    let state_clone = state;
    let bot_token_clone = bot_token;
    let cancel_clone = cancel;
    tokio::spawn(async move {
        loop {
            match client_clone
                .open_session(&bot_token_clone)
                .auth_test()
                .await
            {
                Ok(resp) => {
                    let _ = state_clone.team_id.set(resp.team_id);
                    info!("Slack connection established, starting Socket Mode");
                    break;
                }
                Err(SlackClientError::ApiError(e))
                    if e.code == "invalid_auth" || e.code == "not_authed" =>
                {
                    error!(
                        "Slack rejected the bot token ({}); Slack bot disabled",
                        e.code
                    );
                    return;
                }
                Err(err) => {
                    warn!("Slack unreachable, retrying in 10s: {err}");
                    tokio::select! {
                        () = tokio::time::sleep(tokio::time::Duration::from_secs(10)) => {}
                        () = cancel_clone.cancelled() => {
                            info!("Cancelled while waiting for Slack");
                            return;
                        }
                    }
                }
            }
        }
        if let Err(err) = listener_clone.listen_for(&app_token).await {
            error!("Slack Socket Mode failed to start (check the app token): {err}");
            return;
        }
        listener_clone.start().await;
        event_notifier(client_clone, bot_token_clone, state_clone, cancel_clone).await;
    });
    info!("Slack Bot started");
    Some(SlackBot { listener })
}

async fn deps(
    states: &SlackClientEventsUserState,
) -> Option<(SlackApiToken, SlackState, CancellationToken)> {
    let guard = states.read().await;
    guard
        .get_user_state::<Deps>()
        .map(|d| (d.bot_token.clone(), d.state.clone(), d.cancel.clone()))
}

/// Commands outside the bot DM reply ephemerally so host details stay private.
fn response_type(channel: &SlackChannelId) -> SlackMessageResponseType {
    if channel.0.starts_with('D') {
        SlackMessageResponseType::InChannel
    } else {
        SlackMessageResponseType::Ephemeral
    }
}

async fn on_command(
    event: SlackCommandEvent,
    client: Arc<SlackHyperClient>,
    states: SlackClientEventsUserState,
) -> UserCallbackResult<SlackCommandEventResponse> {
    let ephemeral = |content| {
        SlackCommandEventResponse::new(content)
            .with_response_type(SlackMessageResponseType::Ephemeral)
    };
    let Some((bot_token, state, cancel)) = deps(&states).await else {
        return Ok(ephemeral(reply("❌ Knight Watch is not ready yet.")));
    };
    let text = event.text.clone().unwrap_or_default();
    let parsed = KwCommand::parse(&text);
    let is_auth = matches!(parsed, Ok(KwCommand::Auth { .. }))
        || text.trim_start().to_lowercase().starts_with("auth");
    match gate(
        state.team_ok(&event.team_id),
        state.auth_enabled,
        linked_user(&event.user_id).is_some(),
        is_auth,
    ) {
        Gate::Drop => {
            warn!("Dropped Slack command from foreign team {}", event.team_id);
            return Ok(ephemeral(reply(
                "⛔ This bot is not available in this workspace.",
            )));
        }
        Gate::AuthFirst => return Ok(ephemeral(auth_first())),
        Gate::Allow => {}
    }
    if !state.auth_enabled {
        state.add_recipient(event.user_id.clone());
    }
    let cmd = match parsed {
        Ok(cmd) => cmd,
        Err(ParseError::Usage(u)) => return Ok(ephemeral(reply(u))),
        Err(ParseError::Unknown(sub)) => {
            return Ok(ephemeral(reply(&format!(
                "❓ Unknown subcommand `{}`.\n{USAGE}",
                super::utils::escape_mrkdwn(&sub)
            ))));
        }
    };
    // auth replies are always ephemeral, wherever they are typed
    let response_type = if matches!(cmd, KwCommand::Auth { .. }) {
        SlackMessageResponseType::Ephemeral
    } else {
        response_type(&event.channel_id)
    };
    let ctx = Ctx {
        client: client.clone(),
        bot_token: bot_token.clone(),
        state: state.clone(),
        cancel,
        user_id: event.user_id.clone(),
    };
    // Socket Mode handles one message at a time per connection, so a slow handler must not
    // hold the ack: past the deadline, ack with a placeholder and deliver via response_url.
    let mut task = tokio::spawn(async move { handle_command(&ctx, cmd).await });
    let content = match tokio::time::timeout(COMMAND_ACK_DEADLINE, &mut task).await {
        Ok(Ok(content)) => content,
        Ok(Err(err)) => {
            error!("Slack command handler panicked: {err}");
            reply("❌ Command failed.")
        }
        Err(_) => {
            let user = event.user_id;
            let url = event.response_url;
            tokio::spawn(async move {
                if let Ok(content) = task.await {
                    deliver(&client, &bot_token, &state, &user, &url, content).await;
                }
            });
            reply("⏳ Working on it…")
        }
    };
    Ok(SlackCommandEventResponse::new(content).with_response_type(response_type))
}

/// Slack drops the command if it is not acked within 3s.
const COMMAND_ACK_DEADLINE: std::time::Duration = std::time::Duration::from_millis(2500);

async fn on_interaction(
    event: SlackInteractionEvent,
    client: Arc<SlackHyperClient>,
    states: SlackClientEventsUserState,
) -> UserCallbackResult<()> {
    let SlackInteractionEvent::BlockActions(event) = event else {
        return Ok(());
    };
    let (Some(user), Some(response_url)) = (event.user.clone(), event.response_url.clone()) else {
        return Ok(());
    };
    let Some((bot_token, state, cancel)) = deps(&states).await else {
        return Ok(());
    };
    match gate(
        state.team_ok(&event.team.id),
        state.auth_enabled,
        linked_user(&user.id).is_some(),
        false,
    ) {
        Gate::Drop => return Ok(()),
        Gate::AuthFirst => {
            let _ = respond(&client, &response_url, auth_first()).await;
            return Ok(());
        }
        Gate::Allow => {}
    }
    let actions = event.actions.unwrap_or_default();
    // handlers may be slow (kill tree, container restart); ack now, answer via response_url
    tokio::spawn(async move {
        let ctx = Ctx {
            client: client.clone(),
            bot_token: bot_token.clone(),
            state: state.clone(),
            cancel,
            user_id: user.id.clone(),
        };
        for a in actions {
            let content = match decode_action(&a.action_id.0) {
                Some(action) => handle_action(&ctx, action).await,
                None => reply("❓ Unknown action."),
            };
            deliver(
                &client,
                &bot_token,
                &state,
                &user.id,
                &response_url,
                content,
            )
            .await;
        }
    });
    Ok(())
}

/// Answers via `response_url`; that URL expires (30 min / 5 uses), so fall back to the user's DM.
async fn deliver(
    client: &SlackHyperClient,
    token: &SlackApiToken,
    state: &SlackState,
    user: &SlackUserId,
    url: &SlackResponseUrl,
    content: SlackMessageContent,
) {
    let Err(err) = respond(client, url, content.clone()).await else {
        return;
    };
    warn!("Slack response_url failed ({err}); sending to DM instead");
    let sent = match dm_channel(client, token, state, user).await {
        Ok(channel) => client
            .open_session(token)
            .chat_post_message(&SlackApiChatPostMessageRequest::new(channel, content))
            .await
            .map(|_| ()),
        Err(e) => Err(e),
    };
    if let Err(err) = sent {
        warn!("Failed to deliver Slack reply to {user}: {err}");
    }
}

/// Replies through the interaction's `response_url`; ephemeral outside DMs is Slack's default there.
async fn respond(
    client: &SlackHyperClient,
    url: &SlackResponseUrl,
    content: SlackMessageContent,
) -> std::result::Result<(), SlackClientError> {
    client
        .respond_to_event(
            url,
            &SlackApiPostWebhookMessageRequest::new(content).with_replace_original(false),
        )
        .await
        .map(|_| ())
}

fn on_error(
    err: &(dyn std::error::Error + Send + Sync),
    _client: Arc<SlackHyperClient>,
    _states: SlackClientEventsUserState,
) -> HttpStatusCode {
    warn!("Slack listener error: {err}");
    HttpStatusCode::OK
}
