use tokio::{net::TcpListener, sync::broadcast};

use kw_types::Info;

use crate::prelude::*;

/// A zero interval makes `tokio::time::interval` panic, so reject it.
pub fn check_poll_interval(interval: std::time::Duration) -> Result<()> {
    if interval.is_zero() {
        return Err(Error::Other(
            "poll interval must be greater than zero".into(),
        ));
    }
    Ok(())
}

/// Every threshold is a percentage; NaN or anything outside 0–100 is refused.
pub fn check_thresholds(t: &kw_types::resources::Thresholds) -> Result<()> {
    let fields = [
        ("cpu_warn", t.cpu_warn),
        ("memory_warn", t.memory_warn),
        ("disk_warn", t.disk_warn),
        ("battery_low", t.battery_low),
    ];
    for (name, value) in fields {
        if !(0.0..=100.0).contains(&value) {
            return Err(Error::Other(format!(
                "{name} must be between 0 and 100, got {value}"
            )));
        }
    }
    Ok(())
}

#[cfg(debug_assertions)]
pub fn start_dev_server() -> Option<std::process::Child> {
    if std::net::TcpStream::connect("localhost:5173").is_ok() {
        return None;
    }
    info!("Starting vite server...");
    let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
    match std::process::Command::new(npm)
        .args(["run", "dev"])
        .current_dir(concat!(env!("CARGO_WORKSPACE_DIR"), "/dashboard"))
        .spawn()
    {
        Ok(child) => Some(child),
        Err(e) => {
            error!("failed to start vite dev server: {e}");
            None
        }
    }
}

pub fn get_listener(address: &str) -> Result<TcpListener> {
    let std_listener =
        std::net::TcpListener::bind(address).map_err(|err| Error::bind_address(address, &err))?;
    std_listener
        .set_nonblocking(true)
        .map_err(|err| Error::bind_address(address, &err))?;
    TcpListener::from_std(std_listener).map_err(|err| Error::bind_address(address, &err))
}

pub fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn get_local_ip() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    socket.local_addr().ok().map(|addr| addr.ip().to_string())
}

#[allow(clippy::print_stdout)]
pub fn print_local_ips(port: u16) {
    println!("API Server running at:");
    println!("  → http://localhost:{port}");
    println!("  → http://127.0.0.1:{port}");
    if let Some(ip) = get_local_ip() {
        println!("  → http://{ip}:{port}");
    } else {
        debug!("Could not determine local IP address");
    }
}

pub const fn get_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub async fn recv_or_pending<T: Clone>(rx: &mut Option<broadcast::Receiver<T>>, name: &str) -> T {
    if let Some(receiver) = rx {
        loop {
            match receiver.recv().await {
                Ok(val) => return val,
                Err(broadcast::error::RecvError::Lagged(skipped)) => {
                    warn!("{name} fell behind and skipped {skipped} events");
                }
                Err(broadcast::error::RecvError::Closed) => {
                    error!("{name} channel closed");
                    // later calls take the silent path below instead of logging again
                    *rx = None;
                    break;
                }
            }
        }
    }
    std::future::pending().await
}

pub async fn get_info() -> Info {
    info_from(get_config(), crate::process_tracker::get_root_pids().await)
}

/// Command flags read as "commands possible": a flag whose tracker is off is
/// reported false, matching the routes `create_routers` mounts.
const fn info_from(config: &crate::config::AppConfig, pid: Vec<u32>) -> Info {
    let args = &config.args;
    Info {
        auth_enabled: args.enable_auth,
        shutdown_enabled: args.enable_shutdown,
        blind: args.is_blind(),
        pid,
        top_processes: args.top_processes,
        limit_processes: args.limit_processes,
        telegram_bot: args.telegram,
        slack_bot: args.slack,
        system_resources: args.system_resources,
        systemd: args.is_systemd_enabled(),
        docker: args.docker,
        allow_process_commands: args.allow_process_commands,
        allow_screen_commands: args.screen_commands_active(),
        allow_system_resources_commands: args.system_resources_commands_active(),
        allow_systemd_commands: args.systemd_commands_active(),
        allow_docker_commands: args.docker_commands_active(),
    }
}

#[cfg(test)]
#[path = "utils_tests.rs"]
mod utils_tests;
