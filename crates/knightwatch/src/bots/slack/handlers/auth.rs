use slack_morphism::prelude::SlackMessageContent;

use super::{Ctx, reply};
use crate::{config::FailedLogins, prelude::*};

/// Wrong link tokens per Slack user, so one user cannot run through the token space.
static FAILED_LINKS: std::sync::LazyLock<FailedLogins<String>> =
    std::sync::LazyLock::new(FailedLogins::default);

/// Token format is already validated by `KwCommand::parse`. The reply never echoes the token.
pub fn handle_auth(ctx: &Ctx, token: &str) -> SlackMessageContent {
    if FAILED_LINKS.is_locked(&ctx.user_id.0) {
        return reply("⛔ Too many wrong tokens. Please try again later.");
    }
    match crate::config::set_user_slack_id(token, &ctx.user_id.0) {
        Ok(Some(_)) => {
            FAILED_LINKS.clear(&ctx.user_id.0);
            info!("Slack user authenticated: {}", ctx.user_id);
            auth_reply(true)
        }
        Ok(None) => {
            FAILED_LINKS.record_failure(ctx.user_id.0.clone());
            auth_reply(false)
        }
        Err(err) => {
            error!("Failed to link Slack user {}: {err}", ctx.user_id);
            reply("⚠️ Could not save your login. Please try again later.")
        }
    }
}

pub fn auth_reply(linked: bool) -> SlackMessageContent {
    if linked {
        reply("✅ You are now *authenticated*!")
    } else {
        reply("❌ Authentication failed. Invalid token.")
    }
}
