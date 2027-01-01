use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TuiPrefs {
    #[serde(default = "default_view_preset")]
    pub view_preset: String,
    #[serde(default = "default_true")]
    pub col_source: bool,
    #[serde(default = "default_true")]
    pub col_version: bool,
    #[serde(default)]
    pub col_description: bool,
    #[serde(default = "default_true")]
    pub col_age: bool,
    #[serde(default)]
    pub col_opens: bool,
    #[serde(default)]
    pub col_last_used: bool,
    #[serde(default)]
    pub col_runtime: bool,
    #[serde(default)]
    pub col_installed: bool,
    #[serde(default)]
    pub col_updated: bool,
    #[serde(default = "default_true")]
    pub col_size: bool,
    #[serde(default)]
    pub col_category: bool,
    #[serde(default)]
    pub inspector_visible: bool,
    #[serde(default = "default_inspector_dock")]
    pub inspector_dock: String,
    #[serde(default = "default_inspector_pct")]
    pub inspector_pct: u16,
    #[serde(default = "default_diff_pct")]
    pub diff_pct: u16,
    #[serde(default = "default_true")]
    pub hist_timestamp: bool,
    #[serde(default = "default_true")]
    pub hist_source: bool,
    #[serde(default = "default_true")]
    pub hist_action: bool,
    #[serde(default = "default_true")]
    pub hist_version: bool,
    #[serde(default = "default_true")]
    pub hist_origin: bool,
}

fn default_true() -> bool {
    true
}

fn default_view_preset() -> String {
    "overview".to_string()
}

fn default_inspector_dock() -> String {
    "right".to_string()
}

fn default_inspector_pct() -> u16 {
    36
}

fn default_diff_pct() -> u16 {
    60
}

impl Default for TuiPrefs {
    fn default() -> Self {
        Self {
            view_preset: default_view_preset(),
            col_source: true,
            col_version: true,
            col_description: false,
            col_age: true,
            col_opens: false,
            col_last_used: false,
            col_runtime: false,
            col_installed: false,
            col_updated: false,
            col_size: true,
            col_category: false,
            inspector_visible: false,
            inspector_dock: default_inspector_dock(),
            inspector_pct: default_inspector_pct(),
            diff_pct: default_diff_pct(),
            hist_timestamp: true,
            hist_source: true,
            hist_action: true,
            hist_version: true,
            hist_origin: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub initialized: bool,
    #[serde(default = "default_watch_dirs")]
    pub watch_dirs: Vec<PathBuf>,
    #[serde(default = "default_poll_interval_ms")]
    pub poll_interval_ms: u64,
    #[serde(default)]
    pub ignore_binaries: Vec<String>,
    #[serde(default)]
    pub tui: TuiPrefs,
}

fn default_poll_interval_ms() -> u64 {
    5000
}

pub fn default_watch_dirs() -> Vec<PathBuf> {
    let mut dirs_list = Vec::new();
    if let Some(home) = dirs::home_dir() {
        dirs_list.push(home.join("Applications"));
        dirs_list.push(home.join(".local/bin"));
        dirs_list.push(home.join("bin"));
        dirs_list.push(home.join(".local/share/AppImage"));
    }
    dirs_list.push(PathBuf::from("/usr/local/bin"));
    dirs_list
}

impl Default for Config {
    fn default() -> Self {
        Self {
            initialized: false,
            watch_dirs: default_watch_dirs(),
            poll_interval_ms: default_poll_interval_ms(),
            ignore_binaries: vec![
                "pkgtrail".to_string(),
                "sh".to_string(),
                "bash".to_string(),
                "zsh".to_string(),
                "fish".to_string(),
                "dash".to_string(),
            ],
            tui: TuiPrefs::default(),
        }
    }
}

impl Config {
    pub fn config_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from(".config"))
            .join("pkgtrail")
            .join("config.toml")
    }

    pub fn default_db_path() -> PathBuf {
        if let Ok(env_path) = std::env::var("PKGTRAIL_DB") {
            if !env_path.trim().is_empty() {
                return PathBuf::from(env_path);
            }
        }
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from(".local/share"))
            .join("pkgtrail")
            .join("pkgtrail.db")
    }

    pub fn load() -> Result<Self> {
        let path = Self::config_path();
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(&path)
            .with_context(|| format!("failed to read config at {}", path.display()))?;
        let cfg: Config = toml::from_str(&raw)
            .with_context(|| format!("failed to parse config at {}", path.display()))?;
        Ok(cfg)
    }

    pub fn save(&self) -> Result<PathBuf> {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create config dir {}", parent.display()))?;
        }
        let raw = toml::to_string_pretty(self).context("failed to serialize config")?;
        fs::write(&path, raw)
            .with_context(|| format!("failed to write config at {}", path.display()))?;
        Ok(path)
    }

    pub fn add_watch_dir(&mut self, dir: &Path) -> bool {
        let normalized = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        if self.watch_dirs.iter().any(|d| d == &normalized || d == dir) {
            return false;
        }
        self.watch_dirs.push(normalized);
        true
    }

    pub fn remove_watch_dir(&mut self, dir: &Path) -> bool {
        let normalized = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let before = self.watch_dirs.len();
        self.watch_dirs.retain(|d| d != &normalized && d != dir);
        self.watch_dirs.len() != before
    }
}
