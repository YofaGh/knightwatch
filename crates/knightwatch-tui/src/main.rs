mod actions;
mod app;
mod attention;
mod commands;
mod confirm;
mod connect;
mod data;
mod events;
mod help;
mod login;
mod pages;
mod pollers;
mod utils;
mod widgets;

#[cfg(test)]
mod test_fixtures;

use crossterm::{
    cursor::Show,
    event::{DisableMouseCapture, EnableMouseCapture},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui_image::picker::Picker;
use std::io;

const PACKAGE: kw_update::Package = kw_update::Package {
    crate_name: "knightwatch-tui",
    bin_name: "kwtui",
    current_version: env!("CARGO_PKG_VERSION"),
    headless: false,
    with_helper: false,
};

/// Cleanly leaves raw mode / the alternate screen. Called on the normal
/// quit path as well as the early-quit-from-connect-screen path, so both
/// restore the terminal the same way.
fn restore_terminal() -> io::Result<()> {
    disable_raw_mode()?;
    execute!(io::stdout(), LeaveAlternateScreen, DisableMouseCapture)?;
    Ok(())
}

/// `kwtui update`, in the plain terminal before raw mode starts.
#[allow(clippy::print_stdout, clippy::print_stderr, clippy::exit)]
async fn update_and_exit() -> ! {
    match kw_update::update(&PACKAGE).await {
        Ok(outcome) => {
            println!("{}", kw_update::describe(&PACKAGE, &outcome));
            std::process::exit(0)
        }
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(1)
        }
    }
}

#[allow(clippy::print_stdout)]
#[tokio::main]
async fn main() -> io::Result<()> {
    if std::env::args()
        .skip(1)
        .any(|a| a == "--version" || a == "-V")
    {
        println!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some("update") {
        update_and_exit().await;
    }

    enable_raw_mode()?;

    // Make sure a panic anywhere (main loop or a spawned task) doesn't leave
    // the user's terminal stuck in raw mode / the alternate screen.
    let original_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        let _ = disable_raw_mode();
        let _ = execute!(
            io::stdout(),
            LeaveAlternateScreen,
            DisableMouseCapture,
            Show
        );
        original_hook(panic_info);
    }));

    // Query the terminal for its graphics-protocol support and font size,
    // while we're still on the "real" screen and in raw mode so the escape-
    // sequence response can be read without waiting on Enter.
    let picker = Picker::from_query_stdio().unwrap_or_else(|_| {
        // Query failed outright (no response, unsupported terminal, etc).
        // halfblocks() skips protocol detection and forces Unicode
        // half-block rendering, which works everywhere.
        Picker::halfblocks()
    });

    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = ratatui::backend::CrosstermBackend::new(stdout);
    let mut terminal = ratatui::Terminal::new(backend)?;

    let token = std::env::var("KW_TOKEN").ok();
    let initial_url =
        std::env::var("KW_URL").unwrap_or_else(|_| "http://127.0.0.1:8083".to_string());
    let mut connect_state = connect::ConnectState::new(initial_url);

    // Pre-connect screen: shown before `App` exists (it can't exist yet —
    // building it needs `info`, which needs a live connection). This is a
    // plain synchronous poll/draw loop, not the `AppEvent`-driven one,
    // since there's nothing else to drive yet.
    let (api, info) = loop {
        terminal
            .draw(|frame| {
                let area = frame.area();
                connect_state.render(frame, area);
            })
            .inspect_err(|_| {
                let _ = restore_terminal();
            })?;

        if !crossterm::event::poll(std::time::Duration::from_millis(100))? {
            continue;
        }

        let event = crossterm::event::read()?;
        match connect_state.handle_event(&event) {
            connect::ConnectOutcome::Quit => {
                restore_terminal()?;
                return Ok(());
            }
            connect::ConnectOutcome::Submit(url) => {
                // Redraw immediately so "connecting…" shows before we
                // block this task on the request below.
                terminal
                    .draw(|frame| {
                        let area = frame.area();
                        connect_state.render(frame, area);
                    })
                    .inspect_err(|_| {
                        let _ = restore_terminal();
                    })?;

                let api = std::sync::Arc::new(kw_clients::ApiClient::new(&url, token.clone()));
                // shortcut: Ctrl+C waits for this, at most 10 s; race it with input if that annoys anyone.
                match connect::fetch_info(&api, connect::CONNECT_TIMEOUT).await {
                    Ok(info) => break (api, info),
                    Err(message) => connect_state.fail(message),
                }
            }
            connect::ConnectOutcome::None => {}
        }
    };

    let mut app = app::App::new(info, picker);
    // A token from the environment counts as signed in, unless the server demands a sign-in
    // screen first; a later 401 then leads to sign-in.
    app.authenticated = token.is_some() && !app.store.info.auth_enabled;

    // Single channel, single event enum, one receiver in the main loop. Our
    // own sender stays alive for `execute`, so the loop only ends on quit.
    let (tx, mut rx) = tokio::sync::mpsc::channel(32);
    pollers::spawn_all(
        &app.store.info,
        &app.store.controls,
        &app.wanted,
        app.top.clone(),
        app.events_query.clone(),
        api.clone(),
        tx.clone(),
    );
    actions::spawn_update_check(&tx);

    // Draw once immediately so there's something on screen before the
    // first event arrives.
    terminal.draw(|frame| app.render(frame)).inspect_err(|_| {
        let _ = restore_terminal();
    })?;

    while let Some(event) = rx.recv().await {
        for action in app.handle_app_event(event) {
            actions::execute(action, &api, &tx);
        }

        if app.dirty {
            terminal.draw(|frame| app.render(frame)).inspect_err(|_| {
                let _ = restore_terminal();
            })?;
            app.dirty = false;
        }

        if app.should_quit {
            break;
        }
    }

    restore_terminal()?;
    terminal.show_cursor()?;

    Ok(())
}
