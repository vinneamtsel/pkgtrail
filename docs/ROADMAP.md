# pkgtrail Roadmap & Progress

This file tracks what is done, current distro coverage, and what is planned next.

## Current Release

- **Version**: `v0.4.1`
- **Tested distros**: Arch Linux (`x86_64`) live; Debian/Ubuntu and Fedora backends covered by fixture tests
- **Storage**: SQLite (WAL mode)
- **Components**: CLI, Ratatui TUI, pluggable backends, user-space daemon, shell and pacman hooks

## Done (`v0.1.0` to `v0.4.1`)

- [x] **Core ledger and schema (`src/db.rs`, `src/model.rs`)**
  - [x] Unified `software` inventory across package managers and portable apps
  - [x] Deduplicated append-only `events` timeline
  - [x] `dependencies` table (`runtime`, `optional`, `shared_lib`, `config_dir`, `data_dir`, `cache_dir`) with description enrichment and stored user data discovery
  - [x] `binaries` lookup index for process-to-software mapping
  - [x] `usage_sessions` tracking (`open_count`, `last_used_at`, `total_runtime_secs`)
  - [x] Point-in-time `snapshots` and `snapshot_items` with diffing
- [x] **Backends (`src/backends/`)**
  - [x] Arch Linux `pacman` and foreign/`AUR` direct DB reader + `/var/log/pacman.log` backfill
  - [x] `flatpak` app scanner, runtime deps, `~/.var/app/*` data dirs, and `flatpak history` parser
  - [x] `AppImage` and portable single-file executable scanner with fast sampled SHA-256 fingerprinting and pure-Rust ELF `DT_NEEDED` inspection (`goblin`)
  - [x] Debian/Ubuntu `apt`/`dpkg` backend (`/var/lib/dpkg/status`, `/var/lib/dpkg/info/*.list` binaries + `.desktop` GUI classification, `extended_states`, `/var/log/dpkg.log`)
  - [x] Fedora/RHEL `dnf`/`rpm` backend (`rpm` inventory, deps, binary/desktop file lists, `dnf repoquery --userinstalled`, and DNF5/DNF4 SQLite transaction history)
- [x] **Sync, removal, leftovers, and CLI (`src/sync.rs`, `src/remove.rs`, `src/hooks.rs`, `src/cli.rs`, `src/commands.rs`)**
  - [x] Transactional, idempotent `sync` with auto-snapshots when state drifts
  - [x] Safe source-aware removal: `sudo pacman -Rns`, `paru`/`yay -Rns` (keeps shared deps intact), `flatpak uninstall`, `apt autoremove --purge`, `dnf remove`, and direct file delete for portables
  - [x] Interactive stored data cleanup checklist with safety guards against protected `$HOME`, XDG, and system paths
  - [x] Leftover data detector (`pkgtrail leftovers [--clean]`) for orphaned folders left behind by removed software
  - [x] First-run interactive setup wizard (`pkgtrail init` / `pkgtrail setup`) explaining Manual Sync, Event-Driven Hooks, and Daemon modes, plus watch-folder selection
  - [x] Hook & integration manager (`pkgtrail hook status|install|uninstall`, including `uninstall all` to cleanly remove every hook and the daemon)
  - [x] Shell preexec hooks (`pkgtrail hook install zsh|bash|fish`) + fast `record-exec` for sub-second CLI tracking
  - [x] Pacman ALPM hook installer (`pkgtrail hook install pacman`)
  - [x] Full CLI suite with `--json` and `--db`
- [x] **User-space daemon (`src/daemon.rs`, `src/service.rs`)**
  - [x] Zero-root `/proc` process monitor with multi-process session deduplication
  - [x] FUSE AppImage (`APPIMAGE`), Flatpak (`FLATPAK_ID`), and portable script (`cmdline`) resolution
  - [x] `notify` filesystem watcher for live auto-sync
  - [x] `systemd --user` service installer
- [x] **Interactive TUI (`src/tui.rs`)**
  - [x] 3 isolated tabs (`Software`, `History`, `Snapshots`), each with independent search, filter (`f`), sort with ascending/descending (`s`), and custom column views (`v`)
  - [x] Collapsible grouping by `Category`, `Family` (`alsa-*`, `python-*`, `nvidia-*`), `Source`, or `Flat`
  - [x] Inline expandable dependency trees with plain-English descriptions
  - [x] Toggleable, movable, and resizable Inspector (`i` toggle, `I` move across Right/Bottom/Left/Top, `+`/`-` resize, hidden by default)
  - [x] `Age` column and `Age` view preset (`0D`, `5D`, `5M 21D`, `1Y 4M`), cleaner default Overview without Description, and cohesive 2-space column alignment across Software and History
  - [x] Automatic TUI layout and column preference persistence in `~/.config/pkgtrail/config.toml`
  - [x] In-TUI safe removal modal (`d`) with TTY handoff for interactive package managers

## Next Up (`v0.5.0`)

### High Priority
- [ ] **More software sources**:
  - [ ] `cargo` (`~/.cargo/bin` + `~/.cargo/.crates2.json`)
  - [ ] `uv` / `pipx` tools
  - [ ] `npm -g` / `bun -g` global packages
  - [ ] `snap`
  - [ ] `homebrew` (`linuxbrew`)
  - [ ] `nix profile` / `nix-env`
  - [ ] `distrobox` / `toolbox` exported apps
- [ ] **Desktop entry enrichment**: Read `.desktop` files to grab display names and categories for GUI apps.
- [ ] **Cross-distro CI**: GitHub Actions running `cargo test`, `clippy`, and container smoke tests on Arch, Debian, and Fedora.

## Later (`v0.6.0+`)

- [ ] **Declarative apply (`pkgtrail apply --dry-run manifest.toml`)**: Diff an exported manifest against a fresh machine and print the exact install commands and missing portable apps needed to reproduce your setup.
- [ ] **Optional kernel exec collector (eBPF / netlink proc connector)**: Opt-in privileged helper hooking `sched_process_exec` for zero-miss, low-overhead tracking of every command execution.
- [ ] **Size growth tracking (`pkgtrail growth`)**: Track package disk size changes across upgrades over time.
- [ ] **Packaging**: AUR `PKGBUILD` (`pkgtrail` / `pkgtrail-git`), `.deb`, and `.rpm` packages.

## Known Limitations (`v0.4.1`)

1. **Rotated logs**: Backfill reads `/var/log/pacman.log` and `/var/log/dpkg.log` directly (not compressed `.gz` archives). Once synced, `pkgtrail` keeps all history permanently in SQLite even if system logs rotate later.
2. **Live multi-distro verification**: Debian/Ubuntu and Fedora backends are tested via unit fixtures, and will gain full container-based integration tests in `v0.5.0`.
