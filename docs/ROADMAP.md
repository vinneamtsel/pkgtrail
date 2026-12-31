# pkgtrail Progress, Tasks & Upgrade Roadmap

Use this document to track completed milestones, ongoing work, known limitations, and planned future upgrades.

---

## Current Status

- **Version**: `v0.2.0` (Public Release)
- **Primary Platform Tested**: Arch Linux (`x86_64`)
- **Storage Engine**: SQLite (WAL mode)
- **Architecture**: Pluggable `SourceBackend` trait + CLI + Responsive Collapsible Ratatui TUI + User-space Daemon

---

## Completed Milestones (`v0.1.0` – `v0.2.0`)

- [x] **Core Ledger & Schema (`src/db.rs`, `src/model.rs`)**
  - [x] Unified `software` inventory table across package managers and portable apps
  - [x] Deduplicated append-only `events` timeline ledger
  - [x] `dependencies` table (`runtime`, `optional`, `shared_lib`, `config_dir`, `data_dir`, `cache_dir`) with smart stored-data discovery (XDG config/data/cache/state, dotfiles, user `.desktop` files, symlinked portable bundles) and live disk sizes
- [x] **Safe Source-Aware Removal (`src/remove.rs`)**
  - [x] Native uninstaller dispatch: `sudo pacman -Rns`, `paru`/`yay -Rns` for AUR (preserving shared deps), `flatpak uninstall`, `apt autoremove --purge`, `dnf remove`
  - [x] Direct binary/AppImage deletion (with `sudo rm -f` fallback for root-owned paths like `/usr/local/bin`)
  - [x] Interactive stored data cleanup checklist (CLI prompt + TUI checkbox modal) guarded so protected `$HOME`/XDG/system directories can never be deleted
  - [x] Reverse-dependency warnings before removal and automatic post-removal sync
  - [x] `binaries` lookup index for process-to-software attribution
  - [x] `usage_sessions` tracking (`open_count`, `last_used_at`, `total_runtime_secs`)
  - [x] Nix-inspired `snapshots` & `snapshot_items` generations with full diffing
- [x] **Pluggable Backends (`src/backends/`)**
  - [x] Arch Linux `pacman` + foreign/`AUR` direct DB reader & `/var/log/pacman.log` historical backfill
  - [x] `flatpak` app scanner, runtime deps, `~/.var/app/*` data dirs, and `flatpak history` parser
  - [x] `AppImage` & portable single-file executable scanner with SHA-256 change tracking & safe pure-Rust ELF `DT_NEEDED` extraction (`goblin`)
  - [x] Debian/Ubuntu `apt`/`dpkg` backend (`/var/lib/dpkg/status` + `/var/log/dpkg.log`)
  - [x] Fedora/RHEL `dnf`/`rpm` inventory adapter
- [x] **Sync Engine & CLI (`src/sync.rs`, `src/cli.rs`, `src/commands.rs`)**
  - [x] Transactional idempotent `sync` with automatic generation snapshots on drift
  - [x] Full CLI suite: `sync`, `list`, `info`, `log`, `why`, `deps`, `unused`, `note`, `snapshot`, `snapshots`, `diff`, `export` (TOML/JSON), `stats`, `watch-dir`, `daemon`, `service`
  - [x] Global `--json` output and `--db` override
- [x] **User-Space Usage & Watcher Daemon (`src/daemon.rs`, `src/service.rs`)**
  - [x] Zero-root `/proc` process monitor with multi-process session deduplication
  - [x] FUSE AppImage (`APPIMAGE` env), Flatpak (`FLATPAK_ID` env), and portable script (`cmdline`) resolution
  - [x] `notify` filesystem watcher for live auto-sync on package installs or new portable binaries
  - [x] `systemd --user` unit installer (`pkgtrail service install|status|uninstall`)
- [x] **Interactive Terminal UI (`src/tui.rs`)**
  - [x] Focused 3-tab Ratatui interface: **Software**, **History**, **Snapshots** (folded Unused into a first-class Software scope)
  - [x] Collapsible tree with automatic **Category** (`Apps`, `CLI & Dev`, `Desktop & Audio`, `System & Drivers`, `Libraries`), **Family** (`alsa-*`, `python-*`, `nvidia-*`, `lib32-*`), **Source**, and **Flat** grouping
  - [x] Inline expandable dependency tree with human-readable descriptions + explicit *"Why is this installed?"* provenance in the Inspector
  - [x] Strictly isolated per-tab state (`Software`, `History`, `Snapshots`)—each tab owns its own search, filter (`f`), sort with Asc/Desc (`s`), and column views (`v`)
  - [x] View presets (`Overview`, `Usage`, `Lifecycle`, `Compact`) and custom data-header checkboxes (`Opens`, `Last Opened`, `Runtime`, `Installed`, `Updated`, `Version`, `Category`, `Description`, `Size`) with aligned dynamic column header bars
  - [x] Fully controllable Inspector panel: hidden by default (100% space for the main list), toggleable (`i`), movable (`I`: Right / Bottom / Left / Top), resizable (`+`/`-` or `>`/`<`, `20%–75%`), plus on-demand full-screen details (`Enter`)
  - [x] Responsive layout (side-by-side wide, stacked medium, full-screen Inspector on compact, minimum-size guard) with scrollable Inspector and Diff panes
  - [x] Live search, inline note editor, manual snapshot creation, and live sync trigger
