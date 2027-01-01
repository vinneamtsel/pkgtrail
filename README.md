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

## Why I built this

The longer you use a Linux install, the messier it gets. After a few months it is hard to answer basic questions:

- When did I install this, and which versions has it gone through?
- Did I install this myself, or did another app pull it in as a dependency?
- Where is it storing config, cache, and data files on my disk?
- What AppImages or single-file binaries did I drop into `~/.local/bin` or `~/Applications`?
- What do I actually open, and what is just sitting around taking up space?

`pkgtrail` puts all of that in one place, accessible from both a terminal UI and the CLI.

## Features

- **Package managers and portable apps in one list**
  - **Arch Linux (`pacman` + `AUR`)**: Reads `/var/lib/pacman/local` directly (no root needed) and imports your past history from `/var/log/pacman.log`.
  - **Flatpak**: Tracks installed apps, runtimes, `~/.var/app/*` data folders, and `flatpak history`.
  - **AppImages and portable binaries**: Scans `~/Applications`, `~/.local/bin`, `~/bin`, `/usr/local/bin`, and any folder you add. Detects AppImages automatically, hashes files (SHA-256) to notice updates, and reads ELF shared libraries safely without running the binary.
  - **Debian/Ubuntu (`apt`/`dpkg`)**: Reads `/var/lib/dpkg/status`, `/var/lib/dpkg/info/*.list` (binaries, `.desktop` apps, `/etc` configs), `extended_states`, and `/var/log/dpkg.log`.
  - **Fedora/RHEL (`dnf`/`rpm`)**: Reads `rpm` packages, dependencies, binary/desktop file lists, `dnf repoquery --userinstalled`, and DNF5/DNF4 SQLite transaction history.
- **Stored data and leftover detection**: Finds where apps keep their files across `~/.config/*`, `~/.local/share/*`, `~/.cache/*`, `~/.local/state/*`, `~/.<app>`, user `.desktop` files, and symlinked portable app bundles, along with disk sizes. Run `pkgtrail leftovers` to find data left behind by uninstalled apps.
- **Safe removal from CLI or TUI**:
  - Uses `sudo pacman -Rns` (or `paru`/`yay -Rns` for AUR) so shared dependencies needed by other apps stay untouched.
  - Deletes portable binaries and AppImages directly, then asks which stored data folders you also want to remove (nothing is deleted unless you check it).
  - Warns you upfront if other installed packages depend on what you are removing.
- **Usage tracking (daemon + shell hooks, no root needed)**:
  - A lightweight `systemd --user` daemon polls `/proc` (including FUSE-mounted AppImages via `APPIMAGE` and Flatpaks via `FLATPAK_ID`) to count app opens, last-used dates, and total runtime, while watching package logs and portable folders for auto-sync.
  - Optional non-blocking shell hooks (`pkgtrail hook init zsh|bash|fish`) track fast CLI commands like `rg`, `jq`, or `git` with zero prompt lag.
  - Optional pacman ALPM hook (`pkgtrail hook pacman`) triggers an automatic sync right after every `pacman` install, upgrade, or removal.
- **Snapshots and export**: Automatically saves a snapshot whenever your installed software changes, so you can run `pkgtrail diff` between points in time or export your explicit app list to TOML or JSON.

## Quick start

### 1. Build and install

You need Rust (`cargo`).

```bash
git clone https://github.com/vinneamtsel/pkgtrail.git
cd pkgtrail
cargo build --release
install -Dm755 target/release/pkgtrail ~/.local/bin/pkgtrail
```

