use crate::config::Config;
use crate::db::Database;
use crate::hooks;
use crate::service;
use crate::sync;
use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::prelude::*;
use ratatui::widgets::*;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackingMode {
    ManualOnly,
    HooksOnly,
    DaemonAndHooks,
}

impl TrackingMode {
    fn title(self) -> &'static str {
        match self {
            TrackingMode::ManualOnly => "Manual Sync Only (0% background overhead)",
            TrackingMode::HooksOnly => "Event-Driven Hooks Only (0% idle CPU)",
            TrackingMode::DaemonAndHooks => "Full Usage Tracking (Daemon + Hooks)",
        }
    }

    fn summary(self) -> &'static [&'static str] {
        match self {
            TrackingMode::ManualOnly => &[
                "No background daemon, no shell hooks, no pacman hooks.",
                "Run `pkgtrail sync` (or press 'r' in the TUI) whenever you want to refresh.",
                "You still get full package history (pacman/dpkg/dnf/flatpak logs), deps,",
                "stored data detection, leftovers, snapshots, and safe removal.",
                "Trade-off: live app open counts and runtime are not tracked.",
            ],
            TrackingMode::HooksOnly => &[
                "No polling loop runs while your computer is idle.",
                "Pacman hook (Arch): runs `pkgtrail sync` right after pacman/yay finishes.",
                "Shell hook: quietly logs fast CLI commands (git, rg, jq) in the background.",
                "Trade-off: GUI app opens and total runtime require the daemon.",
            ],
            TrackingMode::DaemonAndHooks => &[
                "Installs a lightweight systemd --user daemon (no root needed).",
                "Polls your own user processes in /proc every 5s (~10 MiB RAM, <0.1% CPU)",
                "to track GUI apps, AppImages, Flatpaks, runtime, and auto-sync changes.",
                "Optionally also enables the shell hook (for fast CLI tools) and pacman hook.",
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WizardStep {
    Mode,
    Integrations,
    WatchDirs,
    Confirm,
}

pub struct WizardPlan {
    pub mode: TrackingMode,
    pub install_daemon: bool,
    pub daemon_interval_ms: u64,
    pub install_shell_hook: Option<String>,
    pub install_pacman_hook: bool,
    pub watch_dirs: Vec<PathBuf>,
}

struct WizardState {
    step: WizardStep,
    mode_cursor: usize,
    mode: TrackingMode,

    // Step 2: fine-grained toggles (auto-populated from chosen mode)
    detected_shell: Option<String>,
    has_pacman: bool,
    enable_daemon: bool,
    daemon_interval_ms: u64,
    enable_shell_hook: bool,
    enable_pacman_hook: bool,
    int_cursor: usize,

    // Step 3: watch dirs
    watch_entries: Vec<(PathBuf, bool)>,
    dir_cursor: usize,
    adding_dir: bool,
    dir_input: String,

    cancelled: bool,
    confirmed: bool,
}

impl WizardState {
    fn new(config: &Config) -> Self {
        let detected_shell = detect_user_shell();
        let has_pacman = Path::new("/var/lib/pacman/local").is_dir();

        let watch_entries: Vec<(PathBuf, bool)> = config
            .watch_dirs
            .iter()
            .map(|p| (p.clone(), true))
            .collect();

        Self {
            step: WizardStep::Mode,
            mode_cursor: 0,
            mode: TrackingMode::ManualOnly,
            detected_shell,
            has_pacman,
            enable_daemon: false,
            daemon_interval_ms: config.poll_interval_ms.max(1000),
            enable_shell_hook: false,
            enable_pacman_hook: false,
            int_cursor: 0,
            watch_entries,
            dir_cursor: 0,
            adding_dir: false,
            dir_input: String::new(),
            cancelled: false,
            confirmed: false,
        }
    }

    fn apply_mode_defaults(&mut self) {
        match self.mode {
            TrackingMode::ManualOnly => {
                self.enable_daemon = false;
                self.enable_shell_hook = false;
                self.enable_pacman_hook = false;
            }
            TrackingMode::HooksOnly => {
                self.enable_daemon = false;
                self.enable_shell_hook = self.detected_shell.is_some();
                self.enable_pacman_hook = self.has_pacman;
            }
            TrackingMode::DaemonAndHooks => {
                self.enable_daemon = true;
                self.enable_shell_hook = self.detected_shell.is_some();
                self.enable_pacman_hook = self.has_pacman;
            }
        }
    }

    fn integration_row_count(&self) -> usize {
        let mut n = 1; // Daemon toggle
        if self.enable_daemon {
            n += 1; // Interval selector
        }
        if self.detected_shell.is_some() {
            n += 1; // Shell hook toggle
        }
        if self.has_pacman {
            n += 1; // Pacman hook toggle
        }
        n
    }

    fn toggle_integration_at(&mut self, idx: usize) {
        let mut cur = 0;
        if idx == cur {
            self.enable_daemon = !self.enable_daemon;
            return;
        }
        cur += 1;
        if self.enable_daemon {
            if idx == cur {
                self.daemon_interval_ms = match self.daemon_interval_ms {
                    1500 => 3000,
                    3000 => 5000,
                    5000 => 10000,
                    _ => 1500,
                };
                return;
            }
            cur += 1;
        }
        if self.detected_shell.is_some() {
            if idx == cur {
                self.enable_shell_hook = !self.enable_shell_hook;
                return;
            }
            cur += 1;
        }
        if self.has_pacman && idx == cur {
            self.enable_pacman_hook = !self.enable_pacman_hook;
        }
    }

    fn to_plan(&self) -> WizardPlan {
        let watch_dirs: Vec<PathBuf> = self
            .watch_entries
            .iter()
            .filter(|(_, enabled)| *enabled)
            .map(|(p, _)| p.clone())
            .collect();
        WizardPlan {
            mode: self.mode,
            install_daemon: self.enable_daemon,
            daemon_interval_ms: self.daemon_interval_ms,
            install_shell_hook: if self.enable_shell_hook {
                self.detected_shell.clone()
            } else {
                None
            },
            install_pacman_hook: self.enable_pacman_hook && self.has_pacman,
            watch_dirs,
        }
    }
}

pub fn detect_user_shell() -> Option<String> {
    let raw = std::env::var("SHELL").ok()?;
    let name = Path::new(&raw).file_name()?.to_str()?;
    match name {
        "zsh" | "bash" | "fish" => Some(name.to_string()),
        _ => None,
    }
}

fn expand_tilde(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(trimmed)
}

/// Runs the interactive setup wizard, applies chosen integrations, saves config, and performs initial sync.
/// Returns `Ok(true)` if setup completed, or `Ok(false)` if the user skipped/cancelled.
pub fn run_setup_wizard(db: &mut Database, config: &mut Config) -> Result<bool> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut state = WizardState::new(config);
    let loop_res = wizard_loop(&mut terminal, &mut state);

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    loop_res?;

    if state.cancelled || !state.confirmed {
        // Still mark config initialized if user explicitly skipped so we don't nag on every launch
        config.initialized = true;
        let _ = config.save();
        println!("Setup skipped. You can run `pkgtrail init` anytime to configure hooks or the daemon.");
        return Ok(false);
    }

    let plan = state.to_plan();
    apply_wizard_plan(db, config, &plan)?;
    Ok(true)
}

pub fn apply_wizard_plan(db: &mut Database, config: &mut Config, plan: &WizardPlan) -> Result<()> {
    config.initialized = true;
    config.watch_dirs = plan.watch_dirs.clone();
    config.poll_interval_ms = plan.daemon_interval_ms;
    let cfg_path = config.save()?;

    println!("\npkgtrail setup");
    println!("  Mode          : {}", plan.mode.title());
    println!("  Config saved  : {}", cfg_path.display());

    // Initial sync first so the binary index is populated before starting daemon/hooks
    println!("  Running initial sync...");
    let rep = sync::run_sync(db, config)?;
    println!(
        "  Synced        : {} installed, {} history events (backends: {})",
        rep.scanned_installed,
        rep.events_added,
        rep.backends_run.join(", ")
    );

    if let Some(ref sh) = plan.install_shell_hook {
        match hooks::install_shell_hook(sh) {
            Ok(rc) => println!("  Shell hook    : installed in {} (restart shell to activate)", rc.display()),
            Err(e) => eprintln!("  Shell hook    : skipped ({})", e),
        }
    }

    if plan.install_pacman_hook {
        println!("  Pacman hook   : installing to {} (may ask for sudo password)...", hooks::PACMAN_HOOK_PATH);
        match hooks::install_pacman_hook() {
            Ok(p) => println!("  Pacman hook   : installed at {}", p.display()),
            Err(e) => eprintln!("  Pacman hook   : skipped ({})", e),
        }
    }

    if plan.install_daemon {
        match service::install_service(plan.daemon_interval_ms) {
            Ok(unit) => println!(
                "  User daemon   : enabled & started ({}, interval {}ms)",
                unit.display(),
                plan.daemon_interval_ms
            ),
            Err(e) => eprintln!("  User daemon   : skipped ({})", e),
        }
    }

    println!("\nSetup complete! You can check or remove any hook/daemon anytime with:");
    println!("  pkgtrail hook status");
    println!("  pkgtrail hook uninstall all\n");
    Ok(())
}

fn wizard_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    state: &mut WizardState,
) -> Result<()> {
    let modes = [
        TrackingMode::ManualOnly,
        TrackingMode::HooksOnly,
        TrackingMode::DaemonAndHooks,
    ];

    loop {
        terminal.draw(|f| draw_wizard(f, state))?;

        if !event::poll(Duration::from_millis(120))? {
            continue;
        }
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }

        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            state.cancelled = true;
            break;
        }

        if state.adding_dir {
            match key.code {
                KeyCode::Esc => {
                    state.adding_dir = false;
                    state.dir_input.clear();
                }
                KeyCode::Enter => {
                    if !state.dir_input.trim().is_empty() {
                        let p = expand_tilde(&state.dir_input);
                        if !state.watch_entries.iter().any(|(existing, _)| existing == &p) {
                            state.watch_entries.push((p, true));
                        }
                    }
                    state.adding_dir = false;
                    state.dir_input.clear();
                }
                KeyCode::Backspace => {
                    state.dir_input.pop();
                }
                KeyCode::Char(c) => {
                    state.dir_input.push(c);
                }
                _ => {}
            }
            continue;
        }

        match state.step {
            WizardStep::Mode => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => {
                    state.cancelled = true;
                    break;
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    state.mode_cursor = state.mode_cursor.saturating_sub(1);
                    state.mode = modes[state.mode_cursor];
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    state.mode_cursor = (state.mode_cursor + 1).min(modes.len() - 1);
                    state.mode = modes[state.mode_cursor];
                }
                KeyCode::Enter => {
                    state.mode = modes[state.mode_cursor];
                    state.apply_mode_defaults();
                    state.int_cursor = 0;
                    state.step = if state.mode == TrackingMode::ManualOnly {
                        WizardStep::WatchDirs
                    } else {
                        WizardStep::Integrations
                    };
                }
                _ => {}
            },
            WizardStep::Integrations => match key.code {
                KeyCode::Esc | KeyCode::Backspace => {
                    state.step = WizardStep::Mode;
                }
                KeyCode::Char('q') => {
                    state.cancelled = true;
                    break;
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    state.int_cursor = state.int_cursor.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    let max = state.integration_row_count().saturating_sub(1);
                    state.int_cursor = (state.int_cursor + 1).min(max);
                }
                KeyCode::Char(' ') => {
                    let idx = state.int_cursor;
                    state.toggle_integration_at(idx);
                    let max = state.integration_row_count().saturating_sub(1);
                    state.int_cursor = state.int_cursor.min(max);
                }
                KeyCode::Enter => {
                    state.step = WizardStep::WatchDirs;
                }
                _ => {}
            },
            WizardStep::WatchDirs => match key.code {
                KeyCode::Esc | KeyCode::Backspace => {
                    state.step = if state.mode == TrackingMode::ManualOnly {
                        WizardStep::Mode
                    } else {
                        WizardStep::Integrations
                    };
                }
                KeyCode::Char('q') => {
                    state.cancelled = true;
                    break;
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    state.dir_cursor = state.dir_cursor.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    let max = state.watch_entries.len().saturating_sub(1);
                    state.dir_cursor = (state.dir_cursor + 1).min(max);
                }
                KeyCode::Char(' ') => {
                    if let Some((_, enabled)) = state.watch_entries.get_mut(state.dir_cursor) {
                        *enabled = !*enabled;
                    }
                }
                KeyCode::Char('a') => {
                    state.adding_dir = true;
                    state.dir_input.clear();
                }
                KeyCode::Enter => {
                    state.step = WizardStep::Confirm;
                }
                _ => {}
            },
            WizardStep::Confirm => match key.code {
                KeyCode::Esc | KeyCode::Backspace => {
                    state.step = WizardStep::WatchDirs;
                }
                KeyCode::Char('q') => {
                    state.cancelled = true;
                    break;
                }
                KeyCode::Enter => {
                    state.confirmed = true;
                    break;
                }
                _ => {}
            },
        }
    }

    Ok(())
}

