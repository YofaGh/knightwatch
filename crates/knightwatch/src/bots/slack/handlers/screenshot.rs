use std::sync::Arc;

use slack_morphism::{errors::SlackClientError, prelude::*};

use super::{Ctx, dm_channel, reply};
use crate::{bots::slack::models::SlackState, prelude::*};

/// Replies at once and uploads in the background, so the command ack is never held past Slack's 3s.
pub fn handle_screenshot(ctx: &Ctx) -> SlackMessageContent {
    let client = ctx.client.clone();
    let token = ctx.bot_token.clone();
    let state = ctx.state.clone();
    let user = ctx.user_id.clone();
    tokio::spawn(async move {
        if let Err(err) = upload_screenshots(client, token, state, user.clone()).await {
            warn!("Slack screenshot upload for {user} failed: {err}");
        }
    });
    reply("🖼️ Taking screenshots… they will arrive in your DM with me.")
}

async fn upload_screenshots(
    client: Arc<SlackHyperClient>,
    token: SlackApiToken,
    state: SlackState,
    user: SlackUserId,
) -> std::result::Result<(), SlackClientError> {
    let channel = dm_channel(&client, &token, &state, &user).await?;
    let session = client.open_session(&token);
    let images = crate::screen_capture::get_screenshots().await;
    if images.is_empty() {
        let content = reply("🖼️ No images were provided.");
        session
            .chat_post_message(&SlackApiChatPostMessageRequest::new(channel, content))
            .await?;
        return Ok(());
    }
    for s in images {
        let upload = session
            .get_upload_url_external(&SlackApiFilesGetUploadUrlExternalRequest::new(
                format!("{}.png", s.monitor_name),
                s.image.len(),
            ))
            .await?;
        session
            .files_upload_via_url(&SlackApiFilesUploadViaUrlRequest::new(
                upload.upload_url,
                s.image,
                "image/png".to_string(),
            ))
            .await?;
        session
            .files_complete_upload_external(
                &SlackApiFilesCompleteUploadExternalRequest::new(vec![
                    SlackApiFilesComplete::new(upload.file_id).with_title(format!(
                        "🖼️ {} | {}x{} | {}",
                        s.monitor_name, s.width, s.height, s.timestamp
                    )),
                ])
                .with_channel_id(channel.clone()),
            )
            .await?;
    }
    Ok(())
}