- [x] **Documentation**
  - [x] `README.md`, `docs/ARCHITECTURE.md`, and `docs/ROADMAP.md`

---

## Next Up — Active Tasks (`v0.3.0`)

### High Priority
- [ ] **Pacman ALPM Hook Integration**: Ship an optional `/etc/pacman.d/hooks/pkgtrail.hook` template (plus `pkgtrail hook print`) so every `pacman` transaction triggers an immediate sync even when the daemon isn't running.
- [ ] **Short-Lived CLI Tracking (Shell Hook)**: Polling `/proc` every 1.5s captures GUI apps and long-running tools accurately, but misses sub-second CLI invocations (e.g. `rg`, `jq`, `fd`). Add opt-in lightweight `zsh`/`bash`/`fish` `preexec` hooks (`pkgtrail hook init zsh|bash|fish`) that log instant CLI opens asynchronously.
- [ ] **DNF5 / DNF4 History Backfill**: Read `/usr/lib/sysimage/libdnf5/transaction_history.sqlite` (and legacy `/var/lib/dnf/history.sqlite`) directly in `src/backends/dnf.rs`.
- [ ] **Desktop Entry (`.desktop`) Resolution**: Parse `/usr/share/applications/*.desktop` and `~/.local/share/applications/*.desktop` to enrich GUI display names, icons/categories, and map `Exec=` wrappers more accurately.
- [x] **TUI Detail Modal & Scroll**: Full-screen scrollable Inspector (`Enter`) and `Tab`-focusable scrollable Inspector/Diff panes *(completed in v0.1.5)*.

### Medium Priority
- [ ] **Orphan & Leftover Data Detector**: Add `pkgtrail leftovers` to detect orphaned `~/.config/*`, `~/.local/share/*`, and `~/.var/app/*` directories belonging to software marked `removed` in the ledger!
- [ ] **More Ecosystem Backends**:
  - [ ] `cargo` (`~/.cargo/bin` + `~/.cargo/.crates2.json`)
  - [ ] `uv` / `pipx` tools
  - [ ] `npm -g` / `bun -g` global packages
  - [ ] `snap`
  - [ ] `homebrew` (`linuxbrew`)
  - [ ] `nix profile` / `nix-env`
  - [ ] `distrobox` / `toolbox` exported apps
- [ ] **AUR Helper Awareness**: Detect `yay`/`paru` build caches and capture AUR VCS (`-git`) commit hashes cleanly.

---

## Future Upgrades (`v0.4.0+`)

- [ ] **Declarative Diff & Reconcile (`pkgtrail apply --dry-run manifest.toml`)**: Compare a saved `pkgtrail export` manifest against another machine (or fresh install) and generate the exact `pacman`/`yay`/`flatpak` commands and missing AppImage checklist to reproduce your setup—bridging imperative distros even closer to Nix.
- [ ] **Optional Kernel-Level Tracker (eBPF / Netlink Proc Connector)**: Opt-in privileged collector (`pkgtrail-ebpf` or `CAP_BPF` helper) hooking `sched_process_exec` for zero-miss, sub-millisecond tracking of *every* binary execution with near-zero CPU overhead.
- [ ] **Disk Footprint Timeline & Analytics**: Track package size growth over upgrades (`pkgtrail growth`) and visualize install/update activity histograms in the TUI.
- [ ] **Local Web Dashboard (Optional Feature Flag)**: `pkgtrail web` serving a local read-only timeline, interactive dependency graph, and usage heatmap.
- [ ] **Packaging & Distribution**:
  - [ ] Arch Linux `PKGBUILD` (`pkgtrail` / `pkgtrail-git` for AUR)
  - [ ] GitHub Actions CI (`cargo test`, `clippy`, release binaries)
  - [ ] Debian `.deb` and Fedora `.rpm` spec files

---

## Known Limitations (v0.2.0)

1. **Sub-second CLI commands**: The user-space `/proc` poller runs every 1.5s by default, so very short-lived CLI commands (<1.5s) are not counted until shell hooks (`v0.3.0`) or eBPF (`v0.4.0+`) are added. GUI apps, editors, browsers, terminals, Flatpaks, and AppImages are tracked reliably.
2. **DNF history**: `dnf.rs` currently captures installed RPM packages and install timestamps via `rpm -qa`, while multi-version DNF transaction history parsing is queued for `v0.3.0`.
3. **Log rotation**: Backfill currently reads `/var/log/pacman.log` and `/var/log/dpkg.log` (not rotated `.gz` archives yet). Once `pkgtrail` has synced once, it preserves all historical events permanently in SQLite even if system logs are rotated or truncated later.
