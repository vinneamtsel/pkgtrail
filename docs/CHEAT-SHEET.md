# pkgtrail Cheat Sheet

Quick reference for the terminal UI and CLI commands.

## TUI Keyboard Shortcuts

### Navigation & Views

| Key | Action |
| :--- | :--- |
| `1` / `2` / `3` | Switch tabs: Software, History, Snapshots |
| `↑` / `↓` or `j` / `k` | Move selection |
| `PgUp` / `PgDn` | Jump by page |
| `Space` / `→` / `←` | Expand or collapse groups and inline package dependencies |
| `[` / `]` | Collapse all or expand all groups |
| `Enter` | Open full-screen scrollable details (or toggle a group header) |
| `q` | Quit |

### Search, Filter, Sort & Columns (Isolated Per Tab)

| Key | Action |
| :--- | :--- |
| `/` | Search inside the current tab (`Esc` to clear) |
| `f` | Open the Filter menu for the current tab |
| `s` | Open the Sort menu (toggle ascending `▲` / descending `▼`) |
| `v` | Open Views (`Overview`, `Age`, `Usage`, `Lifecycle`, `Compact`), Inspector layout, and column toggles |

### Inspector & Panes

| Key | Action |
| :--- | :--- |
| `i` | Toggle the docked Inspector pane on or off |
| `I` | Move the Inspector between Right, Bottom, Left, and Top |
| `+` / `-` (or `>` / `<`) | Resize the Inspector or Snapshot diff pane (`20%` to `75%`) |
| `Tab` | Switch scroll focus between the list and Inspector/Diff pane |

### Actions

| Key | Action |
| :--- | :--- |
| `n` | Add or edit a personal note on why you installed an item |
| `d` / `Delete` | Open the safe Remove dialog (native uninstaller + optional data cleanup checklist) |
| `S` | Save a labeled point-in-time snapshot |
| `r` | Run a live sync right now |

---

## CLI Commands

Read commands also support `--json` for scripting and `--db <PATH>` (or `PKGTRAIL_DB`).

### Setup & Sync

```bash
pkgtrail init                                # Run the interactive first-time setup wizard
pkgtrail sync                                # Scan all sources and backfill history
pkgtrail watch-dir list                      # Show watched portable/AppImage folders
pkgtrail watch-dir add ~/MyPortableApps      # Add another folder to scan
pkgtrail watch-dir remove ~/MyPortableApps   # Stop scanning a folder
```

### Inspect & Search

```bash
pkgtrail list --explicit --sort size         # List explicit software sorted by size
pkgtrail info zed                            # Full details: history, deps, stored data, usage
pkgtrail why glibc                           # Trace reverse dependencies up to explicit roots
pkgtrail deps alsa-utils                     # Runtime deps, shared libs, and stored data dirs
pkgtrail log --since 7d                      # Recent installs, upgrades, and removals
pkgtrail unused --days 30                    # Explicit apps not opened in 30+ days
pkgtrail stats                               # Summary counts and disk usage
pkgtrail note ffmpeg "screen recording"      # Save a personal note
```

### Cleanup & Removal

```bash
pkgtrail remove <name>                       # Safe source-aware uninstall + optional data cleanup
pkgtrail leftovers                           # Find data folders left behind by removed apps
pkgtrail leftovers --clean                   # Interactively remove orphaned app data folders
```

### Snapshots & Export

```bash
pkgtrail snapshot "before-upgrade"           # Save a labeled snapshot
pkgtrail snapshots                           # List saved snapshots
pkgtrail diff                                # Diff snapshots or compare against current state
pkgtrail export --format toml > apps.toml    # Export explicit software list as TOML
pkgtrail export --format json > apps.json    # Export explicit software list as JSON
```

### Hooks & Background Daemon (All Optional)

```bash
pkgtrail hook status                         # Show active hooks and daemon state
pkgtrail hook install pacman                 # Auto-sync after pacman installs/upgrades/removals
pkgtrail hook install zsh                    # Track fast CLI commands in zsh (or bash / fish)
pkgtrail hook uninstall zsh                  # Remove a single hook
pkgtrail hook uninstall all                  # Remove all hooks AND stop/remove the daemon
pkgtrail service install --interval 5000     # Install systemd --user daemon (5s poll default)
pkgtrail service status                      # Check daemon status
pkgtrail service uninstall                   # Stop and remove the daemon
```