Or grab the prebuilt Linux `x86_64` tarball from the [Releases](https://github.com/vinneamtsel/pkgtrail/releases) page.

### 2. Run pkgtrail (interactive setup wizard on first launch)

On your first start, `pkgtrail` opens a short setup wizard explaining your 3 tracking modes (manual sync only, event-driven hooks only, or full background daemon + hooks), lets you pick your portable/AppImage folders, and runs your initial sync:

```bash
pkgtrail
```

You can also re-run the setup wizard anytime with `pkgtrail init` (or `pkgtrail setup`), or skip the wizard and sync directly from the CLI:

```bash
pkgtrail sync
```

### 3. Choose or change how you sync (all background pieces are optional)

`pkgtrail` works in 3 modes depending on how minimal you want your system to be:

1. **100% manual (zero background processes, 0% idle CPU)**:
   Skip hooks and the daemon completely. Just run `pkgtrail sync` (or press `r` inside the TUI) whenever you want to refresh. Because `pacman.log`, `dpkg.log`, `dnf` history, and `flatpak history` already log package events on their own, you still get full version history, dependencies, stored data, leftovers, snapshots, and safe removal. Only live app open counts require a tracker.
2. **Event-driven hooks only (no polling loop, 0% idle CPU)**:
   Install the pacman ALPM hook and/or shell hook so `pkgtrail` only runs when you actually install a package or run a CLI command:
   ```bash
   pkgtrail hook install pacman      # auto-sync after pacman transactions
   pkgtrail hook install zsh         # or bash / fish (tracks fast CLI commands)
   ```
3. **Full live usage tracking (lightweight user daemon)**:
   Polls your own user's processes in `/proc` every 5 seconds by default (`--interval` is configurable, typically ~10 MiB RAM and <0.1% CPU) to track GUI apps, AppImages, and Flatpaks:
   ```bash
   pkgtrail service install --interval 5000
   pkgtrail service status
   ```

Check or cleanly remove any integration anytime:

```bash
pkgtrail hook status              # see what hooks or daemon are currently active
pkgtrail hook uninstall zsh       # remove just the zsh hook
pkgtrail hook uninstall pacman    # remove just the pacman hook
pkgtrail service uninstall        # stop and remove just the background daemon
pkgtrail hook uninstall all       # remove all hooks AND stop/remove the daemon
```

## Using the TUI

There are 3 separate tabs. Search, filters, sorting, and visible columns are isolated per tab so changing one view never affects the others:

1. **`1 Software`**: Collapsible software list grouped by `Category`, `Family` (folds prefixes like `alsa-*`, `python-*`, `nvidia-*`), `Source`, or `Flat`. Expand any package to view its dependencies with descriptions, inspect details, or uninstall safely.
2. **`2 History`**: Chronological log of installs, upgrades (`v1 -> v2`), downgrades, removals, and newly found portable files, with its own filters for action type, time range, and source.
3. **`3 Snapshots`**: Point-in-time snapshots with a scrollable diff view (`+ Added`, `- Removed`, `~ Changed`).

### Keyboard shortcuts

| Key | Action |
| :--- | :--- |
| `1` / `2` / `3` | Switch tabs: Software, History, Snapshots |
| `/` | Search inside the current tab (`Esc` to clear) |
| `f` | Filter menu for the current tab |
| `s` | Sort menu with ascending (`▲`) / descending (`▼`) toggle |
| `v` | Views (`Overview`, `Age`, `Usage`, `Lifecycle`, `Compact`), Inspector layout, and custom column checkboxes (`Age`, `Version`, `Opens`, `Last Opened`, `Runtime`, `Installed`, `Updated`, `Size`, `Category`, `Description`) |
| `Space` / `→` / `←` | Collapse or expand groups and inline package dependencies (`[` / `]` folds all) |
| `Enter` | Open full-screen scrollable details (or toggle a group header) |
| `i` / `I` | Toggle the docked Inspector on/off (`i`) or move it between Right, Bottom, Left, Top (`I`) |
| `+` / `-` (or `>` / `<`) | Resize the docked Inspector or Snapshot diff pane (`20%` to `75%`) |
| `Tab` | Switch scroll focus between the list and Inspector/Diff pane |
| `n` | Add or edit a personal note on why you installed something |
| `d` / `Delete` | Open the Remove dialog (native uninstaller + optional stored data checklist) |
| `S` / `r` | Create a labeled snapshot (`S`) or run a live sync (`r`) |
| `q` | Quit |

## CLI commands

Read commands also support `--json` for scripts and `--db <PATH>` (or `PKGTRAIL_DB`) to use a custom database file.

```bash
pkgtrail init                                # Run the interactive setup wizard
pkgtrail sync                                # Scan all sources and backfill history
pkgtrail list --explicit --sort size         # List explicitly installed software by size
pkgtrail info zed                            # Full details: history, deps, stored data, usage
pkgtrail why glibc                           # Trace reverse dependencies up to explicit roots
pkgtrail deps alsa-utils                     # Runtime deps, shared libs, and data dirs
pkgtrail log --since 7d                      # Recent installs, upgrades, and removals
pkgtrail unused --days 30                    # Explicit apps not opened in 30+ days
pkgtrail note ffmpeg "screen recording"      # Save a note explaining why you installed it
pkgtrail remove <name>                       # Safe uninstall with optional data cleanup
pkgtrail leftovers [--clean]                 # Find (or clean) data left by removed apps
pkgtrail hook status                         # Check daemon, pacman, and shell hooks
pkgtrail hook install zsh|bash|fish|pacman   # Enable a specific hook
pkgtrail hook uninstall <target|all>         # Remove a hook (or 'all' incl. daemon)
pkgtrail service install|status|uninstall    # Manage the user systemd daemon
pkgtrail snapshot "before-upgrade"           # Save a labeled snapshot
pkgtrail diff                                # Diff snapshots or compare against current state
pkgtrail export --format toml > apps.toml    # Export a manifest across all sources
pkgtrail watch-dir add ~/MyPortableApps      # Add another folder to scan for portables
pkgtrail stats                               # Summary counts and disk footprint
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

- [Architecture](docs/ARCHITECTURE.md): How the database, backends, sync engine, and daemon work.
- [Roadmap](docs/ROADMAP.md): What is done and planned `v0.5.0` tasks.

## License

[MIT](LICENSE)