fn draw_wizard(f: &mut Frame<'_>, state: &WizardState) {
    let area = f.area();
    if area.width < 40 || area.height < 14 {
        let p = Paragraph::new("pkgtrail setup\nPlease resize terminal to at least 40x14.")
            .alignment(Alignment::Center)
            .style(Style::default().fg(Color::Yellow));
        f.render_widget(p, area);
        return;
    }

    let box_w = area.width.min(82);
    let box_h = area.height.min(26);
    let x = area.x + (area.width.saturating_sub(box_w)) / 2;
    let y = area.y + (area.height.saturating_sub(box_h)) / 2;
    let container = Rect::new(x, y, box_w, box_h);

    let step_label = match state.step {
        WizardStep::Mode => "Step 1 of 3: Choose Tracking Mode",
        WizardStep::Integrations => "Step 2 of 3: Customize Hooks & Daemon",
        WizardStep::WatchDirs => "Step 2 of 3: Portable & AppImage Folders",
        WizardStep::Confirm => "Step 3 of 3: Review & Start Sync",
    };

    let outer = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan))
        .title(Span::styled(
            format!(" pkgtrail Setup ({}) ", step_label),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ));
    let inner = outer.inner(container);
    f.render_widget(outer, container);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(8), Constraint::Length(2)])
        .split(inner);

    match state.step {
        WizardStep::Mode => draw_step_mode(f, state, chunks[0]),
        WizardStep::Integrations => draw_step_integrations(f, state, chunks[0]),
        WizardStep::WatchDirs => draw_step_watch_dirs(f, state, chunks[0]),
        WizardStep::Confirm => draw_step_confirm(f, state, chunks[0]),
    }

    let footer_text = if state.adding_dir {
        format!(" Add folder path: {}▏  (Enter add · Esc cancel)", state.dir_input)
    } else {
        match state.step {
            WizardStep::Mode => " [↑/↓] choose mode   [Enter] next   [Esc/q] skip setup".to_string(),
            WizardStep::Integrations => {
                " [↑/↓] move   [Space] toggle / change   [Enter] next   [Backspace] back".to_string()
            }
            WizardStep::WatchDirs => {
                " [↑/↓] move   [Space] toggle   [a] add folder   [Enter] next   [Backspace] back"
                    .to_string()
            }
            WizardStep::Confirm => {
                " [Enter] finish & run initial sync   [Backspace] back   [q] cancel".to_string()
            }
        }
    };
    let footer = Paragraph::new(vec![
        Line::from(Span::styled(
            "─".repeat(inner.width as usize),
            Style::default().fg(Color::DarkGray),
        )),
        Line::from(Span::styled(
            footer_text,
            Style::default().fg(if state.adding_dir {
                Color::Yellow
            } else {
                Color::Gray
            }),
        )),
    ]);
    f.render_widget(footer, chunks[1]);
}

