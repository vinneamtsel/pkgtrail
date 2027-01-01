use crate::db::SortBy;
use crate::model::{EventType, SourceKind};
use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(
    name = "pkgtrail",
    version,
    about = "Declarative-inspired software provenance, history, dependency, and usage tracker for Linux"
)]
pub struct Cli {
    /// Override SQLite database path (default: ~/.local/share/pkgtrail/pkgtrail.db)
    #[arg(long, global = true)]
    pub db: Option<PathBuf>,

    /// Output JSON instead of formatted tables (supported on read commands)
    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum CliSort {
    Name,
    Installed,
    Updated,
    Used,
    Opens,
    Size,
}

impl From<CliSort> for SortBy {
    fn from(value: CliSort) -> Self {
        match value {
            CliSort::Name => SortBy::Name,
            CliSort::Installed => SortBy::Installed,
            CliSort::Updated => SortBy::Updated,
            CliSort::Used => SortBy::Used,
            CliSort::Opens => SortBy::Opens,
            CliSort::Size => SortBy::Size,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ExportFormat {
    Toml,
    Json,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Interactive first-time setup wizard (choose manual sync, hooks, or daemon + watch folders)
    #[command(alias = "setup")]
    Init,

    /// Scan package managers, Flatpaks, and portable/AppImage directories and backfill history
    Sync,

    /// Launch interactive terminal UI (default when no subcommand is provided)
    Tui,

    /// List tracked software
    List {
        /// Filter by source (pacman, aur, flatpak, appimage, portable, apt, dnf)
        #[arg(short, long)]
        source: Option<SourceKind>,

        /// Only show explicitly installed software
        #[arg(short, long)]
        explicit: bool,

        /// Include previously removed software
        #[arg(short = 'a', long)]
        all: bool,

        /// Search by name, description, or notes
        #[arg(short = 'q', long)]
        search: Option<String>,

        /// Sort order
        #[arg(long, value_enum, default_value_t = CliSort::Name)]
        sort: CliSort,

        /// Maximum rows to print (0 = unlimited)
        #[arg(short, long, default_value_t = 100)]
        limit: usize,
    },

    /// Show full provenance dossier for a package or portable app
    Info {
        /// Package name or canonical id (e.g. ripgrep, pacman:ripgrep, appimage:Obsidian)
        name: String,
    },

    /// Show chronological history of installs, upgrades, downgrades, and removals
    Log {
        /// Filter by package name or id
        name: Option<String>,

        /// Filter by source
        #[arg(short, long)]
        source: Option<SourceKind>,

        /// Filter by event type (installed, upgraded, downgraded, reinstalled, removed, discovered, modified)
        #[arg(short = 't', long)]
        event_type: Option<String>,

        /// Show events within recent duration (e.g. 24h, 7d, 30d)
        #[arg(long)]
        since: Option<String>,

        /// Maximum events to display
        #[arg(short, long, default_value_t = 50)]
        limit: usize,
    },

    /// Trace why a package is installed (reverse dependencies, install origin, user note)
    Why {
        /// Package name or id
        name: String,
    },

    /// Show package, shared library (ELF), and config/data directory dependencies
    Deps {
        /// Package name or id
        name: String,
    },

    /// Find installed apps you haven't opened recently (or ever)
    Unused {
        /// Minimum days since last use
        #[arg(short, long, default_value_t = 30)]
        days: i64,

        /// Only show software with zero recorded opens
        #[arg(long)]
        never: bool,

        /// Include dependency packages (by default shows explicit software only)
        #[arg(long)]
        include_deps: bool,

        /// Maximum entries to display
        #[arg(short, long, default_value_t = 50)]
        limit: usize,
    },

    /// Attach or clear a personal note explaining why you installed a package
    Note {
        /// Package name or id
        name: String,

        /// Note text (omit or pass empty string to clear)
        text: Option<String>,
    },

    /// Safely uninstall software using its native method (pacman/yay -Rns, flatpak, or binary delete) with optional stored data cleanup
    Remove {
        /// Package name or canonical id (e.g. ripgrep, appimage:Cursor, portable:openboard)
        name: String,

        /// Also delete all detected user config/data/cache directories without prompting separately
        #[arg(long)]
        purge_data: bool,

        /// Skip pkgtrail's confirmation prompt (native package managers may still prompt)
        #[arg(short = 'y', long)]
        yes: bool,
    },

    /// Find leftover config, data, and cache directories left behind by removed software
    Leftovers {
        /// Interactively prompt to delete detected leftover directories
        #[arg(long)]
        clean: bool,

        /// Skip confirmation prompt when used with --clean
        #[arg(short = 'y', long)]
        yes: bool,
    },

    /// Generate shell hooks (for short-lived CLI tracking) or pacman ALPM hook
    Hook {
        #[command(subcommand)]
        action: HookAction,
    },

    /// Internal fast command used by shell hooks to record a CLI invocation
    #[command(hide = true)]
    RecordExec {
        /// Command line or executable name
        command: String,
    },

    /// Create a point-in-time snapshot (generation) of currently installed software
    Snapshot {
        /// Optional human-readable label (e.g. "before-kde-upgrade")
        label: Option<String>,
    },

    /// List recorded snapshots / generations
    Snapshots,

    /// Compare two generations (or a generation against current installed state)
    Diff {
        /// Base generation id (defaults to second-latest or latest snapshot)
        from: Option<i64>,

        /// Target generation id (defaults to current live state)
        to: Option<i64>,
    },

    /// Export a declarative manifest of your explicit software across all sources
    Export {
        /// Output format
        #[arg(short, long, value_enum, default_value_t = ExportFormat::Toml)]
        format: ExportFormat,

        /// Include dependencies as well as explicit installs
        #[arg(long)]
        all: bool,
    },

    /// Show overall database statistics
    Stats,

    /// Manage watched directories for AppImages and portable executables
    WatchDir {
        #[command(subcommand)]
        action: WatchDirAction,
    },

    /// Run the user-space usage & filesystem watcher daemon
    Daemon {
        /// Process polling interval in milliseconds
        #[arg(long)]
        interval: Option<u64>,

        /// Run a single polling pass and exit (useful for testing)
        #[arg(long)]
        once: bool,
    },

    /// Manage the systemd --user background service for pkgtrail daemon
    Service {
        #[command(subcommand)]
        action: ServiceAction,
    },
}

#[derive(Debug, Subcommand)]
pub enum WatchDirAction {
    /// List configured portable/AppImage watch directories
    List,
    /// Add a directory to scan and watch
    Add { path: PathBuf },
    /// Remove a watched directory
    Remove { path: PathBuf },
}

#[derive(Debug, Subcommand)]
pub enum ServiceAction {
    /// Install and start ~/.config/systemd/user/pkgtrail.service
    Install {
        #[arg(long, default_value_t = 5000)]
        interval: u64,
    },
    /// Check status of the user systemd service
    Status,
    /// Stop, disable, and remove the user systemd service
    Uninstall,
}

#[derive(Debug, Subcommand)]
pub enum HookAction {
    /// Show status of all background integrations (daemon, pacman hook, shell hooks)
    Status,
    /// Install a hook (zsh, bash, fish, or pacman)
    Install {
        /// Target to install: zsh, bash, fish, or pacman
        target: String,
    },
    /// Remove a hook, or pass 'all' to remove every hook and stop/remove the daemon
    Uninstall {
        /// Target to remove: zsh, bash, fish, pacman, daemon, or all
        target: String,
    },
    /// Print shell preexec hook script (for manual eval in zsh, bash, or fish)
    Init {
        /// Shell name: zsh, bash, or fish
        shell: String,
    },
    /// Print an Arch Linux pacman ALPM hook template
    Pacman,
}

pub fn parse_event_type_arg(raw: &str) -> Option<EventType> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "installed" | "install" => Some(EventType::Installed),
        "upgraded" | "upgrade" => Some(EventType::Upgraded),
        "downgraded" | "downgrade" => Some(EventType::Downgraded),
        "reinstalled" | "reinstall" => Some(EventType::Reinstalled),
        "removed" | "remove" => Some(EventType::Removed),
        "discovered" | "discover" => Some(EventType::Discovered),
        "modified" | "modify" => Some(EventType::Modified),
        _ => None,
    }
}
