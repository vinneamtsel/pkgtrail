use crate::backends::{compute_path_size, discover_stored_data_live};
use crate::db::Database;
use crate::model::*;
use anyhow::{Context, Result, bail};
use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone)]
pub enum RemovalMethod {
    Command {
        program: String,
        args: Vec<String>,
        display: String,
    },
    DeleteFiles {
        paths: Vec<PathBuf>,
        needs_sudo: bool,
    },
}

impl RemovalMethod {
    pub fn description(&self) -> String {
        match self {
            RemovalMethod::Command { display, .. } => display.clone(),
            RemovalMethod::DeleteFiles { paths, needs_sudo } => {
                let prefix = if *needs_sudo {
                    "sudo rm -f"
                } else {
                    "Delete file"
                };
                if paths.len() == 1 {
                    format!("{}: {}", prefix, paths[0].display())
                } else {
                    format!("{} ({} files)", prefix, paths.len())
                }
            }
        }
    }

    pub fn needs_tty(&self) -> bool {
        match self {
            RemovalMethod::Command { .. } => true,
            RemovalMethod::DeleteFiles { needs_sudo, .. } => *needs_sudo,
        }
    }
}

#[derive(Debug, Clone)]
pub struct UserDataTarget {
    pub path: PathBuf,
    pub kind: DepKind,
    pub size_bytes: u64,
    pub selected: bool,
}

#[derive(Debug, Clone)]
pub struct RemovalPlan {
    pub software: SoftwareRecord,
    pub method: RemovalMethod,
    pub reverse_deps: Vec<ReverseDepRecord>,
    pub user_data: Vec<UserDataTarget>,
}

#[derive(Debug, Default)]
pub struct RemovalOutcome {
    pub data_deleted: Vec<PathBuf>,
    pub bytes_freed: u64,
    pub errors: Vec<String>,
}

fn command_exists(cmd: &str) -> bool {
    Command::new("which")
        .arg(cmd)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn current_uid() -> Option<u32> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            return rest.split_whitespace().next()?.parse::<u32>().ok();
        }
    }
    None
}

fn path_needs_sudo(path: &Path) -> bool {
    let parent = path.parent().unwrap_or(path);
    if let (Some(uid), Ok(meta)) = (current_uid(), fs::metadata(parent)) {
        if uid == 0 {
            return false;
        }
        return meta.uid() != uid && (meta.mode() & 0o002) == 0;
    }
    false
}

/// Strictly validates that a candidate stored-data path is inside `$HOME` and never a
/// protected XDG root or critical directory.
pub fn is_safe_user_data_path(path: &Path, home: &Path) -> bool {
    if !path.is_absolute() || !path.starts_with(home) || path == home {
        return false;
    }
    if fs::symlink_metadata(path).is_err() {
        return false;
    }

    let protected = [
        home.join(".config"),
        home.join(".local"),
        home.join(".local/share"),
        home.join(".local/state"),
        home.join(".local/bin"),
        home.join(".local/opt"),
        home.join(".local/share/applications"),
        home.join(".local/share/pkgtrail"),
        home.join(".config/pkgtrail"),
        home.join(".cache"),
        home.join(".var"),
        home.join(".var/app"),
        home.join(".ssh"),
        home.join(".gnupg"),
        home.join("Applications"),
        home.join("Desktop"),
        home.join("Documents"),
        home.join("Downloads"),
        home.join("Pictures"),
        home.join("Videos"),
        home.join("Music"),
    ];

    if protected.iter().any(|p| p == path) {
        return false;
    }
    true
}

