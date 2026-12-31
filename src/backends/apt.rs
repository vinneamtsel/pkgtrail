use crate::backends::SourceBackend;
use crate::model::*;
use anyhow::Result;
use chrono::{NaiveDateTime, TimeZone};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

/// Debian / Ubuntu (`dpkg` + `apt`) backend.
/// Reads `/var/lib/dpkg/status`, `/var/lib/apt/extended_states`, and `/var/log/dpkg.log`.
pub struct AptBackend {
    pub status_path: PathBuf,
    pub extended_states_path: PathBuf,
    pub log_path: PathBuf,
}

impl Default for AptBackend {
    fn default() -> Self {
        Self {
            status_path: PathBuf::from("/var/lib/dpkg/status"),
            extended_states_path: PathBuf::from("/var/lib/apt/extended_states"),
            log_path: PathBuf::from("/var/log/dpkg.log"),
        }
    }
}

impl AptBackend {
    fn read_auto_installed(&self) -> HashSet<String> {
        let mut auto_pkgs = HashSet::new();
        let Ok(content) = fs::read_to_string(&self.extended_states_path) else {
            return auto_pkgs;
        };
        for block in content.split("\n\n") {
            let mut pkg = None;
            let mut is_auto = false;
            for line in block.lines() {
                if let Some(p) = line.strip_prefix("Package:") {
                    pkg = Some(p.trim().to_string());
                } else if let Some(a) = line.strip_prefix("Auto-Installed:") {
                    is_auto = a.trim() == "1";
                }
            }
            if is_auto {
                if let Some(p) = pkg {
                    auto_pkgs.insert(p);
                }
            }
        }
        auto_pkgs
    }
}

pub fn parse_dpkg_log_line(line: &str) -> Option<HistoricalEvent> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.len() < 5 {
        return None;
    }
    let dt_str = format!("{} {}", parts[0], parts[1]);
    let timestamp = NaiveDateTime::parse_from_str(&dt_str, "%Y-%m-%d %H:%M:%S")
        .ok()
        .and_then(|ndt| chrono::Local.from_local_datetime(&ndt).earliest())
        .map(|d| d.timestamp())?;

    let action = parts[2];
    let pkg_raw = parts[3];
    let pkg_name = pkg_raw.split(':').next().unwrap_or(pkg_raw).to_string();

    let (event_type, from_v, to_v) = match action {
        "install" => (
            EventType::Installed,
            None,
            parts.get(5).map(|s| s.to_string()),
        ),
        "upgrade" => (
            EventType::Upgraded,
            parts.get(4).map(|s| s.to_string()),
            parts.get(5).map(|s| s.to_string()),
        ),
        "remove" | "purge" => (
            EventType::Removed,
            parts.get(4).map(|s| s.to_string()),
            None,
        ),
        _ => return None,
    };

    Some(HistoricalEvent {
        software_id: make_software_id(SourceKind::Apt, &pkg_name),
        name: pkg_name,
        source: SourceKind::Apt,
        event_type,
        from_version: from_v,
        to_version: to_v,
        timestamp,
        source_detail: "dpkg.log".to_string(),
    })
}

impl SourceBackend for AptBackend {
    fn name(&self) -> &'static str {
        "apt"
    }

    fn managed_sources(&self) -> &'static [SourceKind] {
        &[SourceKind::Apt]
    }

    fn is_available(&self) -> bool {
        self.status_path.is_file()
    }

    fn scan_installed(&self) -> Result<Vec<ScannedSoftware>> {
        if !self.is_available() {
            return Ok(Vec::new());
        }
        let auto_pkgs = self.read_auto_installed();
        let content = fs::read_to_string(&self.status_path)?;
        let mut results = Vec::new();

        for block in content.split("\n\n") {
            let mut name = None;
            let mut status = None;
            let mut version = None;
            let mut desc = None;
            let mut url = None;
            let mut size_kb = None;
            let mut deps = Vec::new();

            for line in block.lines() {
                if let Some(v) = line.strip_prefix("Package:") {
                    name = Some(v.trim().to_string());
                } else if let Some(v) = line.strip_prefix("Status:") {
                    status = Some(v.trim().to_string());
                } else if let Some(v) = line.strip_prefix("Version:") {
                    version = Some(v.trim().to_string());
                } else if let Some(v) = line.strip_prefix("Description:") {
                    desc = Some(v.trim().to_string());
                } else if let Some(v) = line.strip_prefix("Homepage:") {
                    url = Some(v.trim().to_string());
                } else if let Some(v) = line.strip_prefix("Installed-Size:") {
                    size_kb = v.trim().parse::<i64>().ok();
                } else if let Some(v) = line.strip_prefix("Depends:") {
                    for dep_item in v.split(',') {
                        let primary = dep_item.split('|').next().unwrap_or("").trim();
                        let dep_name = primary.split_whitespace().next().unwrap_or("").trim();
                        if !dep_name.is_empty() {
                            deps.push(DependencyEntry {
                                dep_name: dep_name.to_string(),
                                dep_kind: DepKind::Runtime,
                                version_constraint: None,
                            });
                        }
                    }
                }
            }

            if !status
                .as_deref()
                .map(|s| s.contains("install ok installed"))
                .unwrap_or(false)
            {
                continue;
            }
            let Some(pkg_name) = name else {
                continue;
            };
            let reason = if auto_pkgs.contains(&pkg_name) {
                InstallReason::Dependency
            } else {
                InstallReason::Explicit
            };

            let category = classify_category(
                &pkg_name,
                SourceKind::Apt,
                reason,
                desc.as_deref(),
                &[],
                false,
                reason == InstallReason::Explicit,
            );

            results.push(ScannedSoftware {
                id: make_software_id(SourceKind::Apt, &pkg_name),
                name: pkg_name,
                source: SourceKind::Apt,
                category,
                install_reason: reason,
                version,
                description: desc,
                url,
                size_bytes: size_kb.map(|k| k * 1024),
                install_path: None,
                installed_at: None,
                content_hash: None,
                dependencies: deps,
                binaries: Vec::new(),
            });
        }

        Ok(results)
    }

    fn read_history(&self) -> Result<Vec<HistoricalEvent>> {
        if !self.log_path.is_file() {
            return Ok(Vec::new());
        }
        let content = fs::read_to_string(&self.log_path)?;
        Ok(content
            .lines()
            .filter_map(parse_dpkg_log_line)
            .collect())
    }
}
