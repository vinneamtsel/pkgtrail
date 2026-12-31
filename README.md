# pkgtrail

**Never lose track of what's installed on your Linux machine.**

`pkgtrail` is a fast, local-first software provenance, history, dependency, and usage tracker for imperative Linux distributions (Arch, Debian/Ubuntu, Fedora, and more) — inspired by the clarity of declarative systems like NixOS, without changing how you install software.

[![Version](https://img.shields.io/badge/version-v0.1.0-cyan)](Cargo.toml)
[![License: MIT](https://img.shields.io/badge/license-MIT-green)](LICENSE)
[![Built with Rust](https://img.shields.io/badge/built%20with-Rust-orange)](https://www.rust-lang.org)

![pkgtrail TUI preview](assets/preview.png)

---

## Why pkgtrail?

The longer you use a Linux machine, the harder it gets to answer simple questions:

- *When did I install this, and what versions has it been upgraded through?*
- *Why is this package even on my machine — did I install it, or did something else pull it in?*
- *Where is it storing config, data, and cache files on my disk?*
- *What AppImages or single-file binaries did I drop into `~/.local/bin` or `~/Applications` months ago?*
- *Which apps am I actually using, and which ones are just taking up gigabytes?*

`pkgtrail` answers all of these from one unified local SQLite ledger, with both a clean terminal UI and a scriptable CLI.

---

## What It Does

- **Tracks Everything in One Place**
  - **Arch Linux (`pacman` + `AUR`)**: Reads `/var/lib/pacman/local` directly (no root needed) and backfills your entire history from `/var/log/pacman.log`.
  - **Flatpak**: Tracks apps, runtimes, `~/.var/app/*` data dirs, and `flatpak history`.
  - **AppImages & Portable Binaries**: Scans `~/Applications`, `~/.local/bin`, `~/bin`, `/usr/local/bin`, and custom folders; detects AppImages automatically, fingerprints files (SHA-256) to detect updates, and safely reads ELF shared libraries without executing binaries.
  - **Debian/Ubuntu (`apt`/`dpkg`) & Fedora (`dnf`/`rpm`)**: Built-in pluggable backends using the same `SourceBackend` architecture.
- **Stored Data, Config & Cache Detection**: Automatically locates `~/.config/*`, `~/.local/share/*`, `~/.cache/*`, `~/.local/state/*`, `~/.<app>`, user `.desktop` launchers, and portable app bundles — complete with live disk sizes.
- **Safe, Source-Aware Removal**: Uninstall directly from the CLI or TUI:
  - Uses `sudo pacman -Rns` (or `paru`/`yay -Rns` for AUR) so shared dependencies used by other apps stay intact.
  - Deletes portable binaries/AppImages directly and asks which stored user data folders (if any) you want to delete alongside them.
  - Warns upfront if other installed packages depend on what you're removing.
- **Zero-Root Usage Tracking Daemon**: Lightweight user-space daemon (`systemd --user`) monitors `/proc` — including FUSE-mounted AppImages (`APPIMAGE`) and sandboxed Flatpaks (`FLATPAK_ID`) — to track open counts, last-opened dates, and total runtime while auto-syncing on package or binary changes.
- **Nix-Style Snapshots & Declarative Export**: Automatically records point-in-time generations whenever your software changes so you can run `pkgtrail diff` between any two states or export a clean TOML/JSON manifest (`pkgtrail export`).

---

## Quick Start

### 1. Build & Install

Requires Rust (`cargo`).

```bash
git clone https://github.com/vinneamtsel/pkgtrail.git
cd pkgtrail
cargo build --release
install -Dm755 target/release/pkgtrail ~/.local/bin/pkgtrail
```

### 2. Run Your First Sync

Scans installed packages, Flatpaks, AppImages, and portable binaries, and backfills existing package manager logs:

```bash
pkgtrail sync
```

### 3. Open the Interactive TUI

```bash
pkgtrail
```

### 4. Enable Continuous Usage Tracking & Auto-Sync *(Optional, No Root Required)*

```bash
pkgtrail service install
pkgtrail service status
```

---

## Using the TUI

`pkgtrail` has **3 focused, completely isolated tabs** — searching, filtering, sorting, or customizing columns in one tab never interferes with another:

1. **`1 Software`** — Your collapsible software catalog (grouped by `Category`, `Family` like `alsa-*`, `Source`, or `Flat`), customizable data columns, inline expandable dependencies with descriptions, on-demand Inspector, and safe removal.
2. **`2 History`** — Chronological timeline of installs, upgrades (`v1 -> v2`), downgrades, removals, and portable discoveries, with its own action/time-range/source filters and sort.
3. **`3 Snapshots`** — Point-in-time Nix-style generations with a scrollable diff (`+ Added`, `- Removed`, `~ Changed`).

### Essential Shortcuts

| Key | What It Does |
| :--- | :--- |
| `1` / `2` / `3` | Switch tabs: **Software**, **History**, **Snapshots** |
| `/` | Search inside the current tab (`Esc` to clear) |
| `f` | **Filter** menu for the current tab (Scope, Group, Source, Action, Time Range) |
| `s` | **Sort** menu for the current tab with **Ascending (`▲`) / Descending (`▼`)** |
| `v` | **Views, Layout & Columns** menu (Presets like *Overview* / *Usage* / *Lifecycle*, toggle any column on/off, Inspector settings) |
| `Space` / `→` / `←` | Collapse/expand groups or expand a package's dependencies inline (`[` / `]` folds/unfolds all) |
| `Enter` | Open full-screen scrollable details (or toggle group when on a group header) |
| `i` / `I` | Toggle docked Inspector **On/Off** (`i`) · Move dock **Right / Bottom / Left / Top** (`I`) |
| `+` / `-` (or `>` / `<`) | Resize the docked Inspector or Snapshot Diff pane (`20%–75%`) |
| `Tab` | Switch scroll focus between the list and Inspector / Diff pane |
| `n` | Add or edit a personal note explaining *why* you installed something |
| `d` / `Delete` | Open safe **Remove Software** dialog (native uninstaller + optional stored data checklist) |
| `S` / `r` | Take a labeled snapshot (`S`) · Run a live sync (`r`) |
| `q` | Quit |

---

## CLI Reference

Every read command also supports `--json` for scripting and `--db <PATH>` (or `PKGTRAIL_DB`) to override the database location.

```bash
pkgtrail sync                                # Scan all sources & backfill history
pkgtrail list --explicit --sort size         # List explicitly installed software by size
pkgtrail info zed                            # Full dossier: history, deps, stored data, usage
pkgtrail why glibc                           # Trace reverse-dependency chains to explicit roots
pkgtrail deps alsa-utils                     # Runtime deps (with descriptions), libs & data dirs
pkgtrail log --since 7d                      # Recent installs, upgrades, and removals
pkgtrail unused --days 30                    # Explicitly installed apps idle for 30+ days
pkgtrail note ffmpeg "screen recording"      # Save a personal note on why you installed it
pkgtrail remove <name>                       # Safe uninstall + optional stored data cleanup
pkgtrail snapshot "before-upgrade"           # Create a labeled generation snapshot
pkgtrail diff                                # Compare generations or diff against live system
pkgtrail export --format toml > apps.toml    # Export declarative manifest across all sources
pkgtrail watch-dir add ~/MyPortableApps      # Add extra directories for AppImages / binaries
pkgtrail stats                               # Overall summary
```

---

## Configuration & Storage

- **Database**: `~/.local/share/pkgtrail/pkgtrail.db` (SQLite WAL mode)
- **Config**: `~/.config/pkgtrail/config.toml`

```toml
watch_dirs = [
    "/home/you/Applications",
    "/home/you/.local/bin",
    "/home/you/bin",
    "/home/you/.local/share/AppImage",
    "/usr/local/bin",
]
poll_interval_ms = 1500
ignore_binaries = ["pkgtrail", "sh", "bash", "zsh", "fish", "dash"]
```

---

## Documentation

- [Architecture Guide](docs/ARCHITECTURE.md) — Internal design, SQLite schema, daemon mechanics, and adding new backends.
- [Roadmap & Progress](docs/ROADMAP.md) — Completed features, upcoming `v0.2.0` tasks, and long-term plans.

## License

[MIT](LICENSE)