pub fn build_removal_plan(db: &Database, rec: &SoftwareRecord) -> Result<RemovalPlan> {
    let reverse_deps = db.get_reverse_dependencies(&rec.name)?;
    let stored_deps = db.get_dependencies(&rec.id)?;

    let method = match rec.source {
        SourceKind::Pacman => RemovalMethod::Command {
            program: "sudo".to_string(),
            args: vec![
                "pacman".to_string(),
                "-Rns".to_string(),
                rec.name.clone(),
            ],
            display: format!("sudo pacman -Rns {}", rec.name),
        },
        SourceKind::Aur => {
            if command_exists("paru") {
                RemovalMethod::Command {
                    program: "paru".to_string(),
                    args: vec!["-Rns".to_string(), rec.name.clone()],
                    display: format!("paru -Rns {}", rec.name),
                }
            } else if command_exists("yay") {
                RemovalMethod::Command {
                    program: "yay".to_string(),
                    args: vec!["-Rns".to_string(), rec.name.clone()],
                    display: format!("yay -Rns {}", rec.name),
                }
            } else {
                RemovalMethod::Command {
                    program: "sudo".to_string(),
                    args: vec![
                        "pacman".to_string(),
                        "-Rns".to_string(),
                        rec.name.clone(),
                    ],
                    display: format!("sudo pacman -Rns {}", rec.name),
                }
            }
        }
        SourceKind::Flatpak => RemovalMethod::Command {
            program: "flatpak".to_string(),
            args: vec!["uninstall".to_string(), rec.name.clone()],
            display: format!("flatpak uninstall {}", rec.name),
        },
        SourceKind::Apt => RemovalMethod::Command {
            program: "sudo".to_string(),
            args: vec![
                "apt".to_string(),
                "autoremove".to_string(),
                "--purge".to_string(),
                rec.name.clone(),
            ],
            display: format!("sudo apt autoremove --purge {}", rec.name),
        },
        SourceKind::Dnf => RemovalMethod::Command {
            program: "sudo".to_string(),
            args: vec!["dnf".to_string(), "remove".to_string(), rec.name.clone()],
            display: format!("sudo dnf remove {}", rec.name),
        },
        SourceKind::Portable | SourceKind::AppImage => {
            let mut paths = Vec::new();
            if let Some(ref ip) = rec.install_path {
                let p = PathBuf::from(ip);
                if fs::symlink_metadata(&p).is_ok() {
                    paths.push(p);
                }
            }
            if paths.is_empty() {
                for b in db.get_binaries(&rec.id)? {
                    let p = PathBuf::from(&b.path);
                    if fs::symlink_metadata(&p).is_ok() && !paths.contains(&p) {
                        paths.push(p);
                    }
                }
            }
            let needs_sudo = paths.iter().any(|p| path_needs_sudo(p));
            RemovalMethod::DeleteFiles { paths, needs_sudo }
        }
    };

    // Combine DB-recorded user data paths + live scan so freshly created config/cache dirs are caught too
    let mut user_data = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    if let Some(home) = dirs::home_dir() {
        let mut candidates: Vec<(PathBuf, DepKind)> = Vec::new();
        for d in &stored_deps {
            if matches!(
                d.dep_kind,
                DepKind::ConfigDir | DepKind::DataDir | DepKind::CacheDir
            ) {
                candidates.push((PathBuf::from(&d.dep_name), d.dep_kind));
            }
        }
        for d in discover_stored_data_live(&rec.name, rec.install_path.as_deref()) {
            if matches!(
                d.dep_kind,
                DepKind::ConfigDir | DepKind::DataDir | DepKind::CacheDir
            ) {
                candidates.push((PathBuf::from(&d.dep_name), d.dep_kind));
            }
        }

        // Don't double-list the binary file itself in user_data
        let bin_paths: HashSet<PathBuf> = match &method {
            RemovalMethod::DeleteFiles { paths, .. } => paths.iter().cloned().collect(),
            _ => HashSet::new(),
        };

        for (p, kind) in candidates {
            if bin_paths.contains(&p) {
                continue;
            }
            if is_safe_user_data_path(&p, &home) && seen.insert(p.clone()) {
                let size_bytes = compute_path_size(&p);
                user_data.push(UserDataTarget {
                    path: p,
                    kind,
                    size_bytes,
                    selected: false,
                });
            }
        }
    }

    // Sort data targets largest-first for clarity
    user_data.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes).then(a.path.cmp(&b.path)));

    Ok(RemovalPlan {
        software: rec.clone(),
        method,
        reverse_deps,
        user_data,
    })
}

