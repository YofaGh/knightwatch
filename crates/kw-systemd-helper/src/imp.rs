use anyhow::Result;
use clap::Parser;
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream, unix::OwnedWriteHalf},
    sync::Notify,
};
use zbus::Connection;

use kw_systemd_helper::control::control_unit;
use kw_types::systemd_helper::{HelperRequest, HelperResponse};

/// Privileged helper for knightwatch: the only part of the toolchain that
/// runs as root. Spawned once via `pkexec` by the unprivileged server and
/// talked to over a Unix domain socket for the lifetime of that process.
#[derive(Parser)]
pub struct Args {
    /// Path to bind the Unix domain socket at (parent creates the dir).
    #[arg(long)]
    pub socket: PathBuf,
    /// UID of the unprivileged server process — only this uid may connect.
    #[arg(long)]
    pub uid: u32,
    /// PID to watch; the helper exits if this process disappears.
    #[arg(long)]
    pub watch_pid: u32,
}

pub async fn run(args: Args) -> anyhow::Result<()> {
    let conn = Connection::system().await?;

    let listener = bind_socket(&args.socket, args.uid)?;

    tracing::info!(socket = %args.socket.display(), "kw-systemd-helper listening");

    let shutdown = Arc::new(Notify::new());
    spawn_parent_watchdog(args.watch_pid, args.socket.clone(), shutdown.clone());

    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (stream, _) = accepted?;
                if !peer_is_authorized(&stream, args.uid) {
                    tracing::warn!("rejected connection from unauthorized peer");
                    continue;
                }
                let conn = conn.clone();
                let socket_path = args.socket.clone();
                let shutdown = shutdown.clone();
                tokio::spawn(async move {
                    if let Err(e) = handle_connection(stream, &conn, &socket_path, shutdown).await {
                        tracing::debug!(?e, "connection closed");
                    }
                });
            }
            () = shutdown.notified() => {
                tracing::info!("shutdown requested, exiting");
                break;
            }
        }
    }

    Ok(())
}

/// Binds the socket readable only by `uid`, without following any link another
/// user could plant, since this runs as root.
fn bind_socket(path: &Path, uid: u32) -> Result<UnixListener> {
    let dir = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("socket path {} has no parent", path.display()))?;
    fs::create_dir_all(dir)?;
    check_socket_dir(dir, uid)?;
    let _ = fs::remove_file(path);

    // Create it as 0600 instead of chmod-ing the path afterwards.
    // SAFETY: umask has no preconditions; nothing else creates files at this point.
    let old_mask = unsafe { libc::umask(0o177) };
    let bound = UnixListener::bind(path);
    // SAFETY: as above.
    unsafe { libc::umask(old_mask) };
    let listener = bound?;
    std::os::unix::fs::lchown(path, Some(uid), None)?;
    Ok(listener)
}

/// The socket dir must be a real directory that only root or `uid` can change, so
/// no other user can swap the socket for a link to a file root would then chown.
fn check_socket_dir(dir: &Path, uid: u32) -> Result<()> {
    let meta = fs::symlink_metadata(dir)?;
    anyhow::ensure!(
        meta.is_dir(),
        "socket dir {} is not a directory",
        dir.display()
    );
    anyhow::ensure!(
        meta.uid() == uid || meta.uid() == 0,
        "socket dir {} is owned by uid {}",
        dir.display(),
        meta.uid()
    );
    anyhow::ensure!(
        meta.mode() & 0o022 == 0,
        "socket dir {} can be written by other users",
        dir.display()
    );
    Ok(())
}

fn spawn_parent_watchdog(watch_pid: u32, socket_path: PathBuf, shutdown: Arc<Notify>) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let alive = unsafe { libc::kill(watch_pid.cast_signed(), 0) == 0 };
            if !alive {
                tracing::warn!("parent process gone, shutting down");
                let _ = fs::remove_file(&socket_path);
                shutdown.notify_one();
                return;
            }
        }
    });
}

fn peer_is_authorized(stream: &UnixStream, expected_uid: u32) -> bool {
    stream
        .peer_cred()
        .is_ok_and(|cred| cred.uid() == expected_uid)
}

async fn handle_connection(
    stream: UnixStream,
    conn: &Connection,
    socket_path: &PathBuf,
    shutdown: Arc<Notify>,
) -> Result<()> {
    let (read_half, mut write_half) = stream.into_split();
    let mut lines = BufReader::new(read_half).lines();

    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let request = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(e) => {
                send(
                    &mut write_half,
                    &HelperResponse::Err {
                        message: format!("bad request: {e}"),
                    },
                )
                .await?;
                continue;
            }
        };

        match request {
            HelperRequest::Ping => send(&mut write_half, &HelperResponse::Pong).await?,
            HelperRequest::Shutdown => {
                let _ = fs::remove_file(socket_path);
                shutdown.notify_one();
                return Ok(());
            }
            HelperRequest::Control { unit_name, action } => {
                let resp = match control_unit(conn, &unit_name, action).await {
                    Ok(()) => HelperResponse::Ok,
                    Err(e) => HelperResponse::Err {
                        message: e.to_string(),
                    },
                };
                send(&mut write_half, &resp).await?;
            }
        }
    }
    Ok(())
}

async fn send(write_half: &mut OwnedWriteHalf, resp: &HelperResponse) -> Result<()> {
    let mut line = serde_json::to_string(resp)?;
    line.push('\n');
    write_half.write_all(line.as_bytes()).await?;
    Ok(())
}

#[cfg(test)]
#[path = "imp_tests.rs"]
mod tests;
