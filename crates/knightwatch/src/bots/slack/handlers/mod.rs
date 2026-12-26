mod alert;
mod auth;
mod docker;
mod process;
mod screenshot;
mod settings;
mod system_resources;
mod systemd;

#[cfg(test)]
pub use alert::handle_alert_action;
#[cfg(test)]
pub use auth::auth_reply;

use slack_morphism::{errors::SlackClientError, prelude::*};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

use super::{
    blocks::{self, SlackAction, section},
    models::{KwCommand, SlackState, linked_user},
    utils::escape_mrkdwn,
};
use crate::{config::DisplayUser, prelude::*};

pub struct Ctx {
    pub client: Arc<SlackHyperClient>,
    pub bot_token: SlackApiToken,
    pub state: SlackState,
    pub cancel: CancellationToken,
    pub user_id: SlackUserId,
}

/// Plain mrkdwn reply.
pub fn reply(text: &str) -> SlackMessageContent {
    reply_blocks(text, vec![section(text)])
}

/// Blocks reply; `fallback` is the notification/preview text.
pub fn reply_blocks(fallback: &str, blocks: Vec<SlackBlock>) -> SlackMessageContent {
    SlackMessageContent::new()
        .with_text(fallback.to_string())
        .with_blocks(blocks)
}

pub fn auth_first() -> SlackMessageContent {
    reply("🔒 Authenticate first: `/kw auth <token>`")
}

pub fn no_session() -> SlackMessageContent {
    reply("❌ Could not find your user session. Run `/kw auth <token>`.")
}

#[cfg(test)]
pub fn failed(err: &dyn std::fmt::Display) -> SlackMessageContent {
    reply(&failed_text(err))
}

fn failed_text(err: &dyn std::fmt::Display) -> String {
    format!("❌ Failed: `{}`", escape_mrkdwn(&err.to_string()))
}

/// The knightwatch user linked to this Slack user; mutating actions need one, as in Telegram.
// the Err is the reply itself and is returned once per request, so boxing buys nothing
#[allow(clippy::result_large_err)]
pub fn require_user(
    user_id: &SlackUserId,
) -> std::result::Result<DisplayUser, SlackMessageContent> {
    linked_user(user_id).ok_or_else(no_session)
}

/// Opens (or reuses) the bot's DM with the user.
pub async fn dm_channel(
    client: &SlackHyperClient,
    token: &SlackApiToken,
    state: &SlackState,
    user: &SlackUserId,
) -> std::result::Result<SlackChannelId, SlackClientError> {
    if let Some(c) = state
        .dm_channels
        .lock()
        .ok()
        .and_then(|d| d.get(user).cloned())
    {
        return Ok(c);
    }
    let resp = client
        .open_session(token)
        .conversations_open(&SlackApiConversationsOpenRequest::new().with_users(vec![user.clone()]))
        .await?;
    let id = resp.channel.id;
    if let Ok(mut d) = state.dm_channels.lock() {
        d.insert(user.clone(), id.clone());
    }
    Ok(id)
}

pub async fn handle_command(ctx: &Ctx, cmd: KwCommand) -> SlackMessageContent {
    match cmd {
        KwCommand::Menu => reply_blocks("Knight Watch menu", {
            let mut b = vec![section("🤖 *Knight Watch BOT*\n\nChoose an action below:")];
            b.extend(blocks::main_menu());
            b
        }),
        KwCommand::Help => help_with_usage(),
        KwCommand::Auth { token } => auth::handle_auth(ctx, &token),
        KwCommand::Screenshot => screenshot::handle_screenshot(ctx),
        KwCommand::Process => process::handle_process().await,
        KwCommand::TopProcesses => menu(
            "📊 *Top Processes* — sort by:",
            blocks::top_processes_menu(),
        ),
        KwCommand::TopProcessesBy(by) => process::handle_top_processes_by(by).await,
        KwCommand::SystemSnapshot => system_resources::handle_system_resources().await,
        KwCommand::SystemAlarms => system_resources::handle_system_resources_alarms().await,
        KwCommand::Systemd => menu("🔧 *Systemd* — choose an action:", blocks::systemd_menu()),
        KwCommand::SystemdOverview => systemd::handle_systemd_overview().await,
        KwCommand::SystemdFailed => systemd::handle_systemd_failed().await,
        KwCommand::Unit { name } => systemd::handle_systemd_unit_lookup(name).await,
        KwCommand::Docker => menu("🐳 *Docker* — choose an action:", blocks::docker_menu()),
        KwCommand::DockerList => docker::handle_docker_list().await,
        KwCommand::DockerTop(by) => docker::handle_docker_top(by).await,
        KwCommand::Settings => menu("⚙️ *Settings*", blocks::settings_menu()),
        KwCommand::Polling => settings::handle_polling_menu().await,
        KwCommand::SubsystemPolling(s) => settings::handle_subsystem_polling_menu(s).await,
        KwCommand::PausePolling(s) => settings::handle_pause_polling(&ctx.user_id, s).await,
        KwCommand::ResumePolling(s) => settings::handle_resume_polling(&ctx.user_id, s).await,
        KwCommand::PollInterval { subsystem, secs } => {
            settings::handle_poll_interval(&ctx.user_id, subsystem, secs).await
        }
        KwCommand::Stop => handle_stop(ctx),
    }
}

pub async fn handle_action(ctx: &Ctx, action: SlackAction) -> SlackMessageContent {
    match action {
        SlackAction::Kw(cmd) => Box::pin(handle_command(ctx, cmd)).await,
        SlackAction::Process(a) => process::handle_process_action(&ctx.user_id, a).await,
        SlackAction::SystemResources(a) => {
            system_resources::handle_system_resources_action(&ctx.user_id, a).await
        }
        SlackAction::Systemd(a) => systemd::handle_systemd_action(&ctx.user_id, a).await,
        SlackAction::Docker(a) => docker::handle_docker_action(&ctx.user_id, a).await,
        SlackAction::Alert(a) => alert::handle_alert_action(&ctx.user_id, a).await,
    }
}

const HELP: &str = "🚀 *This is a bot ran by Knight Watch:*\n\
    • Receive Screenshot of Monitors\n\
    • Get Process Info\n\
    • Get System Resources\n\
    • Monitor Systemd Units\n\
    • Stop the knight Watch\n\n";

fn menu(title: &str, buttons: Vec<SlackBlock>) -> SlackMessageContent {
    let mut b = vec![section(title)];
    b.extend(buttons);
    reply_blocks(title, b)
}

fn handle_stop(ctx: &Ctx) -> SlackMessageContent {
    if !get_settings().api.enable_shutdown {
        return reply("🛑 Stopping Knight Watch is disabled.");
    }
    // stricter than Telegram: stopping the host process always needs a linked user
    if let Err(r) = require_user(&ctx.user_id) {
        return r;
    }
    info!("Stop requested from Slack user {}", ctx.user_id);
    ctx.cancel.cancel();
    reply("🛑 Stopping Knight Watch…")
}

pub fn help_with_usage() -> SlackMessageContent {
    reply(&format!("{HELP}{}", super::models::USAGE))
}