/// Runs the software uninstall portion of the plan (package manager command or binary deletion).
pub fn execute_uninstall(plan: &RemovalPlan) -> Result<u64> {
    match &plan.method {
        RemovalMethod::Command {
            program,
            args,
            display,
        } => {
            let status = Command::new(program)
                .args(args)
                .status()
                .with_context(|| format!("failed to launch `{display}`"))?;
            if !status.success() {
                bail!(
                    "`{}` exited with status {} (aborted or blocked by dependencies)",
                    display,
                    status
                );
            }
            Ok(plan.software.size_bytes.unwrap_or(0).max(0) as u64)
        }
        RemovalMethod::DeleteFiles { paths, needs_sudo } => {
            if paths.is_empty() {
                bail!(
                    "binary path for '{}' no longer exists on disk",
                    plan.software.name
                );
            }
            let mut freed = 0u64;
            for p in paths {
                let sz = compute_path_size(p);
                if *needs_sudo {
                    let status = Command::new("sudo")
                        .arg("rm")
                        .arg("-f")
                        .arg(p)
                        .status()
                        .with_context(|| format!("failed to run sudo rm -f {}", p.display()))?;
                    if !status.success() {
                        bail!("sudo rm -f {} failed", p.display());
                    }
                } else {
                    fs::remove_file(p)
                        .with_context(|| format!("failed to delete {}", p.display()))?;
                }
                freed = freed.saturating_add(sz);
            }
            Ok(freed)
        }
    }
}

/// Safely deletes only verified user-owned data/config/cache paths inside `$HOME`.
pub fn delete_user_data_paths(paths: &[PathBuf]) -> RemovalOutcome {
    let mut outcome = RemovalOutcome::default();
    let Some(home) = dirs::home_dir() else {
        outcome
            .errors
            .push("could not resolve home directory; skipped data cleanup".to_string());
        return outcome;
    };

    for p in paths {
        if !is_safe_user_data_path(p, &home) {
            outcome.errors.push(format!(
                "refused to delete unsafe or protected path: {}",
                p.display()
            ));
            continue;
        }
        let sz = compute_path_size(p);
        let res = match fs::symlink_metadata(p) {
            Ok(meta) if meta.file_type().is_dir() => fs::remove_dir_all(p),
            Ok(_) => fs::remove_file(p),
            Err(e) => Err(e),
        };
        match res {
            Ok(()) => {
                outcome.data_deleted.push(p.clone());
                outcome.bytes_freed = outcome.bytes_freed.saturating_add(sz);
            }
            Err(e) => {
                outcome
                    .errors
                    .push(format!("failed to delete {}: {}", p.display(), e));
            }
        }
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn safety_guard_blocks_protected_paths_and_allows_app_subdirs() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();
        let cfg = home.join(".config");
        let app_cfg = cfg.join("my-portable-app");
        fs::create_dir_all(&app_cfg).unwrap();

        assert!(!is_safe_user_data_path(home, home));
        assert!(!is_safe_user_data_path(&cfg, home));
        assert!(!is_safe_user_data_path(Path::new("/etc/zsh"), home));
        assert!(is_safe_user_data_path(&app_cfg, home));
    }

    #[test]
    fn deletes_portable_binary_safely() {
        let tmp = TempDir::new().unwrap();
        let bin_path = tmp.path().join("demo-tool");
        fs::write(&bin_path, b"#!/bin/sh\necho hi\n").unwrap();

        let rec = SoftwareRecord {
            id: "portable:demo-tool".to_string(),
            name: "demo-tool".to_string(),
            source: SourceKind::Portable,
            category: Category::CliDev,
            status: SoftwareStatus::Installed,
            install_reason: InstallReason::Explicit,
            current_version: Some("sha:123456".to_string()),
            description: None,
            url: None,
            size_bytes: Some(20),
            install_path: Some(bin_path.to_string_lossy().to_string()),
            content_hash: None,
            first_installed_at: None,
            last_updated_at: None,
            removed_at: None,
            last_seen_at: 0,
            open_count: 0,
            last_used_at: None,
            total_runtime_secs: 0,
            notes: None,
        };

        let plan = RemovalPlan {
            software: rec,
            method: RemovalMethod::DeleteFiles {
                paths: vec![bin_path.clone()],
                needs_sudo: false,
            },
            reverse_deps: vec![],
            user_data: vec![],
        };

        let freed = execute_uninstall(&plan).unwrap();
        assert!(freed > 0);
        assert!(!bin_path.exists());
    }
}
