mod auth;
mod docker;
mod process;
mod screenshot;
mod settings;
mod system_resources;
mod systemd;

pub use auth::*;
pub use docker::*;
pub use process::*;
pub use screenshot::*;
pub use settings::*;
pub use system_resources::*;
pub use systemd::*;

use std::sync::Arc;
use teloxide::{
    prelude::*,
    types::{ParseMode, ReplyMarkup},
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::{
    keyboards::main_keyboard,
    models::{AuthState, ChatState, State, Subsystem},
    utils::escape_mdv2,
};
use crate::{docker_tracker::DockerSortKey, prelude::*, process_tracker::ProcessesSortKey};

pub async fn handle_start(
    bot: Bot,
    msg: Message,
    chat_state_tx: Arc<mpsc::Sender<(ChatId, AuthState)>>,
    state: State,
) -> Result<()> {
    super::broadcast::send_chat_state(
        &chat_state_tx,
        (msg.chat.id, state.get_chat_auth(msg.chat.id)),
    )
    .await;
    bot.send_message(
        msg.chat.id,
        "🤖 *Knight Watch BOT*\n\nChoose an action below:",
    )
    .parse_mode(ParseMode::MarkdownV2)
    .reply_markup(ReplyMarkup::Keyboard(main_keyboard()))
    .await?;
    Ok(())
}

pub async fn handle_help(bot: Bot, msg: Message) -> Result<()> {
    bot.send_message(
        msg.chat.id,
        "🚀 *This is a bot ran by Knight Watch:*\n\
         • Receive Screenshot of Monitors\n\
         • Get Process Info\n\
         • Get System Resources\n\
         • Monitor Systemd Units\n\
         • Stop the knight Watch",
    )
    .parse_mode(ParseMode::MarkdownV2)
    .await?;
    Ok(())
}

pub async fn handle_stop(
    bot: Bot,
    msg: Message,
    cancel_token: CancellationToken,
    state: State,
) -> Result<()> {
    if !get_config().args.enable_shutdown {
        bot.send_message(msg.chat.id, "🛑 Stopping Knight Watch is disabled.")
            .await?;
        return Ok(());
    }
    // a command, so it needs a linked chat even without `--enable-auth`
    if !state.is_authorized_to_commmand(msg.chat.id) {
        return auth::send_auth_first_message(bot, msg.chat.id).await;
    }
    bot.send_message(msg.chat.id, "🛑 Stopping Knight Watch…")
        .await?;
    cancel_token.cancel();
    Ok(())
}

pub async fn handle_plain_message(
    bot: Bot,
    msg: Message,
    chat_state_tx: Arc<mpsc::Sender<(ChatId, AuthState)>>,
    cancel_token: CancellationToken,
    state: State,
) -> Result<()> {
    let msg_clone = msg.clone();
    let Some(text) = msg_clone.text() else {
        return Ok(());
    };
    let chat_state = state.get_chat_state(msg.chat.id);
    if chat_state == ChatState::AwaitingUnitName && text != "❌ Cancel" {
        return handle_systemd_unit_lookup(bot, msg, state, text.to_string()).await;
    }
    if chat_state == ChatState::AwaitingAuthToken && text != "❌ Cancel" {
        return handle_auth_token(bot, msg, chat_state_tx, state, text.to_string()).await;
    }
    if let ChatState::AwaitingPollInterval { subsystem } = chat_state
        && text != "❌ Cancel"
    {
        return handle_poll_interval_input(bot, msg, state, subsystem, text.to_string()).await;
    }

    if dispatch_core_menu(&bot, &msg, &state, text).await? {
        return Ok(());
    }
    if dispatch_systemd_menu(&bot, &msg, &state, text).await? {
        return Ok(());
    }
    if dispatch_docker_menu(&bot, &msg, &state, text).await? {
        return Ok(());
    }
    if dispatch_polling_menu(&bot, &msg, &state, text).await? {
        return Ok(());
    }
    if dispatch_polling_pause_resume(&bot, &msg, &state, text).await? {
        return Ok(());
    }
    if dispatch_polling_interval(&bot, &msg, &state, text).await? {
        return Ok(());
    }

    match text {
        "🔑 Authenticate" => handle_auth_prompt(bot, msg, state).await?,
        "❌ Cancel" => {
            state.set_chat_state_idle(msg.chat.id);
            bot.send_message(msg.chat.id, "Cancelled")
                .reply_markup(ReplyMarkup::Keyboard(main_keyboard()))
                .await?;
        }
        "🔴 Stop" => handle_stop(bot, msg, cancel_token, state).await?,
        text => {
            bot.send_message(
                msg.chat.id,
                escape_mdv2(&format!(
                    "You said: \"{text}\"\n\nUse the buttons below or type /start."
                )),
            )
            .await?;
        }
    }
    Ok(())
}

async fn dispatch_core_menu(bot: &Bot, msg: &Message, state: &State, text: &str) -> Result<bool> {
    match text {
        "📋 Help" => {
            handle_help(bot.clone(), msg.clone()).await?;
        }
        "🖼️ Screenshot" => {
            handle_screenshot(bot.clone(), msg.clone(), state.clone()).await?;
        }
        "🖥️ System Resources" => {
            handle_system_resources(bot.clone(), msg.clone(), state.clone()).await?;
        }
        "🚨 System Alarms" => {
            handle_system_resources_alarms(bot.clone(), msg.clone(), state.clone()).await?;
        }
        "📊 Process" => {
            handle_process(bot.clone(), msg.clone(), state.clone()).await?;
        }
        "📊 Top Processes" => {
            handle_top_processes_menu(bot.clone(), msg.clone(), state.clone()).await?;
        }
        "🔥 By CPU" => {
            handle_top_processes_by(bot.clone(), msg.clone(), ProcessesSortKey::Cpu).await?;
        }
        "🧠 By Memory" => {
            handle_top_processes_by(bot.clone(), msg.clone(), ProcessesSortKey::Memory).await?;
        }
        "💾 By Disk" => {
            handle_top_processes_by(bot.clone(), msg.clone(), ProcessesSortKey::Disk).await?;
        }
        "⚙️ Settings" => {
            handle_settings_menu(bot.clone(), msg.clone(), state.clone()).await?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

async fn dispatch_systemd_menu(
    bot: &Bot,
    msg: &Message,
    state: &State,
    text: &str,
) -> Result<bool> {
    match text {
        "🔧 Systemd" => {
            handle_systemd_menu(bot.clone(), msg.clone(), state.clone()).await?;
        }
        "📋 Systemd Overview" => {
            handle_systemd_overview(bot.clone(), msg.clone()).await?;
        }
        "🔴 Failed Units" => {
            handle_systemd_failed(bot.clone(), msg.clone()).await?;
        }
        "🔍 Unit Status" => {
            handle_systemd_unit_prompt(bot.clone(), msg.clone(), state.clone()).await?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

async fn dispatch_docker_menu(bot: &Bot, msg: &Message, state: &State, text: &str) -> Result<bool> {
    match text {
        "🐳 Docker" => {
            handle_docker_menu(bot.clone(), msg.clone(), state.clone()).await?;
        }
        "📋 Docker Containers" => {
            handle_docker_list(bot.clone(), msg.clone(), state.clone()).await?;
        }
        "🔥 By CPU (Docker)" => {
            handle_docker_top(bot.clone(), msg.clone(), state.clone(), DockerSortKey::Cpu).await?;
        }
        "🧠 By Memory (Docker)" => {
            handle_docker_top(
                bot.clone(),
                msg.clone(),
                state.clone(),
                DockerSortKey::Memory,
            )
            .await?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

async fn dispatch_polling_menu(
    bot: &Bot,
    msg: &Message,
    state: &State,
    text: &str,
) -> Result<bool> {
    match text {
        "⏱️ Polling" => {
            handle_polling_menu(bot.clone(), msg.clone(), state.clone()).await?;
        }
        "⏱️ Process Tracker Polling" => {
            handle_subsystem_polling_menu(
                bot.clone(),
                msg.clone(),
                state.clone(),
                Subsystem::ProcessTracker,
            )
            .await?;
        }
        "⏱️ Screen Capture Polling" => {
            handle_subsystem_polling_menu(
                bot.clone(),
                msg.clone(),
                state.clone(),
                Subsystem::ScreenCapture,
            )
            .await?;
        }
        "⏱️ System Resources Polling" => {
            handle_subsystem_polling_menu(
                bot.clone(),
                msg.clone(),
                state.clone(),
                Subsystem::SystemResources,
            )
            .await?;
        }
        "⏱️ Systemd Polling" => {
            handle_subsystem_polling_menu(
                bot.clone(),
                msg.clone(),
                state.clone(),
                Subsystem::Systemd,
            )
            .await?;
        }
        "⏱️ Docker Tracker Polling" => {
            handle_subsystem_polling_menu(
                bot.clone(),
                msg.clone(),
                state.clone(),
                Subsystem::DockerTracker,
            )
            .await?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

async fn dispatch_polling_pause_resume(
    bot: &Bot,
    msg: &Message,
    state: &State,
    text: &str,
) -> Result<bool> {
    let Some(user) = State::get_user(msg.chat.id) else {
        bot.send_message(
            msg.chat.id,
            "❌ Could not find your user session\\. Please try /start again\\.".to_string(),
        )
        .parse_mode(ParseMode::MarkdownV2)
        .await?;
        return Ok(false);
    };
    match text {
        "⏸️ Pause Process Tracker" => {
            handle_pause_polling(
                bot.clone(),
                msg.clone(),
                state.clone(),
                Subsystem::ProcessTracker,
                user,
            )
            .await?;
        }
        "⏸️ Pause Screen Capture" => {
            handle_pause_polling(
                bot.clone(),
                msg.clone(),
                state.clone(),
                Subsystem::ScreenCapture,
                user,
            )
            .await?;
        }
        "⏸️ Pause System Resources" => {
            handle_pause_polling(
                bot.clone(),
                msg.clone(),
                state.clone(),
                Subsystem::SystemResources,
                user,
            )
            .await?;
        }
        "⏸️ Pause Systemd" => {
            handle_pause_polling(
                bot.clone(),
                msg.clone(),
                state.clone(),
                Subsystem::Systemd,
                user,
            )
            .await?;
        }
        "⏸️ Pause Docker Tracker" => {
            handle_pause_polling(
                bot.clone(),
                msg.clone(),
                state.clone(),
                Subsystem::DockerTracker,
                user,
            )
            .await?;
        }
        "▶️ Resume Process Tracker" => {
            handle_resume_polling(
                bot.clone(),
                msg.clone(),
                state.clone(),
                Subsystem::ProcessTracker,
                user,
            )
            .await?;
        }
        "▶️ Resume Screen Capture" => {
            handle_resume_polling(
                bot.clone(),
                msg.clone(),
                state.clone(),
                Subsystem::ScreenCapture,
                user,
            )
            .await?;
        }
        "▶️ Resume System Resources" => {
            handle_resume_polling(
                bot.clone(),
                msg.clone(),
                state.clone(),
                Subsystem::SystemResources,
                user,
            )
            .await?;
        }
        "▶️ Resume Systemd" => {
            handle_resume_polling(
                bot.clone(),
                msg.clone(),
                state.clone(),
                Subsystem::Systemd,
                user,
            )
            .await?;
        }
        "▶️ Resume Docker Tracker" => {
            handle_resume_polling(
                bot.clone(),
                msg.clone(),
                state.clone(),
                Subsystem::DockerTracker,
                user,
            )
            .await?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

async fn dispatch_polling_interval(
    bot: &Bot,
    msg: &Message,
    state: &State,
    text: &str,
) -> Result<bool> {
    match text {
        "🕐 Set Process Tracker Interval" => {
            handle_poll_interval_prompt(
                bot.clone(),
                msg.clone(),
                state.clone(),
                Subsystem::ProcessTracker,
            )
            .await?;
        }
        "🕐 Set Screen Capture Interval" => {
            handle_poll_interval_prompt(
                bot.clone(),
                msg.clone(),
                state.clone(),
                Subsystem::ScreenCapture,
            )
            .await?;
        }
        "🕐 Set System Resources Interval" => {
            handle_poll_interval_prompt(
                bot.clone(),
                msg.clone(),
                state.clone(),
                Subsystem::SystemResources,
            )
            .await?;
        }
        "🕐 Set Systemd Interval" => {
            handle_poll_interval_prompt(
                bot.clone(),
                msg.clone(),
                state.clone(),
                Subsystem::Systemd,
            )
            .await?;
        }
        "🕐 Set Docker Tracker Interval" => {
            handle_poll_interval_prompt(
                bot.clone(),
                msg.clone(),
                state.clone(),
                Subsystem::DockerTracker,
            )
            .await?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}
