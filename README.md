# Lantern 1.1

Lantern is a lightweight Linux system monitor written in Rust. A background collector
samples resource usage every five seconds, and you read saved history, graphs, and
events in your terminal. It is designed for small servers, homelabs, and single-board
computers, including Orange Pi systems running Armbian.

## Features

- CPU usage and temperature, RAM and swap, network RX/TX, and disk read/write graphs.
- Ethernet, Wi-Fi, and virtual network summaries with packet errors and drops.
- NVIDIA GPU usage, temperature, and VRAM when supported.
- Events (sustained 80% CPU, RAM or GPU, and more) linked to graph peaks, with the
  process that was probably responsible.
- About seven days of history in a local SQLite database. No database server, Python
  runtime, or container is needed, and it runs as your normal user.
- No server by default. Optional Prometheus endpoint, enabled with `--metrics-addr`
  (see [Prometheus and Grafana](docs/PROMETHEUS.md)).

## Install

You need Linux, a Rust toolchain with a C compiler, Bash, and a systemd user session.
Prerequisites for Debian, Ubuntu, and Armbian are in the
[operations guide](docs/OPERATIONS.md#requirements-and-prerequisites).

From the project directory, as your normal user (**not** with `sudo`):

```sh
./scripts/install-user.sh   # builds, installs, and enables the user service
lantern --status
lantern
```

The installer builds a native release without NVIDIA support, installs the binary in
`~/.local/bin`, and enables `lantern.service` so collection starts at boot. The first
data appears after about 30 seconds. If `lantern` is not found, add
`export PATH="$HOME/.local/bin:$PATH"` to your shell configuration.

## Update

Update the project files (for example `git pull`), then run the installer again:

```sh
./scripts/install-user.sh
```

The new build is checked before the running service stops, so a failed build changes
nothing. Collection pauses briefly during the swap. History and the database path are
kept, and old databases are upgraded automatically. Older binaries cannot open a newer
database, so update the viewer and collector together on a machine, then reopen any
open `lantern` viewers. Details are in the
[operations guide](docs/OPERATIONS.md#updates-and-history).

## Usage

```sh
lantern              # Open saved graphs and events
lantern --snapshot   # Print a current reading without using the database
lantern --status     # Check the collector and saved-history freshness
lantern --collect    # Run collection manually in the foreground
lantern --help
```

Use one collector per database. If the service is running, just open `lantern`;
closing the viewer leaves the service running.

| Key | Action |
| --- | --- |
| Up / Down | Switch metrics |
| Left / Right | Select an event and its graph |
| L / R | Move to older / newer 24-hour history pages |
| Q | Close the viewer |

History opens at the latest saved measurement and shows up to 24 hours per page. An
80-column terminal is recommended. Colours respect `NO_COLOR`.

## More documentation

- [Prometheus and Grafana](docs/PROMETHEUS.md): the optional `/metrics` endpoint.
- [Operations guide](docs/OPERATIONS.md): prerequisites, source archive and prebuilt
  installs, service checks, updates, stopping, manual builds, NVIDIA support.
- [Technical reference](docs/REFERENCE.md): metric definitions, event thresholds,
  storage behaviour, and development checks.
