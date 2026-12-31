use crate::backends::SourceBackend;
use crate::model::*;
use anyhow::Result;
use chrono::{DateTime, NaiveDateTime, TimeZone};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

pub struct FlatpakBackend;

impl FlatpakBackend {
    fn parse_size_str(raw: &str) -> Option<i64> {
        let cleaned = raw.trim().replace('\u{a0}', " ");
        let mut parts = cleaned.split_whitespace();
        let num: f64 = parts.next()?.replace(',', ".").parse().ok()?;
        let unit = parts.next().unwrap_or("B").to_ascii_uppercase();
        let mult: f64 = match unit.as_str() {
            "B" | "BYTES" => 1.0,
            "KB" | "KIB" => 1024.0,
            "MB" | "MIB" => 1024.0 * 1024.0,
            "GB" | "GIB" => 1024.0 * 1024.0 * 1024.0,
            _ => 1.0,
        };
        Some((num * mult) as i64)
    }

    fn export_bin_path(app_id: &str, installation: &str) -> Option<PathBuf> {
        if installation.contains("user") {
            if let Some(data) = dirs::data_local_dir() {
                let p = data.join("flatpak/exports/bin").join(app_id);
                if p.exists() {
                    return Some(p);
                }
            }
        }
        let sys = PathBuf::from("/var/lib/flatpak/exports/bin").join(app_id);
        if sys.exists() {
            return Some(sys);
        }
        None
    }

    fn read_runtime_dep(app_id: &str, branch: &str, installation: &str) -> Option<String> {
        let base = if installation.contains("user") {
            dirs::data_local_dir()?.join("flatpak/app")
        } else {
            PathBuf::from("/var/lib/flatpak/app")
        };
        let meta_path = base
            .join(app_id)
            .join("current")
            .join("active")
            .join("metadata");
        let content = fs::read_to_string(&meta_path).ok()?;
        for line in content.lines() {
            if let Some(rt) = line.strip_prefix("runtime=") {
                let _ = branch;
                return Some(rt.trim().to_string());
            }
        }
        None
    }
}

impl SourceBackend for FlatpakBackend {
    fn name(&self) -> &'static str {
        "flatpak"
    }

    fn managed_sources(&self) -> &'static [SourceKind] {
        &[SourceKind::Flatpak]
    }

    fn is_available(&self) -> bool {
        Command::new("flatpak")
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    fn scan_installed(&self) -> Result<Vec<ScannedSoftware>> {
        if !self.is_available() {
            return Ok(Vec::new());
        }

        let output = Command::new("flatpak")
            .args([
                "list",
                "--app",
                "--columns=application,name,version,branch,installation,size,origin,description",
            ])
            .output()?;

        if !output.status.success() {
            return Ok(Vec::new());
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut items = Vec::new();

        for line in stdout.lines() {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() < 4 {
                continue;
            }
            let app_id = cols[0].trim();
            if app_id.is_empty() {
                continue;
            }
            let display_name = cols.get(1).map(|s| s.trim()).unwrap_or("");
            let version = cols
                .get(2)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .or_else(|| {
                    cols.get(3)
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                        .map(ToString::to_string)
                });
            let branch = cols.get(3).map(|s| s.trim()).unwrap_or("stable");
            let installation = cols.get(4).map(|s| s.trim()).unwrap_or("system");
            let size_bytes = cols.get(5).and_then(|s| Self::parse_size_str(s));
            let origin = cols.get(6).map(|s| s.trim()).unwrap_or("");
            let desc_col = cols.get(7).map(|s| s.trim()).unwrap_or("");
            let description = if !desc_col.is_empty() {
                Some(desc_col.to_string())
            } else if !display_name.is_empty() && display_name != app_id {
                Some(format!("{} (Flatpak / {})", display_name, origin))
            } else {
                None
            };

            let mut dependencies = Vec::new();
            if let Some(runtime) = Self::read_runtime_dep(app_id, branch, installation) {
                dependencies.push(DependencyEntry {
                    dep_name: runtime,
                    dep_kind: DepKind::Runtime,
                    version_constraint: None,
                });
            }
            if let Some(home) = dirs::home_dir() {
                let var_dir = home.join(".var/app").join(app_id);
                if var_dir.exists() {
                    dependencies.push(DependencyEntry {
                        dep_name: var_dir.to_string_lossy().to_string(),
                        dep_kind: DepKind::DataDir,
                        version_constraint: None,
                    });
                }
            }
            dependencies.extend(crate::backends::discover_xdg_dirs(app_id));

            let mut binaries = Vec::new();
            let mut install_path = None;
            if let Some(bin_path) = Self::export_bin_path(app_id, installation) {
                let p_str = bin_path.to_string_lossy().to_string();
                install_path = Some(p_str.clone());
                binaries.push(BinaryEntry {
                    path: p_str,
                    bin_name: app_id.to_string(),
                });
            }

            items.push(ScannedSoftware {
                id: make_software_id(SourceKind::Flatpak, app_id),
                name: app_id.to_string(),
                source: SourceKind::Flatpak,
                category: Category::Apps,
                install_reason: InstallReason::Explicit,
                version,
                description,
                url: None,
                size_bytes,
                install_path,
                installed_at: None,
                content_hash: None,
                dependencies,
                binaries,
            });
        }

        Ok(items)
    }

    fn read_history(&self) -> Result<Vec<HistoricalEvent>> {
        if !self.is_available() {
            return Ok(Vec::new());
        }
        let output = Command::new("flatpak")
            .args(["history", "--columns=time,change,application,branch"])
            .output()?;
        if !output.status.success() {
            return Ok(Vec::new());
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut events = Vec::new();

        for line in stdout.lines() {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() < 3 {
                continue;
            }
            let ts_str = cols[0].trim();
            let change = cols[1].trim().to_ascii_lowercase();
            let app_id = cols[2].trim();
            let branch = cols.get(3).map(|s| s.trim()).filter(|s| !s.is_empty());

            if app_id.is_empty() || !app_id.contains('.') {
                continue;
            }

            let timestamp = DateTime::parse_from_rfc3339(ts_str)
                .map(|d| d.timestamp())
                .ok()
                .or_else(|| {
                    NaiveDateTime::parse_from_str(ts_str, "%Y-%m-%d %H:%M:%S")
                        .ok()
                        .and_then(|ndt| chrono::Local.from_local_datetime(&ndt).earliest())
                        .map(|d| d.timestamp())
                })
                .unwrap_or_else(|| chrono::Utc::now().timestamp());

            let event_type = if change.contains("install") && !change.contains("uninstall") {
                EventType::Installed
            } else if change.contains("uninstall") || change.contains("remove") {
                EventType::Removed
            } else if change.contains("update") || change.contains("deploy") {
                EventType::Upgraded
            } else {
                continue;
            };

            let (from_v, to_v) = if event_type == EventType::Removed {
                (branch.map(ToString::to_string), None)
            } else {
                (None, branch.map(ToString::to_string))
            };

            events.push(HistoricalEvent {
                software_id: make_software_id(SourceKind::Flatpak, app_id),
                name: app_id.to_string(),
                source: SourceKind::Flatpak,
                event_type,
                from_version: from_v,
                to_version: to_v,
                timestamp,
                source_detail: "flatpak-history".to_string(),
            });
        }

        Ok(events)
    }
}
