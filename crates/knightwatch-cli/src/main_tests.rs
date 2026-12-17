#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing
)]

use super::*;

fn http(status: u16) -> Box<dyn Error> {
    kw_clients::HttpError {
        status,
        body: String::new(),
    }
    .into()
}

// drift D1: a locked-out login says to wait instead of a bare "HTTP 429: "
#[test]
fn a_locked_out_login_says_to_wait() {
    assert_eq!(
        login_error(http(429)).to_string(),
        "Too many failed sign-ins, try again in 15 minutes"
    );
}

// drift D8: a refused login says why, so a 401 elsewhere can mean "not signed in"
#[test]
fn a_wrong_login_says_so() {
    assert_eq!(
        login_error(http(401)).to_string(),
        "Wrong username or password"
    );
}

#[test]
fn other_login_errors_are_unchanged() {
    assert_eq!(login_error(http(500)).to_string(), "HTTP 500: ");
    assert_eq!(login_error("refused".into()).to_string(), "refused");
}

// drift D8: a command without a valid token used to print a bare "HTTP 401: "
#[test]
fn an_unauthorized_command_says_to_sign_in() {
    assert_eq!(
        command_error(http(401)).to_string(),
        "Not signed in or the session expired: run `kwctl login` and pass the token with --token or KW_TOKEN"
    );
    assert_eq!(command_error(http(403)).to_string(), "HTTP 403: ");
}

#[test]
fn update_parses_without_a_server() {
    let cli = Cli::try_parse_from(["kwctl", "update"]).unwrap();
    assert!(matches!(cli.command, Commands::Update));
}

#[test]
fn every_subcommand_tab_completes_in_interactive_mode() {
    use clap::CommandFactory;

    let missing: Vec<String> = Cli::command()
        .get_subcommands()
        .map(|sub| sub.get_name().to_string())
        .filter(|name| name != "interactive" && !interactive::SUBCOMMANDS.contains(&name.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "missing from interactive::SUBCOMMANDS: {missing:?}"
    );
}
