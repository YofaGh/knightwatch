mod api;
mod bots;
mod config;
mod docker_tracker;
mod errors;
mod macros;
mod observability;
mod prelude;
mod process_tracker;
mod screen_capture;
mod socket;
mod sse;
mod system_resources;
mod systemd;
mod types;
mod update;
mod utils;
mod webhook;

// Returning the error from `main` would print it with `{:?}`; print the readable message instead.
#[tokio::main]
#[allow(clippy::print_stderr, clippy::exit)]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), errors::Error> {
    // set up the server's internal logging
    observability::telemetry::init_tracing()?;

    // build the config from command line arguments and the persistent config file
    let args = config::init_config()?;

    // if a subcommand was passed, run it and exit without starting the server;
    // subcommands read users.json themselves, so a broken one can't block `update`
    if let Some(action) = args.command.as_ref() {
        return config::handle_command(action).await;
    }

    // load users from the users file
    config::load_users()?;

    update::init(config::get_secrets().update_check);

    // initialize subsystems
    //
    // this only creates the channels that interfaces subscribe to;
    // the subsystems don't start producing events until `start_*` is called below
    #[cfg(feature = "screenshot")]
    screen_capture::init_screen_capture();
    process_tracker::init_process_tracker();
    system_resources::init_system_resources();
    docker_tracker::init_docker_tracker();
    #[cfg(target_os = "linux")]
    systemd::init_systemd_monitor().await;

    // token used to signal all interfaces to shut down
    let cancel_token = tokio_util::sync::CancellationToken::new();

    // pick up users.json changes (CLI edits, linked chats) without a restart
    config::spawn_users_watcher(cancel_token.clone());

    // look for a newer knightwatch at start and once a day, unless turned off
    tokio::spawn(update::run_check_loop(cancel_token.clone()));

    // initialize interfaces

    // persist subsystem events to log files
    //
    // the logs can be exported through the api or socket
    // and imported into the web dashboard for viewing
    observability::history::init_event_tracer(cancel_token.clone());

    // start the api server
    //
    // in dev mode this also launches the web dashboard (vite),
    // which is stopped when the server shuts down
    let vite = api::init_api_server(cancel_token.clone())?;

    // start the webhook dispatcher
    //
    // webhook urls come from command line arguments and the persistent config file
    webhook::init_webhook_dispatcher(cancel_token.clone(), &args.webhook_urls);

    // start the sse dispatcher
    //
    // it depends on the api server, so it is disabled whenever the api is
    sse::init_sse_dispatcher(cancel_token.clone());

    // start the telegram bot
    //
    // requires a bot token from BotFather, saved to the persistent config
    // with `config set telegram-token`
    // returns a handle used to shut the bot down, if the bot is enabled
    let tg_bot = bots::telegram::init_bot(cancel_token.clone());

    // start the slack bot
    //
    // needs a bot token and an app-level (socket mode) token, saved with
    // `config set slack-bot-token` and `config set slack-app-token`
    let slack_bot = bots::slack::init_slack_bot(cancel_token.clone());

    // initialize the socket client manager
    //
    // does nothing unless the tcp or ws server is enabled, as both share one manager
    // each server returns a handle that is awaited on shutdown
    socket::init_client_manager(cancel_token.clone());
    let tcp_socket = socket::init_tcp_server(cancel_token.clone());
    let ws_socket = socket::init_ws_server(cancel_token.clone());

    // start subsystems
    //
    // done after the interfaces are up so that no early events are missed
    #[cfg(feature = "screenshot")]
    screen_capture::start_screen_capture();
    process_tracker::start_process_tracker();
    system_resources::start_system_resources();
    docker_tracker::start_docker_tracker();
    #[cfg(target_os = "linux")]
    systemd::start_systemd_monitor();

    // block until the cancel token fires or Ctrl+C is received
    tokio::select! {
        () = cancel_token.cancelled() => {}
        _ = tokio::signal::ctrl_c() => {
            tracing::info!("Received Ctrl+C");
            cancel_token.cancel();
        }
    }
    tracing::warn!("Shutting down...");

    // stop the vite child process (only present in dev mode)
    if let Some(vite) = vite {
        vite.stop();
    }

    // shut down the telegram bot via teloxide's shutdown handle
    if let Some(bot) = tg_bot {
        bot.shutdown().await;
    }

    // close the slack socket mode connections
    if let Some(bot) = slack_bot {
        bot.shutdown().await;
    }

    // wait for the socket servers to finish shutting down
    if let Some(handle) = tcp_socket {
        let _ = handle.await;
    }
    if let Some(handle) = ws_socket {
        let _ = handle.await;
    }

    Ok(())
}
