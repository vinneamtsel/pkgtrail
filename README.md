<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="assets/logo.png">
    <img alt="pkgtrail" src="assets/logo.png" width="180">
  </picture>
</p>

<p align="center">
  <strong>Keep track of everything installed on your Linux machine.</strong>
</p>

<p align="center">
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/version-v0.4.1-cyan" alt="Version"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-green" alt="License: MIT"></a>
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/built%20with-Rust-orange" alt="Built with Rust"></a>
</p>

`pkgtrail` tracks your software history, dependencies, stored data, and app usage in a single local SQLite database. It is inspired by how declarative systems like NixOS always know what is installed and why, brought to regular Linux distros (Arch, Debian/Ubuntu, Fedora, etc.) without changing how you install software.

![pkgtrail TUI preview](assets/preview.png)

---

## Contents

- [Why I built this](#why-i-built-this)
- [Supported sources](#supported-sources)
- [Features](#features)
- [Requirements](#requirements)
- [Installation](#installation)
- [Quick start](#quick-start)
- [Tracking modes](#tracking-modes)
- [Using the TUI](#using-the-tui)
- [CLI overview](#cli-overview)
- [Config and files](#config-and-files)
- [Docs](#docs)
- [License](#license)

---

## Why I built this

The longer you use a Linux install, the messier it gets. After a few months it is hard to answer basic questions:

- When did I install this, and which versions has it gone through?
- Did I install this myself, or did another app pull it in as a dependency?
- Where is it storing config, cache, and data files on my disk?
- What AppImages or single-file binaries did I drop into `~/.local/bin` or `~/Applications`?
- What do I actually open, and what is just sitting around taking up space?

`pkgtrail` puts all of that in one place, accessible from both a terminal UI and the CLI.

## Supported sources

`pkgtrail` automatically detects which package managers exist on your machine and reads them without root.

| Source | Distributions / Apps | What it reads | Root needed to sync? |
| :--- | :--- | :--- | :--- |
| **pacman + AUR** | Arch Linux, CachyOS, EndeavourOS, Manjaro | `/var/lib/pacman/local`, `pacman -Qmq`, `/var/log/pacman.log` | No |
| **apt / dpkg** | Debian, Ubuntu, Linux Mint, Pop!\_OS | `/var/lib/dpkg/status`, `info/*.list`, `extended_states`, `/var/log/dpkg.log` | No |
| **dnf / rpm** | Fedora, RHEL, Nobara, Bazzite | `rpm` database, `dnf repoquery --userinstalled`, DNF5/DNF4 history DB | No |
| **Flatpak** | Any Linux distro | Installed apps & runtimes, `~/.var/app/*`, `flatpak history` | No |
| **AppImage & Portables** | Any Linux distro | `~/Applications`, `~/.local/bin`, `~/bin`, `/usr/local/bin`, custom dirs (SHA-256 + ELF libs) | No |

## Features

- **Unified software inventory**: Native packages, AUR apps, Flatpaks, AppImages, and standalone binaries in one searchable TUI and CLI.
- **Install & version history**: Backfills past installs, upgrades (`v1 -> v2`), downgrades, and removals directly from system logs, then keeps them forever in local SQLite even after logs rotate.
- **Stored data & leftover finder**: Maps where each app writes files across `~/.config`, `~/.local/share`, `~/.cache`, `~/.local/state`, `~/.<app>`, `.desktop` entries, and symlinked portable bundles with disk sizes. Run `pkgtrail leftovers` to spot folders left behind by uninstalled apps.
- **Safe removal from CLI or TUI**:
  - Uses native uninstallers (`sudo pacman -Rns`, `paru`/`yay -Rns`, `flatpak uninstall`, `sudo apt autoremove --purge`, `sudo dnf remove`) so shared dependencies needed by other apps stay intact.
  - Deletes portable binaries and AppImages directly, then shows an interactive checklist of stored data folders (nothing is deleted unless you check it).
  - Warns upfront if other installed packages still depend on what you are removing.
- **Flexible usage tracking (100% optional)**: Stay completely manual (zero background services), use event-driven shell/pacman hooks (0% idle CPU), or enable a lightweight `systemd --user` daemon to count GUI, AppImage, and Flatpak opens and runtime.
- **Snapshots & export**: Auto-saves snapshots whenever your installed state changes so you can run `pkgtrail diff` over time or export your explicit app list to TOML or JSON.

## Requirements

- Linux (`x86_64` or `aarch64`)
- No runtime dependencies (single self-contained Rust binary with bundled SQLite)
- Rust toolchain (`cargo`) only when building from source

| Optional tool | Used for |
| :--- | :--- |
| `sudo` | Only when uninstalling system packages or installing the pacman hook |
| `paru` or `yay` | Optional AUR removal (`-Rns`) on Arch |
| `flatpak` | Scanning and removing Flatpak apps |
| `systemd --user` | Only if you opt into the background usage daemon |

## Installation

### Quick install (prebuilt Linux `x86_64` binary, no Rust or sudo needed)

```bash
curl -fsSL https://raw.githubusercontent.com/vinneamtsel/pkgtrail/main/install.sh | bash
```

This downloads the latest static Linux binary from [Releases](https://github.com/vinneamtsel/pkgtrail/releases), verifies its SHA-256 checksum, and installs:

- Binary: `~/.local/bin/pkgtrail`
- App icon: `~/.local/share/icons/hicolor/512x512/apps/pkgtrail.png`
- App menu entry: `~/.local/share/applications/pkgtrail.desktop`

### Build from source

```bash
git clone https://github.com/vinneamtsel/pkgtrail.git
cd pkgtrail
./install.sh
```

To rebuild after pulling updates, run `./install.sh --build`. To remove the binary and menu entry later (while keeping your database and config), run `./install.sh --uninstall` (or `curl -fsSL https://raw.githubusercontent.com/vinneamtsel/pkgtrail/main/install.sh | bash -s -- --uninstall`).

Make sure `~/.local/bin` is in your `PATH`.

## Quick start

On your first start, `pkgtrail` opens an interactive setup wizard that explains the 3 tracking modes, lets you pick which portable/AppImage folders to scan, and runs your initial sync:

```bash
pkgtrail
```

You can re-run the setup wizard anytime with `pkgtrail init` (or `pkgtrail setup`), or run a direct sync from the CLI without opening the TUI:

```bash
pkgtrail sync
```

## Tracking modes

All background integrations are opt-in. Pick how minimal you want your setup to be:

| Mode | Background process | Idle CPU | What it tracks |
| :--- | :--- | :--- | :--- |
| **1. Manual Sync (default)** | None | `0%` | Full package history, versions, age, deps, stored data, leftovers, snapshots, safe removal |
| **2. Event-Driven Hooks** | None | `0%` | Everything above + auto-sync after `pacman` changes and fast CLI command opens |
| **3. Full Usage Daemon** | `systemd --user` | `<0.1%` | Everything above + GUI, AppImage, and Flatpak opens, last-used dates, and runtime |

Enable or cleanly remove any integration anytime:

```bash
# Event-driven hooks (no polling loop)
pkgtrail hook install pacman          # auto-sync after pacman transactions
pkgtrail hook install zsh             # or bash / fish (tracks CLI launches)

# Optional background daemon (5s poll interval by default)
pkgtrail service install --interval 5000
pkgtrail service status

# Inspect or remove everything back to 100% manual
pkgtrail hook status
pkgtrail hook uninstall zsh           # remove one hook
pkgtrail service uninstall            # stop and remove just the daemon
pkgtrail hook uninstall all           # remove all hooks AND stop/remove the daemon
```

## Using the TUI

`pkgtrail` has 3 independent tabs. Search, filters, sorting, and visible columns are isolated per tab so changing one view never affects the others:

1. **`1 Software`**: Collapsible list grouped by `Category`, `Family` (groups prefixes like `alsa-*`, `python-*`, `nvidia-*` and multi-app suites automatically), `Source`, or `Flat`. Expand any package inline to inspect its dependencies with plain-English descriptions.
2. **`2 History`**: Chronological timeline of installs, upgrades (`v1 -> v2`), downgrades, removals, and newly discovered portable files, with its own action, time-range, and source filters.
3. **`3 Snapshots`**: Point-in-time snapshots with a scrollable diff view (`+ Added`, `- Removed`, `~ Changed`).

### Core shortcuts

| Key | Action |
| :--- | :--- |
| `1` / `2` / `3` | Switch tabs: Software, History, Snapshots |
| `/` | Search inside the current tab (`Esc` to clear) |
| `f` / `s` / `v` | Filter menu (`f`), Sort Asc/Desc (`s`), Views & column checkboxes (`v`) |
| `Space` / `→` / `←` | Collapse or expand groups and inline dependencies (`[` / `]` folds all) |
| `Enter` | Full-screen scrollable details |
| `i` / `I` / `+` `-` | Toggle Inspector (`i`), move Right/Bottom/Left/Top (`I`), resize (`+`/`-`) |
| `n` / `d` | Add a personal note (`n`) or open the safe Remove dialog (`d`) |
| `S` / `r` / `q` | Save snapshot (`S`), sync now (`r`), quit (`q`) |

See [docs/CHEAT-SHEET.md](docs/CHEAT-SHEET.md) for the complete list of TUI shortcuts and CLI commands.

## CLI overview

Read commands support `--json` for scripting and `--db <PATH>` (or `PKGTRAIL_DB`).

```bash
pkgtrail init                                # Run the interactive setup wizard
pkgtrail sync                                # Scan all sources and backfill history
pkgtrail list --explicit --sort size         # List explicitly installed software by size
pkgtrail info zed                            # Full details: history, deps, stored data, usage
pkgtrail why glibc                           # Trace reverse dependencies up to explicit roots
pkgtrail log --since 7d                      # Recent installs, upgrades, and removals
pkgtrail unused --days 30                    # Explicit apps not opened in 30+ days
pkgtrail remove <name>                       # Safe uninstall with optional data cleanup
pkgtrail leftovers [--clean]                 # Find (or clean) data left by removed apps
pkgtrail diff                                # Diff snapshots or compare against current state
pkgtrail export --format toml > apps.toml    # Export a manifest across all sources
```

## Config and files

- **Database**: `~/.local/share/pkgtrail/pkgtrail.db` (SQLite in WAL mode)
- **Config**: `~/.config/pkgtrail/config.toml`

Example `config.toml`:

```toml
watch_dirs = [
    "/home/you/Applications",
    "/home/you/.local/bin",
    "/home/you/bin",
    "/home/you/.local/share/AppImage",
    "/usr/local/bin",
]
poll_interval_ms = 5000
ignore_binaries = ["pkgtrail", "sh", "bash", "zsh", "fish", "dash"]
```

## Docs

- [Cheat Sheet](docs/CHEAT-SHEET.md): Full TUI keyboard shortcuts and CLI command reference.
- [Architecture](docs/ARCHITECTURE.md): How the database, backends, sync engine, and daemon work.
- [Roadmap](docs/ROADMAP.md): Completed features and future ideas.

## License

[MIT](LICENSE)
