use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_watch_dirs")]
    pub watch_dirs: Vec<PathBuf>,
    #[serde(default = "default_poll_interval_ms")]
    pub poll_interval_ms: u64,
    #[serde(default)]
    pub ignore_binaries: Vec<String>,
}

fn default_poll_interval_ms() -> u64 {
    1500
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
