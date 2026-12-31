# pkgtrail Roadmap & Progress

This file tracks what is done, current distro coverage, and what is planned next.

## Current Release

- **Version**: `v0.2.0`
- **Primary tested distro**: Arch Linux (`x86_64`)
- **Storage**: SQLite (WAL mode)
- **Components**: CLI, Ratatui TUI, pluggable backends, user-space daemon

## Done (`v0.1.0` to `v0.2.0`)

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
  - [x] Debian/Ubuntu `apt`/`dpkg` backend (`/var/lib/dpkg/status`, `extended_states`, `/var/log/dpkg.log`)
  - [x] Fedora/RHEL `dnf`/`rpm` inventory adapter
- [x] **Sync, removal, and CLI (`src/sync.rs`, `src/remove.rs`, `src/cli.rs`, `src/commands.rs`)**
  - [x] Transactional, idempotent `sync` with auto-snapshots when state drifts
  - [x] Safe source-aware removal: `sudo pacman -Rns`, `paru`/`yay -Rns` (keeps shared deps intact), `flatpak uninstall`, `apt autoremove --purge`, `dnf remove`, and direct file delete for portables
  - [x] Interactive stored data cleanup checklist with safety guards against protected `$HOME`, XDG, and system paths
  - [x] Full CLI suite (`sync`, `tui`, `list`, `info`, `log`, `why`, `deps`, `unused`, `note`, `remove`, `snapshot`, `snapshots`, `diff`, `export`, `stats`, `watch-dir`, `daemon`, `service`) with `--json` and `--db`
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
  - [x] In-TUI safe removal modal (`d`) with TTY handoff for interactive package managers

## Next Up (`v0.3.0`)

### High Priority
- [ ] **Debian/Ubuntu parity (`src/backends/apt.rs`)**: Parse `/var/lib/dpkg/info/*.list` for executable binary mapping (so the usage daemon maps APT apps automatically) and `.desktop` GUI classification, plus live testing on Debian/Ubuntu.
- [ ] **Fedora/RHEL parity (`src/backends/dnf.rs`)**: Read `dnf5` (`/usr/lib/sysimage/libdnf5/transaction_history.sqlite`) and legacy `dnf4` history databases, detect user-installed vs dependency reason, and pull RPM dependency/binary lists.
- [ ] **Short-lived CLI tracking (shell hooks)**: Polling `/proc` every 1.5s catches GUI apps and long-running tools, but misses sub-second CLI commands like `rg` or `jq`. Add opt-in `zsh`/`bash`/`fish` preexec hooks (`pkgtrail hook init zsh|bash|fish`) that log CLI opens asynchronously.
- [ ] **Pacman ALPM hook**: Add `pkgtrail hook print` to output an optional `/etc/pacman.d/hooks/pkgtrail.hook` so every `pacman` run triggers a sync even without the daemon running.
- [ ] **Persist TUI preferences**: Save chosen column headers, view preset, and Inspector dock/size to `~/.config/pkgtrail/config.toml`.

### Medium Priority
- [ ] **Leftover data finder (`pkgtrail leftovers`)**: Find orphaned folders in `~/.config`, `~/.local/share`, `~/.cache`, and `~/.var/app` belonging to software already marked `removed` in the ledger.
- [ ] **More software sources**:
  - [ ] `cargo` (`~/.cargo/bin` + `~/.cargo/.crates2.json`)
  - [ ] `uv` / `pipx` tools
  - [ ] `npm -g` / `bun -g` global packages
  - [ ] `snap`
  - [ ] `homebrew` (`linuxbrew`)
  - [ ] `nix profile` / `nix-env`
  - [ ] `distrobox` / `toolbox` exported apps
- [ ] **Desktop entry enrichment**: Read `.desktop` files to grab proper display names and categories for GUI apps.
- [ ] **Cross-distro CI**: GitHub Actions running `cargo test`, `clippy`, and container smoke tests on Arch, Debian, and Fedora.

## Later (`v0.4.0+`)

- [ ] **Declarative apply (`pkgtrail apply --dry-run manifest.toml`)**: Diff an exported manifest against a fresh machine and print the exact install commands and missing portable apps needed to reproduce your setup.
- [ ] **Optional kernel exec collector (eBPF / netlink proc connector)**: Opt-in privileged helper hooking `sched_process_exec` for zero-miss, low-overhead tracking of every command execution.
- [ ] **Size growth tracking (`pkgtrail growth`)**: Track package disk size changes across upgrades over time.
- [ ] **Packaging**: AUR `PKGBUILD` (`pkgtrail` / `pkgtrail-git`), `.deb`, and `.rpm` packages.

## Known Limitations (`v0.2.0`)

1. **Sub-second CLI commands**: The `/proc` poller checks every 1.5s by default, so very fast commands (<1.5s) are not counted yet (planned via shell hooks in `v0.3.0`). GUI apps, editors, terminals, browsers, Flatpaks, and AppImages are tracked normally.
2. **DNF history**: `dnf.rs` currently lists installed RPMs and install timestamps via `rpm -qa`; full transaction history is planned for `v0.3.0`.
3. **Rotated logs**: Backfill currently reads `/var/log/pacman.log` and `/var/log/dpkg.log` directly (not compressed `.gz` archives). Once synced, `pkgtrail` keeps all history permanently in SQLite even if system logs rotate later.
