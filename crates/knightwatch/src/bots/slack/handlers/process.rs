use slack_morphism::prelude::*;

use super::{failed_text, reply, reply_blocks, require_user};
use crate::{
    bots::actions::ProcessCallbackAction,
    bots::slack::{
        blocks::{list_message, section, top_process_actions, tracked_process_actions},
        display::SlackDisplay,
    },
    process_tracker,
};

pub async fn handle_process() -> SlackMessageContent {
    let trees = process_tracker::get_all_process_trees().await;
    if trees.is_empty() {
        return reply("📊 No tracked processes found.");
    }
    let items = trees
        .iter()
        .map(|t| {
            let mut g = vec![section(&SlackDisplay(t).to_string())];
            g.extend(tracked_process_actions(t.root_pid));
            g
        })
        .collect();
    let header = format!("📊 *Tracked Processes* ({})", trees.len());
    reply_blocks(&header, list_message(&header, items))
}

pub async fn handle_top_processes_by(by: process_tracker::ProcessesSortKey) -> SlackMessageContent {
    let snapshots = process_tracker::get_top_processes(by, 0).await;
    if snapshots.is_empty() {
        return reply("No processes found.");
    }
    let items = snapshots
        .iter()
        .map(|s| {
            let mut g = vec![section(&SlackDisplay(s).to_string())];
            g.extend(top_process_actions(s.pid));
            g
        })
        .collect();
    let header = format!("📊 *Top Processes by {by}*");
    reply_blocks(&header, list_message(&header, items))
}

pub async fn handle_process_action(
    user_id: &SlackUserId,
    action: ProcessCallbackAction,
) -> SlackMessageContent {
    let user = match require_user(user_id) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let text = match action {
        ProcessCallbackAction::Track { pid } => match process_tracker::track_pid(user, pid).await {
            Ok(()) => format!("✅ Now tracking PID `{pid}`."),
            Err(e) => failed_text(&e),
        },
        ProcessCallbackAction::Untrack { pid } => {
            match process_tracker::untrack_pid(user, pid).await {
                Ok(()) => format!("✅ Untracked PID `{pid}`."),
                Err(e) => failed_text(&e),
            }
        }
        ProcessCallbackAction::KillTree { pid } => {
            match process_tracker::kill_tree(user, pid).await {
                Ok(killed) => {
                    let pids = killed
                        .iter()
                        .map(|p| format!("`{p}`"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("🌲 Kill tree sent to PID `{pid}`.\nSignalled: {pids}")
                }
                Err(e) => failed_text(&e),
            }
        }
        ProcessCallbackAction::Signal { pid, signal } => {
            match process_tracker::kill_process(user, pid, signal).await {
                Ok(true) => format!("✅ Signal sent to PID `{pid}`."),
                Ok(false) => format!("⚠️ OS rejected signal for PID `{pid}`."),
                Err(e) => failed_text(&e),
            }
        }
    };
    reply(&text)
}