fn draw_step_mode(f: &mut Frame<'_>, state: &WizardState, area: Rect) {
    let modes = [
        TrackingMode::ManualOnly,
        TrackingMode::HooksOnly,
        TrackingMode::DaemonAndHooks,
    ];
    let selected_mode = modes[state.mode_cursor];

    let mut lines = vec![
        Line::from(Span::styled(
            "Welcome to pkgtrail! Pick how you want software changes and usage tracked:",
            Style::default().fg(Color::White),
        )),
        Line::from(""),
    ];

    for (i, m) in modes.iter().enumerate() {
        let active = i == state.mode_cursor;
        let radio = if active { "(•)" } else { "( )" };
        let style = if active {
            Style::default()
                .bg(Color::DarkGray)
                .fg(Color::White)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Gray)
        };
        lines.push(Line::from(Span::styled(
            format!("  {} {} ", radio, m.title()),
            style,
        )));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "What this mode does:",
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    )));
    for desc in selected_mode.summary() {
        lines.push(Line::from(Span::styled(
            format!("  {}", desc),
            Style::default().fg(Color::Gray),
        )));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Note: You can turn off or remove everything anytime with `pkgtrail hook uninstall all`.",
        Style::default().fg(Color::DarkGray),
    )));

    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_step_integrations(f: &mut Frame<'_>, state: &WizardState, area: Rect) {
    let mut lines = vec![
        Line::from(Span::styled(
            "Choose which optional integrations to enable (Space to toggle):",
            Style::default().fg(Color::White),
        )),
        Line::from(""),
    ];

    let mut row_idx = 0usize;
    let push_opt = |row_idx: &mut usize,
                    checked: bool,
                    label: String,
                    hint: &str,
                    lines: &mut Vec<Line<'static>>| {
        let is_cur = *row_idx == state.int_cursor;
        *row_idx += 1;
        let box_str = if checked { "[x]" } else { "[ ]" };
        let style = if is_cur {
            Style::default()
                .bg(Color::DarkGray)
                .fg(Color::White)
                .add_modifier(Modifier::BOLD)
        } else if checked {
            Style::default().fg(Color::Green)
        } else {
            Style::default().fg(Color::Gray)
        };
        lines.push(Line::from(Span::styled(
            format!("  {} {} ", box_str, label),
            style,
        )));
        lines.push(Line::from(Span::styled(
            format!("      {}", hint),
            Style::default().fg(Color::DarkGray),
        )));
    };

    push_opt(
        &mut row_idx,
        state.enable_daemon,
        "Background user daemon (systemd --user)".to_string(),
        "Tracks GUI app opens, AppImages, Flatpaks, and total runtime (no root needed).",
        &mut lines,
    );

    if state.enable_daemon {
        let is_cur = row_idx == state.int_cursor;
        row_idx += 1;
        let style = if is_cur {
            Style::default()
                .bg(Color::DarkGray)
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Cyan)
        };
        lines.push(Line::from(Span::styled(
            format!(
                "      Poll interval: {}ms (Space to cycle: 1500 / 3000 / 5000 / 10000) ",
                state.daemon_interval_ms
            ),
            style,
        )));
    }

    if let Some(ref sh) = state.detected_shell {
        push_opt(
            &mut row_idx,
            state.enable_shell_hook,
            format!("Shell hook ({sh})"),
            "Counts fast CLI commands (git, rg, jq) in the background with 0ms prompt delay.",
            &mut lines,
        );
    }

    if state.has_pacman {
        push_opt(
            &mut row_idx,
            state.enable_pacman_hook,
            "Pacman ALPM hook (/etc/pacman.d/hooks/pkgtrail.hook)".to_string(),
            "Auto-runs `pkgtrail sync` right after pacman/yay transactions (requires sudo once).",
            &mut lines,
        );
    }

    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_step_watch_dirs(f: &mut Frame<'_>, state: &WizardState, area: Rect) {
    let mut lines = vec![
        Line::from(Span::styled(
            "Folders scanned for portable binaries and AppImages (Space toggle, 'a' add):",
            Style::default().fg(Color::White),
        )),
        Line::from(""),
    ];

    for (i, (path, enabled)) in state.watch_entries.iter().enumerate() {
        let is_cur = i == state.dir_cursor;
        let check = if *enabled { "[x]" } else { "[ ]" };
        let exists_tag = if path.is_dir() { "exists" } else { "not created yet" };
        let style = if is_cur {
            Style::default()
                .bg(Color::DarkGray)
                .fg(Color::White)
                .add_modifier(Modifier::BOLD)
        } else if *enabled {
            Style::default().fg(Color::Green)
        } else {
            Style::default().fg(Color::DarkGray)
        };
        lines.push(Line::from(Span::styled(
            format!("  {} {}  ({}) ", check, path.display(), exists_tag),
            style,
        )));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "You can add or remove folders later via `pkgtrail watch-dir add|remove <path>`.",
        Style::default().fg(Color::DarkGray),
    )));

    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_step_confirm(f: &mut Frame<'_>, state: &WizardState, area: Rect) {
    let plan = state.to_plan();
    let lines = vec![
        Line::from(Span::styled(
            "Ready to initialize pkgtrail with these settings:",
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled("  Tracking mode  : ", Style::default().fg(Color::DarkGray)),
            Span::styled(plan.mode.title(), Style::default().fg(Color::Cyan)),
        ]),
        Line::from(vec![
            Span::styled("  User daemon    : ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                if plan.install_daemon {
                    format!("Yes (every {}ms)", plan.daemon_interval_ms)
                } else {
                    "No (0% background CPU)".to_string()
                },
                Style::default().fg(if plan.install_daemon {
                    Color::Green
                } else {
                    Color::Gray
                }),
            ),
        ]),
        Line::from(vec![
            Span::styled("  Shell hook     : ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                plan.install_shell_hook
                    .as_deref()
                    .unwrap_or("None")
                    .to_string(),
                Style::default().fg(if plan.install_shell_hook.is_some() {
                    Color::Green
                } else {
                    Color::Gray
                }),
            ),
        ]),
        Line::from(vec![
            Span::styled("  Pacman hook    : ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                if plan.install_pacman_hook {
                    "Yes (/etc/pacman.d/hooks/pkgtrail.hook, needs sudo)"
                } else {
                    "No"
                },
                Style::default().fg(if plan.install_pacman_hook {
                    Color::Yellow
                } else {
                    Color::Gray
                }),
            ),
        ]),
        Line::from(vec![
            Span::styled("  Watch folders  : ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                format!("{} enabled", plan.watch_dirs.len()),
                Style::default().fg(Color::White),
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "Press Enter to save config, apply selections, and run your first `pkgtrail sync`.",
            Style::default().fg(Color::Green),
        )),
    ];

    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    #[test]
    fn renders_all_wizard_steps_across_terminal_sizes() {
        let cfg = Config::default();
        let mut state = WizardState::new(&cfg);
        state.mode = TrackingMode::DaemonAndHooks;
        state.apply_mode_defaults();

        for step in [
            WizardStep::Mode,
            WizardStep::Integrations,
            WizardStep::WatchDirs,
            WizardStep::Confirm,
        ] {
            state.step = step;
            for (w, h) in [(32, 10), (60, 20), (100, 30)] {
                let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
                t.draw(|f| draw_wizard(f, &state)).unwrap();
            }
        }
    }

    #[test]
    fn manual_mode_produces_zero_background_plan() {
        let cfg = Config::default();
        let mut state = WizardState::new(&cfg);
        state.mode = TrackingMode::ManualOnly;
        state.apply_mode_defaults();
        let plan = state.to_plan();
        assert!(!plan.install_daemon);
        assert!(plan.install_shell_hook.is_none());
        assert!(!plan.install_pacman_hook);
    }
}
