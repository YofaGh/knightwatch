<p align="center">
  <img src="dashboard/src/logo.webp" alt="Knightwatch" width="180">
</p>

<h1 align="center">Knightwatch</h1>

<p align="center">
  <b>Lightweight, real-time monitoring for a local or remote machine — from your browser, terminal, chat or scripts.</b>
</p>

<p align="center">
  <a href="https://github.com/YofaGh/knightwatch/actions/workflows/ci.yml"><img src="https://github.com/YofaGh/knightwatch/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/YofaGh/knightwatch/releases/latest"><img src="https://img.shields.io/github/v/release/YofaGh/knightwatch?filter=knightwatch/*&label=release" alt="Release"></a>
  <a href="https://github.com/YofaGh/knightwatch/releases"><img src="https://img.shields.io/github/downloads/YofaGh/knightwatch/total" alt="Downloads"></a>
  <a href="https://github.com/YofaGh/knightwatch/wiki"><img src="https://img.shields.io/badge/docs-wiki-blue" alt="Docs"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/YofaGh/knightwatch" alt="License"></a>
  <img src="https://img.shields.io/badge/platform-linux%20%7C%20macos%20%7C%20windows-lightgrey" alt="Platforms">
  <img src="https://img.shields.io/badge/built%20with-Rust-orange?logo=rust" alt="Built with Rust">
</p>

---

## Overview

