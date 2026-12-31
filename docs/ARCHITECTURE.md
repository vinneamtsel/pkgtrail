# pkgtrail Architecture

This document describes the internal design of `pkgtrail` so contributors and future-you can understand, debug, and extend every subsystem cleanly.

---

## 1. High-Level Design

`pkgtrail` follows a **local-first, append-only ledger + current-state projection** architecture backed by SQLite in WAL mode:

```
┌──────────────────────────────────────────────────────────────────────┐
│                         Source Backends                              │
│  Pacman/AUR    Flatpak    AppImage/Portable    Apt/Dpkg    Dnf/RPM   │
└───────┬───────────┬───────────────┬────────────────┬───────────┬─────┘
        │           │               │                │           │
        └───────────┴───────┬───────┴────────────────┴───────────┘
                            ▼
                 ┌────────────────────┐
                 │    Sync Engine     │  (transactional, idempotent)
                 │  - backfill logs   │
                 │  - diff state      │
                 │  - auto-snapshot   │
                 └─────────┬──────────┘
                           ▼
        ┌──────────────────────────────────────┐
        │   SQLite Ledger (WAL mode)           │◄──── User-Space Daemon
        │   software | events | dependencies   │      (/proc + APPIMAGE
        │   binaries | usage_sessions          │       + FLATPAK_ID
        │   snapshots | snapshot_items         │       + notify watcher)
        └──────────────────┬───────────────────┘
                           ▼
              ┌─────────────────────────┐
              │    CLI  &  Ratatui TUI  │
              └─────────────────────────┘
```

---

## 2. Module Layout

| Module | Responsibility |
| :--- | :--- |
| `src/model.rs` | Core domain types (`SourceKind`, `SoftwareRecord`, `EventRecord`, `DepKind`, `SnapshotDiff`, formatting helpers) |
| `src/config.rs` | XDG path resolution (`~/.config/pkgtrail/config.toml`, `~/.local/share/pkgtrail/pkgtrail.db`) and watch directory management |
| `src/db.rs` | SQLite connection setup (WAL, foreign keys, busy timeout), schema creation, deduplicated event writes, queries, snapshot diffing, and binary lookup index |
| `src/backends/mod.rs` | `SourceBackend` trait, backend registry, safe pure-Rust ELF `DT_NEEDED` parser (`goblin`), AppImage magic detector, XDG config/data dir discovery |
| `src/backends/pacman.rs` | Direct reader for `/var/lib/pacman/local/*/desc` & `files`, `pacman -Qmq` foreign/AUR classification, and `/var/log/pacman.log` historical event parser |
| `src/backends/flatpak.rs` | Flatpak app inventory, runtime metadata reader, `~/.var/app/*` data dir mapping, and `flatpak history` parser |
| `src/backends/portable.rs` | Watch-directory scanner for AppImages and single-file executables, SHA-256 content fingerprinting, ELF shared lib extraction, and version hint extraction |
| `src/backends/apt.rs` | Debian/Ubuntu `/var/lib/dpkg/status`, `/var/lib/apt/extended_states`, and `/var/log/dpkg.log` parser |
| `src/backends/dnf.rs` | Fedora/RHEL `rpm -qa` inventory backend (ready for `dnf5` SQLite history integration) |
| `src/sync.rs` | Transactional sync orchestrator: backfills logs, reconciles installed/removed/upgraded/modified transitions, refreshes deps/binaries, reconciles `first_installed_at`/`last_updated_at`, and creates auto-snapshots on drift |
| `src/daemon.rs` | Zero-root user-space daemon: `/proc` process monitor with session deduplication + `notify` filesystem watcher for live auto-sync |
| `src/service.rs` | Generates and manages `~/.config/systemd/user/pkgtrail.service` |
| `src/cli.rs` & `src/commands.rs` | `clap` CLI definition and formatted/JSON command handlers |
| `src/tui.rs` | 4-tab interactive `ratatui` + `crossterm` terminal interface |

---

## 3. SQLite Data Model

- **`software`**: Canonical table keyed by `<source>:<name>` (e.g., `pacman:ripgrep`, `aur:yay`, `flatpak:org.mozilla.firefox`, `appimage:Obsidian`, `portable:mytool`). Holds current state (`installed` or `removed`), `install_reason` (`explicit`, `dependency`, `unknown`), version, size, `content_hash`, lifecycle timestamps (`first_installed_at`, `last_updated_at`, `removed_at`), usage counters (`open_count`, `last_used_at`, `total_runtime_secs`), and user `notes`.
- **`events`**: Immutable append-only history ledger with a unique `dedup_key` (`software_id|event_type|from_version|to_version|timestamp`) so `pkgtrail sync` is strictly idempotent even across repeated full log scans.
- **`dependencies`**: Stores `runtime`, `optional`, `shared_lib` (ELF `DT_NEEDED`), `config_dir`, and `data_dir` edges. Indexed by `dep_name` for fast reverse-dependency (`pkgtrail why`) traversals.
- **`binaries`**: Maps executable paths and basenames back to `software_id` so the usage daemon can attribute running processes to packages or portable files in O(1).
- **`usage_sessions`**: Records individual run sessions (start, end, duration, PID, executable).
- **`snapshots` & `snapshot_items`**: Point-in-time frozen views of all installed software (Nix-style generations) enabling fast `diff` queries.

---

## 4. User-Space Usage Tracking Mechanics

Tracking app usage without requiring root or kernel privileges has three notoriously tricky Linux edge cases; `pkgtrail` handles them explicitly in `src/daemon.rs`:

1. **Multi-process apps (Electron, Chromium, Firefox)**:
   Active sessions are keyed by `software_id`, not PID. Opening Firefox with 18 content processes counts as **1 open**, and the session ends only when all processes belonging to `software_id` exit.
2. **FUSE-mounted AppImages**:
   When an AppImage runs, `/proc/<pid>/exe` points into an ephemeral `/tmp/.mount_XXXX/...` mount point. `pkgtrail` reads the `APPIMAGE` environment variable from `/proc/<pid>/environ` to map execution directly back to the original `.AppImage` file path.
3. **Flatpak sandboxes & interpreted portable scripts**:
   - Flatpaks expose `FLATPAK_ID` in `/proc/<pid>/environ`, mapped directly to `flatpak:<app-id>`.
   - Portable Python/shell/Node scripts in `~/.local/bin` show `/usr/bin/python3` as `/proc/<pid>/exe`. `pkgtrail` inspects `/proc/<pid>/cmdline` arguments against tracked portable paths *before* falling back to `/proc/<pid>/exe`, crediting the script rather than the interpreter.

---

## 5. Adding a New Backend

To add a new software source (e.g., `nix`, `brew`, `cargo`, `snap`, `pipx`):

1. Add a variant to `SourceKind` in `src/model.rs`.
2. Create `src/backends/<name>.rs` implementing `SourceBackend`:
   - `name()`
   - `managed_sources()`
   - `is_available()`
   - `scan_installed()` -> `Vec<ScannedSoftware>`
   - `read_history()` -> `Vec<HistoricalEvent>`
3. Register it in `build_backends()` inside `src/backends/mod.rs`.
4. (Optional) Add log/directory watches in `setup_fs_watcher()` in `src/daemon.rs`.
