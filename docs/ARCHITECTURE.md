# pkgtrail Architecture

Notes on how `pkgtrail` is structured internally, how data is stored, and how to add new backends.

## 1. Overview

`pkgtrail` uses a local SQLite database (in WAL mode so the daemon and CLI/TUI can access it at the same time). Each sync reads from all available backends, appends any new historical events, updates current state, and records a snapshot if anything changed.

```text
+----------------------------------------------------------------------+
|                         Source Backends                              |
|  Pacman/AUR    Flatpak    AppImage/Portable    Apt/Dpkg    Dnf/RPM   |
+-------+-----------+---------------+----------------+-----------+-----+
        |           |               |                |           |
        +-----------+-------+-------+----------------+-----------+
                            v
                 +--------------------+
                 |    Sync Engine     |  (transactional, idempotent)
                 |  - backfill logs   |
                 |  - diff state      |
                 |  - auto-snapshot   |
                 +---------+----------+
                           v
        +--------------------------------------+
        |   SQLite Ledger (WAL mode)           |<---- User-Space Daemon
        |   software | events | dependencies   |      (/proc + APPIMAGE
        |   binaries | usage_sessions          |       + FLATPAK_ID
        |   snapshots | snapshot_items         |       + notify watcher)
        +------------------+-------------------+
                           v
              +-------------------------+
              |    CLI  &  Ratatui TUI  |
              +-------------------------+
```

## 2. Code Layout

| File | What it handles |
| :--- | :--- |
| `src/model.rs` | Core structs, enums (`SourceKind`, `Category`, `DepKind`, etc.), auto-categorizer, family prefix helper, and formatting helpers |
| `src/config.rs` | XDG paths (`~/.config/pkgtrail/config.toml`, `~/.local/share/pkgtrail/pkgtrail.db`) and watched portable directories |
| `src/db.rs` | SQLite setup (WAL, foreign keys, busy timeout), migrations, deduplicated event inserts, queries, snapshot diffs, and binary lookup index |
| `src/backends/mod.rs` | `SourceBackend` trait, backend registry, pure-Rust ELF `DT_NEEDED` reader (`goblin`), AppImage magic check, and stored user data scanner |
| `src/backends/pacman.rs` | Reads `/var/lib/pacman/local/*/desc` and `files`, detects foreign/AUR packages via `pacman -Qmq`, and parses `/var/log/pacman.log` |
| `src/backends/flatpak.rs` | Lists Flatpak apps, reads runtime metadata and `~/.var/app/*` dirs, and parses `flatpak history` |
| `src/backends/portable.rs` | Scans watched dirs for AppImages and single-file executables, computes sampled SHA-256 fingerprints, and extracts ELF shared libs |
| `src/backends/apt.rs` | Reads `/var/lib/dpkg/status`, `/var/lib/dpkg/info/*.list`, `/var/lib/apt/extended_states`, and `/var/log/dpkg.log` |
| `src/backends/dnf.rs` | Queries `rpm` packages, dependencies, file lists, `dnf repoquery --userinstalled`, and DNF5/DNF4 SQLite transaction history |
| `src/hooks.rs` | Generates `zsh`/`bash`/`fish` preexec hooks, pacman ALPM hook, and handles fast `record-exec` CLI tracking |
| `src/sync.rs` | Runs available backends inside a single SQLite transaction, reconciles installed/updated/removed transitions, refreshes deps/binaries, and creates auto-snapshots on drift |
| `src/remove.rs` | Builds removal plans, checks reverse dependencies, runs native uninstallers (`pacman -Rns`, `yay -Rns`, `flatpak uninstall`, etc.) or deletes portable files, and guards stored data cleanup |
| `src/daemon.rs` | User-space `/proc` process poller with multi-process session deduplication + `notify` watcher for auto-sync |
| `src/service.rs` | Creates and manages `~/.config/systemd/user/pkgtrail.service` |
| `src/cli.rs` & `src/commands.rs` | `clap` CLI definitions and output formatters (table and JSON) |
| `src/tui.rs` | Responsive 3-tab Ratatui interface with isolated per-tab state, collapsible tree, custom columns, and on-demand Inspector |

## 3. SQLite Tables

- **`software`**: Keyed by `<source>:<name>` (for example `pacman:ripgrep`, `aur:yay`, `flatpak:org.mozilla.firefox`, `appimage:Obsidian`, `portable:codex`). Tracks current status (`installed` or `removed`), `category`, `install_reason` (`explicit`, `dependency`, `unknown`), version, size, `content_hash`, lifecycle timestamps, usage stats (`open_count`, `last_used_at`, `total_runtime_secs`), and user `notes`.
- **`events`**: Append-only history table with a unique `dedup_key` (`software_id|event_type|from_version|to_version|timestamp`) so repeated syncs never insert duplicate log entries.
- **`dependencies`**: Stores `runtime`, `optional`, `shared_lib` (ELF `DT_NEEDED`), `config_dir`, `data_dir`, and `cache_dir` rows. Indexed on `dep_name` for fast `pkgtrail why` reverse lookups.
- **`binaries`**: Maps executable paths and basenames back to `software_id` so the daemon can match running processes in O(1).
- **`usage_sessions`**: Individual run sessions with start/end timestamps, duration, PID, and executable path.
- **`snapshots` and `snapshot_items`**: Point-in-time copies of installed software used by `pkgtrail diff`.

## 4. How User-Space Usage Tracking Works

Tracking app launches without root or eBPF has three tricky cases on Linux. `src/daemon.rs` handles them like this:

1. **Multi-process apps (browsers, Electron, etc.)**: Active sessions are keyed by `software_id` rather than PID. Launching a browser with 20 helper processes counts as 1 open, and the session closes only when all processes for that `software_id` exit.
2. **FUSE-mounted AppImages**: A running AppImage has `/proc/<pid>/exe` pointing into `/tmp/.mount_XXXX/...`. The daemon checks the `APPIMAGE` variable in `/proc/<pid>/environ` to map it back to the actual `.AppImage` file.
3. **Flatpaks and portable scripts**:
   - Flatpaks expose `FLATPAK_ID` in `/proc/<pid>/environ`, which maps straight to `flatpak:<app-id>`.
   - Portable Python/Node/shell scripts show the interpreter in `/proc/<pid>/exe`. The daemon checks `/proc/<pid>/cmdline` against tracked portable paths first, so running `~/.local/bin/myscript` counts toward `myscript` instead of `python3`.

## 5. Adding a New Backend

To support another source (like `cargo`, `pipx`, `snap`, `brew`, or `nix`):

1. Add a variant to `SourceKind` in `src/model.rs`.
2. Create `src/backends/<name>.rs` and implement `SourceBackend` (`name`, `managed_sources`, `is_available`, `scan_installed`, `read_history`).
3. Register it in `build_backends()` inside `src/backends/mod.rs`.
4. Add its uninstall strategy in `build_removal_plan()` inside `src/remove.rs`.
5. Optionally add its log or directory paths to `setup_fs_watcher()` in `src/daemon.rs`.