Knightwatch is a small Rust server (built on [Tokio](https://tokio.rs/) and [Axum](https://github.com/tokio-rs/axum)) that watches a machine and serves what it sees through a web dashboard, a REST API, Server-Sent Events, TCP/WebSocket sockets, webhooks, and Telegram and Slack bots. No heavy agent and no desktop app.

It ships with two terminal clients that talk to any Knightwatch server over its API:

- **`knightwatch-cli`** (`kwctl`) — one-shot commands, a live event stream and an interactive shell
- **`knightwatch-tui`** (`kwtui`) — a full-screen terminal dashboard

---

## Features

**Monitors** — turn on only what you need

- **Screen Capture** — the latest screenshot of every monitor
- **Process Tracker** — one or more root processes and their whole child tree, with CPU, memory, disk and state; plus a top-N process list
- **System Resources** — CPU, memory, disks, networks, GPUs, battery, thermals and host info, with health scoring and threshold alarms
- **Systemd** — unit states, failures and recoveries (Linux only)
- **Docker** — container status, health, OOM kills and resource usage

**Commands** — opt-in and always behind a login

- Kill and signal processes; track any process by PID, and untrack it
- Start, stop, restart and reload systemd units
- Stop, kill, start, restart, pause and unpause containers
- Change alarm thresholds and which resources are collected
- Pause, resume and re-pace every monitor

**Ways in**

- **Web dashboard** — Overview, Machine, Workloads, Screens, Events and Settings pages
- **REST API** and **Server-Sent Events**
- **TCP and WebSocket sockets** — queries, commands and live events over one connection
- **Telegram bot** and **Slack bot** — menus, commands, and alerts with Kill, Restart and Mute buttons and, if you turn it on, the last log lines of what failed
- **Webhooks** — POST every event to your own URLs, with retries
- **Event history** — every event saved to daily logs, kept 30 days, searchable by time range

---

## Installation

Knightwatch ships three binaries: the `knightwatch` server, and the `knightwatch-cli` and `knightwatch-tui` clients. The same scripts install all of them — just pick a package.

### Shell (macOS & Linux)

```bash
# Install the server (default package)
curl --proto '=https' --tlsv1.2 -LsSf https://raw.githubusercontent.com/YofaGh/knightwatch/master/scripts/install.sh | sh

# Install the CLI client
curl --proto '=https' --tlsv1.2 -LsSf https://raw.githubusercontent.com/YofaGh/knightwatch/master/scripts/install.sh | sh -s -- --package knightwatch-cli

# Install the TUI client
curl --proto '=https' --tlsv1.2 -LsSf https://raw.githubusercontent.com/YofaGh/knightwatch/master/scripts/install.sh | sh -s -- --package knightwatch-tui
```

You can also pin a specific version with `--version <VERSION>`.

### PowerShell (Windows)

```powershell
# Install the server (default package)
powershell -ExecutionPolicy Bypass -c "irm https://raw.githubusercontent.com/YofaGh/knightwatch/master/scripts/install.ps1 | iex"
```

Piping into `iex` can't forward `-Package`/`-Version` arguments, so to install the CLI/TUI (or pin a version), download the script and run it directly:

```powershell
iwr -useb https://raw.githubusercontent.com/YofaGh/knightwatch/master/scripts/install.ps1 -OutFile install.ps1

# Pin a version
.\install.ps1 -Package knightwatch -Version 1.0.5

# Install the CLI client
.\install.ps1 -Package knightwatch-cli

# Install the TUI client
.\install.ps1 -Package knightwatch-tui
```

### Homebrew (macOS)

```bash
brew install YofaGh/tap/knightwatch       # server
brew install YofaGh/tap/knightwatch-cli   # CLI client
brew install YofaGh/tap/knightwatch-tui   # TUI client
```

### Linux Servers (Headless)

For Linux servers without a display server, a headless build (no screen capture) is available on the [Releases page](https://github.com/YofaGh/knightwatch/releases/latest). Download `knightwatch-headless-x86_64-unknown-linux.tar.gz` and extract it:

```bash
tar -xzf knightwatch-headless-x86_64-unknown-linux.tar.gz
chmod +x knightwatch-headless
./knightwatch-headless
```

The archive also has `config.example.toml`, a commented list of every setting (see [Config file](#config-file)).

### Docker (Linux)

The server is also published as a Docker image, [`yofagh/knightwatch`](https://hub.docker.com/r/yofagh/knightwatch) (amd64 and arm64). It watches the Linux host it runs on: its processes, network, systemd units and Docker containers. Linux hosts only — Docker Desktop on Windows and macOS runs containers in a VM, so install natively there.

```bash
curl -LO https://raw.githubusercontent.com/YofaGh/knightwatch/master/docker-compose.yml
mkdir -p config data
curl -L https://raw.githubusercontent.com/YofaGh/knightwatch/master/crates/knightwatch/config.example.toml \
  -o config/config.toml
# edit config/config.toml: turn on what to watch under [trackers]
docker compose up -d
```

The dashboard is then at `http://localhost:8083`. Users and tokens are added inside the container, for example `docker compose exec knightwatch knightwatch users add <name>`. See [Docker Image](https://github.com/YofaGh/knightwatch/wiki/Docker-Image) for what the compose file mounts and why.

### Pre-built Binaries

Standalone binaries for all supported platforms are on the [Releases page](https://github.com/YofaGh/knightwatch/releases/latest).

### Updating

Each binary can update itself to the latest release:

```bash
knightwatch update   # then restart knightwatch (or its service)
kwctl update         # also works inside `kwctl interactive`
kwtui update         # or "Update kwtui" on the Settings page
```

Downloads are checked against the release's `.sha256` before anything is replaced. On Linux, `kw-systemd-helper` is updated too when it sits next to `knightwatch`. Homebrew installs are updated with `brew upgrade YofaGh/tap/<name>` instead. The Docker image doesn't update itself: run `docker compose pull && docker compose up -d`.

The dashboard's Settings page can also update the server once you're signed in, which needs the server started with `--enable-auth` (or a command flag).

All three check GitHub for a newer release and tell you when one is out; they never install on their own. Turn the server's check off with `knightwatch config set update-check false` or from the dashboard, and the clients' check by setting `KW_NO_UPDATE_CHECK`.

---

## Quick Start

The server listens on `127.0.0.1:8083` and serves the dashboard at <http://localhost:8083>. Every monitor is optional — enable only what you need:

```bash
# Track one or more processes
knightwatch --pid <PID>

# CPU, memory, disks, network, battery, thermals
knightwatch --system-resources

# Systemd units (Linux only)
knightwatch --systemd

# Docker containers
knightwatch --docker

# Combine anything
knightwatch --pid <PID> --system-resources --docker --top-processes

# No screen capture
knightwatch --system-resources --blind
```

To reach it from other machines, bind to every interface and require a login:

```bash
knightwatch users add admin            # prompts for a password
knightwatch --host 0.0.0.0 --enable-auth --system-resources
```

Traffic isn't encrypted. On untrusted networks, put it behind HTTPS with the example configs for [nginx](deploy/nginx.conf.example) or [Caddy](deploy/Caddyfile.example); [Reverse Proxy](https://github.com/YofaGh/knightwatch/wiki/Reverse-Proxy) in the wiki has the steps.

Commands (kill, restart, pause, …) are off until you allow them, and always need a login:

```bash
knightwatch --pid <PID> --allow-process-commands
knightwatch --docker --allow-docker-commands
```

Then connect from a terminal:

```bash
kwctl --url http://my-server:8083 info   # one-shot CLI
kwtui                                     # full-screen TUI
```

Set `RUST_LOG` to change log verbosity, e.g. `RUST_LOG=debug knightwatch --pid <PID>`.

### Config file

Instead of flags, put the settings in `config.toml` (`~/.config/knightwatch/` on Linux, `~/Library/Application Support/com.knightwatch/` on macOS, `%APPDATA%\knightwatch\config\` on Windows), or point at another file with `--config <path>`:

```toml
[api]
host = "0.0.0.0"
enable_auth = true

[trackers]
system_resources = true
docker = true
```

A flag you type wins over the file. Every setting, with its default, is in [`config.example.toml`](crates/knightwatch/config.example.toml), which also ships in the release archives. Bot tokens and webhook URLs are secrets and stay out of it: `knightwatch config set …` saves them to `secrets.json`.

See [Configuration](https://github.com/YofaGh/knightwatch/wiki/Configuration) in the wiki for every flag, the config file, secrets and file locations.

### Bots and Webhooks

```bash
knightwatch --telegram --enable-auth                  # Telegram bot
knightwatch --slack --enable-auth                     # Slack bot
knightwatch --webhook https://example.com/hook        # Webhooks
```

Setup guides: [Telegram Bot](https://github.com/YofaGh/knightwatch/wiki/Telegram-Bot) · [Slack Bot](https://github.com/YofaGh/knightwatch/wiki/Slack-Bot) · [Webhooks](https://github.com/YofaGh/knightwatch/wiki/Webhooks)

---

## Documentation

Everything else lives in the [Wiki](https://github.com/YofaGh/knightwatch/wiki):

| Getting started | Monitors | Interfaces | Clients & bots |
| --- | --- | --- | --- |
| [Configuration](https://github.com/YofaGh/knightwatch/wiki/Configuration) | [Screen Capture](https://github.com/YofaGh/knightwatch/wiki/Screen-Capture) | [API Reference](https://github.com/YofaGh/knightwatch/wiki/API-Reference) | [Dashboard](https://github.com/YofaGh/knightwatch/wiki/Dashboard) |
| [Authentication](https://github.com/YofaGh/knightwatch/wiki/Authentication) | [Process Tracker](https://github.com/YofaGh/knightwatch/wiki/Process-Tracker) | [Events](https://github.com/YofaGh/knightwatch/wiki/Events) | [TUI (`kwtui`)](https://github.com/YofaGh/knightwatch/wiki/Knightwatch-tui) |
| [Docker Image](https://github.com/YofaGh/knightwatch/wiki/Docker-Image) | [System Resources](https://github.com/YofaGh/knightwatch/wiki/System-Resources-Monitor) | [Socket](https://github.com/YofaGh/knightwatch/wiki/Socket) | [CLI (`kwctl`)](https://github.com/YofaGh/knightwatch/wiki/Knightwatch-cli) |
| [Reverse Proxy](https://github.com/YofaGh/knightwatch/wiki/Reverse-Proxy) | [Systemd](https://github.com/YofaGh/knightwatch/wiki/Systemd-Monitor) | [Event History](https://github.com/YofaGh/knightwatch/wiki/Event-History) | [Telegram Bot](https://github.com/YofaGh/knightwatch/wiki/Telegram-Bot) |
| | [Docker](https://github.com/YofaGh/knightwatch/wiki/Docker-Tracker) | [Webhooks](https://github.com/YofaGh/knightwatch/wiki/Webhooks) | [Slack Bot](https://github.com/YofaGh/knightwatch/wiki/Slack-Bot) |

---

## License

[Apache 2.0](LICENSE)
