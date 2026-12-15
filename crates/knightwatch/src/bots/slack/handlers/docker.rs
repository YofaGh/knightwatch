use slack_morphism::prelude::*;

use super::{failed_text, reply, reply_blocks, require_user};
use crate::{
    bots::actions::DockerCallbackAction,
    bots::slack::{
        blocks::{docker_container_actions, list_message, section},
        display::SlackDisplay,
        utils::escape_mrkdwn,
    },
    docker_tracker::{self, ContainerSnapshot},
};

fn container_list(header: &str, containers: &[ContainerSnapshot]) -> SlackMessageContent {
    if containers.is_empty() {
        return reply("🐳 No containers found.");
    }
    let items = containers
        .iter()
        .map(|c| {
            let mut g = vec![section(&SlackDisplay(c).to_string())];
            g.extend(docker_container_actions(&c.short_id));
            g
        })
        .collect();
    reply_blocks(header, list_message(header, items))
}

pub async fn handle_docker_list() -> SlackMessageContent {
    let containers = docker_tracker::list_containers().await;
    container_list(
        &format!("🐳 *All Containers* ({})", containers.len()),
        &containers,
    )
}

pub async fn handle_docker_top(by: docker_tracker::DockerSortKey) -> SlackMessageContent {
    let containers = docker_tracker::get_top_containers(by, 0).await;
    container_list(
        &format!("🐳 *Top Containers by {}*", escape_mrkdwn(&by.to_string())),
        &containers,
    )
}

pub async fn handle_docker_action(
    user_id: &SlackUserId,
    action: DockerCallbackAction,
) -> SlackMessageContent {
    let user = match require_user(user_id) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let (result, done) = match action {
        DockerCallbackAction::Stop { id } => (
            docker_tracker::stop_container(user, id.clone(), None).await,
            format!("✅ Stop signal sent to `{}`.", escape_mrkdwn(&id)),
        ),
        DockerCallbackAction::Start { id } => (
            docker_tracker::start_container(user, id.clone()).await,
            format!("✅ Start signal sent to `{}`.", escape_mrkdwn(&id)),
        ),
        DockerCallbackAction::Kill { id } => (
            docker_tracker::kill_container(user, id.clone(), None).await,
            format!("✅ Kill signal sent to `{}`.", escape_mrkdwn(&id)),
        ),
        DockerCallbackAction::Restart { id } => (
            docker_tracker::restart_container(user, id.clone(), None).await,
            format!("✅ Restart signal sent to `{}`.", escape_mrkdwn(&id)),
        ),
        DockerCallbackAction::Pause { id } => (
            docker_tracker::pause_container(user, id.clone()).await,
            format!("⏸️ Paused container `{}`.", escape_mrkdwn(&id)),
        ),
        DockerCallbackAction::Unpause { id } => (
            docker_tracker::unpause_container(user, id.clone()).await,
            format!("▶️ Unpaused container `{}`.", escape_mrkdwn(&id)),
        ),
    };
    reply(&result.map_or_else(|e| failed_text(&e), |()| done))
}
